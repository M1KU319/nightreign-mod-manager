//! 夜渡宿主：把契约层的请求接到领域规则和平台上。
//!
//! 宿主不依赖任何界面框架。Tauri 壳（`nightferry-shell`）把这里的函数暴露成命令，
//! 再把 [`nightferry_contract::AppEvent`] 发给界面；规则一律来自 `nightferry-domain`，
//! 这里只负责读环境、组装数据、读写文件和转换类型。
//!
//! # 板块与文件归属
//!
//! 每个板块一个文件，只改自己板块的文件。要动这个文件（`Host` 结构体、快照、
//! 状态文件）或契约层，先在对话里说明，因为所有板块都依赖它们。
//!
//! - [`packs`]：整合包详情、启停与排序。
//! - [`saves`]：存档隔离——新建副本、改绑、备份与还原。
//! - [`launch`]：通过 me3 启动、出发记录与事件。
//!
//! 之后新增的板块同样各开一个文件：`library`（Mod 库落盘）、`install`（分享与安装）、
//! `browse`（N 网浏览）。

mod accounts;
mod browse;
mod launch;
pub(crate) mod local;
pub(crate) mod install;
mod matches;
mod meter;
mod packs;
mod saves;
#[cfg(test)]
pub(crate) mod test_support;

use accounts::{display_account, SaveScan};
use saves::save_facts;

use std::{
    collections::BTreeSet,
    fs,
    path::PathBuf,
    process::Child,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use nightferry_contract::{
    AppError, AppEvent, Environment, GameStatus, Issue, Me3Status, Readiness, SaveEntry, SaveRole,
    Severity, Snapshot,
};
use nightferry_domain::{
    scan_saves, Issue as DomainIssue, PackManifest, Readiness as DomainReadiness, SaveName,
    Severity as DomainSeverity,
};
use nightferry_platform::{Platform, PlatformError};

use crate::{
    library::{DiskLibrary, Library},
    state::State,
};

/// 整合包在宿主里的状态。
struct PackState {
    manifest: PackManifest,
    last_launched_unix_ms: Option<i64>,
    conflicts: std::sync::OnceLock<local::Conflicts>,
}

impl PackState {
    fn new(manifest: PackManifest) -> Self {
        Self { manifest, last_launched_unix_ms: None, conflicts: Default::default() }
    }
}

/// 一次环境探测的结果。探测失败按“没找到”处理，不让整份快照失败。
struct Probe {
    environment: Environment,
    game_version: Option<String>,
    me3_version: Option<String>,
    game_running: bool,
    save_dir: Option<PathBuf>,
}

pub struct Host {
    platform: Arc<dyn Platform>,
    sample: bool,
    packs: Vec<PackState>,
    library: Arc<dyn Library>,
    state: State,
    /// 最近一次展示给界面的目录。任何写操作都要重新核对。
    current_account: Option<nightferry_platform::SaveAccount>,
    manual_steam_id: Option<String>,
    last_discovery: Option<nightferry_contract::SaveDiscovery>,
    matches: matches::MatchWatcher,
    meter_resources: Option<PathBuf>,
    /// 状态文件；`None` 表示不落盘（演示宿主）。
    state_file: Option<PathBuf>,
    state_read_error: Option<String>,
    /// 整合包目录（`<数据目录>/packs`）；`None` 表示清单不写回磁盘（演示宿主）。
    packs_dir: Option<PathBuf>,
    /// 正在运行的 me3 进程，按出发顺序排列；它们退出后出发记录才算结束。
    children: Vec<Child>,
    notifier: Arc<dyn Fn(AppEvent) + Send + Sync>,
    /// 分享与安装：安装计划、后台任务和 nxm 链接转交。
    install: install::InstallHub,
    local_import: local::LocalImports,
}

impl Host {
    /// 第一个整合包是默认的活动整合包。
    pub fn new(
        platform: Box<dyn Platform>,
        packs: Vec<PackManifest>,
        library: Box<dyn Library>,
        sample: bool,
    ) -> Self {
        let active_pack_id = packs.first().map(|pack| pack.pack.id.as_str().to_owned());
        let packs = packs
            .into_iter()
            .map(PackState::new)
            .collect();
        Self {
            current_account: SaveScan::read(platform.as_ref(), None).selected,
            manual_steam_id: None,
            last_discovery: None,
            matches: matches::MatchWatcher::default(),
            meter_resources: None,
            platform: Arc::from(platform),
            sample,
            packs,
            library: Arc::from(library),
            state: State {
                active_pack_id,
                ..State::default()
            },
            state_file: None,
            state_read_error: None,
            packs_dir: None,
            children: Vec::new(),
            notifier: Arc::new(|_| {}),
            install: install::InstallHub::default(),
            local_import: local::LocalImports::default(),
        }
    }

    /// 用独立的模拟平台测试真实文件导入。与预置示例不同，清单和状态可以重新打开。
    #[cfg(not(target_os = "windows"))]
    pub fn import_preview(root: PathBuf) -> Result<Self, AppError> {
        let fixture = nightferry_platform::fixture::FixturePlatform::new(root).map_err(platform_error)?;
        let mut host = Self::open(Box::new(fixture))?;
        host.sample = true;
        Ok(host)
    }

    /// 从数据目录打开宿主：读 `<数据目录>/packs/*/pack.toml`，Mod 库落盘在
    /// `<数据目录>/library`，状态文件用 `<数据目录>/state.json`。
    ///
    /// 数据目录里还没有 `packs/` 时得到一个空的宿主；清单解析失败、目录名和清单 id
    /// 对不上或者 id 重复都直接报错，不会悄悄跳过坏整合包。
    pub fn open(platform: Box<dyn Platform>) -> Result<Self, AppError> {
        let data_dir = platform.app_data_dir().map_err(platform_error)?;
        let packs_dir = data_dir.join("packs");
        let entries = match fs::read_dir(&packs_dir) {
            Ok(entries) => entries
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| io_error("无法读取整合包目录", error))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(io_error("无法读取整合包目录", error)),
        };
        let mut dirs: Vec<PathBuf> = entries
            .into_iter()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        dirs.sort();

        let mut manifests = Vec::new();
        let mut seen = BTreeSet::new();
        for dir in dirs {
            let manifest_path = dir.join("pack.toml");
            if !manifest_path.is_file() {
                continue;
            }
            let text = fs::read_to_string(&manifest_path)
                .map_err(|error| io_error(&format!("无法读取清单 {}", manifest_path.display()), error))?;
            let manifest = PackManifest::from_toml(&text).map_err(|error| {
                app_error(
                    "pack-manifest-invalid",
                    format!("整合包清单 {} 无法解析：{error}", manifest_path.display()),
                )
            })?;
            let dir_name = dir.file_name().and_then(|name| name.to_str()).unwrap_or_default();
            if manifest.pack.id.as_str() != dir_name {
                return Err(app_error(
                    "pack-manifest-mismatch",
                    format!(
                        "整合包目录 {dir_name} 与清单里的 id {} 不一致",
                        manifest.pack.id
                    ),
                ));
            }
            if !seen.insert(manifest.pack.id.as_str().to_owned()) {
                return Err(app_error(
                    "pack-duplicate-id",
                    format!("整合包标识重复：{}", manifest.pack.id),
                ));
            }
            manifests.push(manifest);
        }

        let library = DiskLibrary::new(data_dir.join("library"));
        let state_file = data_dir.join("state.json");
        let mut host = Host::new(platform, manifests, Box::new(library), false);
        host.packs_dir = Some(packs_dir);
        Ok(host.with_state_file(state_file))
    }

    /// 把绑定、待创建的存档、备份和出发记录存到 `path`；文件已存在时先读回来。
    pub fn with_state_file(mut self, path: PathBuf) -> Self {
        self.state_read_error = None;
        match fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<State>(&text) {
                Ok(state) => self.state = state,
                Err(error) => self.state_read_error = Some(error.to_string()),
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => self.state_read_error = Some(error.to_string()),
        }
        // 清单可能已经变了：只保留还存在的整合包和合法的存档名。
        let ids: BTreeSet<String> = self
            .packs
            .iter()
            .map(|pack| pack.manifest.pack.id.as_str().to_owned())
            .collect();
        self.state_file = Some(path);
        self.migrate_legacy_saves();
        for account in self.state.accounts.values_mut() {
            account.bindings.retain(|pack_id, save| {
                ids.contains(pack_id) && SaveName::parse(save).is_ok_and(|name| !name.is_vanilla())
            });
            account.pending.retain(|name, _| SaveName::parse(name).is_ok());
        }
        if self
            .state
            .active_pack_id
            .as_ref()
            .is_none_or(|pack_id| !ids.contains(pack_id))
        {
            self.state.active_pack_id = self.packs.first().map(|pack| pack.manifest.pack.id.as_str().to_owned());
        }
        self
    }

    /// 宿主发往界面的事件交给这个回调。
    pub fn set_notifier(&mut self, notifier: impl Fn(AppEvent) + Send + Sync + 'static) {
        self.notifier = Arc::new(notifier);
    }
    pub fn platform(&self) -> &dyn Platform {
        self.platform.as_ref()
    }

    /// 数据是否来自演示夹具。
    pub fn is_sample(&self) -> bool {
        self.sample
    }

    /// 有没有需要定时查看的东西：正在运行的 me3，或者还没落盘的存档。
    pub fn has_watchers(&self) -> bool {
        !self.children.is_empty() || !self.save_data().pending.is_empty()
    }

    /// 界面启动时、以及收到 `stateChanged` 事件后，一次取回的全量状态。
    pub fn snapshot(&mut self) -> Snapshot {
        self.snapshot_for(self.scan_accounts())
    }

    fn snapshot_for(&mut self, mut scan: SaveScan) -> Snapshot {
        self.accept_installs();
        self.reap_launches();
        self.last_discovery = Some(scan.info.clone());
        let slots = match scan.selected.as_ref().map(|account| save_facts(&account.dir)) {
            Some(Ok(facts)) => scan_saves(&facts),
            Some(Err(error)) => {
                scan.info.error = Some(error.message);
                scan.selected = None;
                Vec::new()
            }
            None => Vec::new(),
        };
        self.manual_steam_id = scan.info.manual_steam_id.clone();
        self.current_account = scan.selected.clone();
        let probe = self.probe_for(scan);
        self.record_local_versions(&probe);
        let changed = self.prune_pending(probe.save_dir.as_deref());
        let running = self.game_running(&probe);
        let mut saves: Vec<SaveEntry> = slots
            .iter()
            .map(|slot| {
                self.save_entry(
                    slot.name.as_str(),
                    slot.vanilla,
                    slot.size_bytes,
                    slot.modified_unix_ms,
                    slot.has_backup_companion,
                    running,
                    false,
                )
            })
            .collect();
        let pending: Vec<(String, i64)> = self
            .save_data()
            .pending
            .iter()
            .filter(|(name, _)| !slots.iter().any(|slot| slot.name.as_str() == name.as_str()))
            .map(|(name, pending)| (name.clone(), pending.created_unix_ms))
            .collect();
        for (name, created_unix_ms) in pending {
            saves.push(self.save_entry(&name, false, 0, created_unix_ms, false, running, true));
        }
        let names: BTreeSet<String> = saves.iter().map(|save| save.file_name.clone()).collect();
        if self.prune_tags(&names) || changed {
            self.persist();
        }
        // 原版存档排第一，其余按文件名排序。
        saves.sort_by(|a, b| {
            (b.role == SaveRole::Vanilla)
                .cmp(&(a.role == SaveRole::Vanilla))
                .then_with(|| a.file_name.cmp(&b.file_name))
        });
        Snapshot {
            packs: self.packs.iter().map(|pack| self.summarize(pack, &probe).0).collect(),
            environment: probe.environment,
            saves,
            backups: self.save_data().backups.clone(),
            active_pack_id: self.state.active_pack_id.clone(),
            recent_launches: self.state.launches.clone(),
            sample: self.sample,
        }
    }

    fn probe(&self) -> Probe {
        let mut scan = self.scan_accounts();
        if scan.selected.as_ref().map(|a| (&a.steam_id, &a.dir))
            != self.current_account.as_ref().map(|a| (&a.steam_id, &a.dir))
        {
            scan.selected = None;
            scan.info.error = Some("存档位置已变化，请重新扫描".into());
        }
        self.probe_for(scan)
    }

    fn probe_for(&self, scan: SaveScan) -> Probe {
        let game = self.platform.locate_game().ok().flatten();
        let game_version = game
            .as_ref()
            .and_then(|game| self.platform.game_version(game).ok().flatten());
        let me3 = self.platform.locate_me3().ok().flatten();
        let me3_version = me3.as_ref().and_then(|me3| me3.version.clone());
        let game_running = self.game_running_now();
        let account = scan.selected;
        let save_dir = account.as_ref().map(|account| account.dir.clone());

        let environment = Environment {
            platform: self.platform.name().to_owned(),
            data_dir: self
                .platform
                .app_data_dir()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default(),
            game_running,
            game: GameStatus {
                installed: game.is_some(),
                path: game.as_ref().map(|game| game.root.to_string_lossy().into_owned()),
                version: game_version.clone(),
            },
            me3: Me3Status {
                installed: me3.is_some(),
                bundled: self.platform.uses_bundled_me3(),
                path: me3.as_ref().map(|me3| me3.executable.to_string_lossy().into_owned()),
                version: me3_version.clone(),
            },
            // N 网限流等字段要等接入 nexus crate 之后才有内容；这里先反映安装线掌握的 key 状态。
            nexus: self.nexus_status(),
            save_account: account.as_ref().map(display_account),
            save_discovery: scan.info,
            damage_meter: self.meter_status(),
        };
        Probe {
            environment,
            game_version,
            me3_version,
            game_running,
            save_dir,
        }
    }

    /// 游戏在运行，或者我们自己启动的 me3 还活着。后者按“运行中”处理，免得存档被改写。
    fn game_running(&self, probe: &Probe) -> bool {
        probe.game_running || !self.children.is_empty()
    }
    fn game_running_now(&self) -> bool {
        self.platform.is_game_running().unwrap_or(true) || !self.children.is_empty()
    }
    fn emit(&self, event: AppEvent) {
        (self.notifier)(event);
    }
    fn persist_state(&self) -> Result<(), AppError> {
        let Some(path) = &self.state_file else { return Ok(()) };
        if let Some(error) = &self.state_read_error {
            return Err(app_error("state-unreadable", format!("无法读取原来的状态，已停止覆盖 {}。{error}", path.display())));
        }
        let bytes = serde_json::to_vec_pretty(&self.state).map_err(|e| app_error("state-invalid", e.to_string()))?;
        crate::state::write_atomic(path, &bytes).map_err(|e| io_error("无法保存本地状态", e))
    }

    fn persist(&self) {
        if let Err(error) = self.persist_state() {
            eprintln!("夜渡：{}", error.message);
        }
    }
}

pub(crate) fn platform_error(error: PlatformError) -> AppError {
    app_error("platform", error.to_string())
}

pub(super) fn app_error(code: &str, message: impl Into<String>) -> AppError {
    AppError {
        code: code.to_owned(),
        message: message.into(),
        hint: None,
    }
}

pub(super) fn io_error(what: &str, error: std::io::Error) -> AppError {
    app_error("io", format!("{what}：{error}"))
}


pub(super) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

pub(super) fn map_readiness(readiness: DomainReadiness) -> Readiness {
    match readiness {
        DomainReadiness::Ready => Readiness::Ready,
        DomainReadiness::Attention => Readiness::Attention,
        DomainReadiness::Blocked => Readiness::Blocked,
    }
}

pub(super) fn map_severity(severity: DomainSeverity) -> Severity {
    match severity {
        DomainSeverity::Blocker => Severity::Blocker,
        DomainSeverity::Warning => Severity::Warning,
        DomainSeverity::Note => Severity::Note,
    }
}

pub(super) fn map_issue(issue: &DomainIssue) -> Issue {
    Issue {
        code: issue.code.to_owned(),
        severity: map_severity(issue.severity),
        subject: issue.subject.clone(),
        message: issue.message.clone(),
        hint: issue.hint.clone(),
    }
}

#[cfg(test)]
mod tests {
    use crate::{host::test_support::*, SAMPLE_PACK_IDS};
    use nightferry_platform::fixture::{FIXTURE_BUILD_ID, FIXTURE_ME3_VERSION};

    #[test]
    fn sample_snapshot_reports_the_fixture_environment() {
        let mut host = host("snapshot");
        let snapshot = host.snapshot();
        assert!(snapshot.sample);
        assert_eq!(snapshot.environment.platform, "fixture");
        assert!(snapshot.environment.game.installed);
        assert_eq!(snapshot.environment.game.version.as_deref(), Some(FIXTURE_BUILD_ID));
        assert!(snapshot.environment.me3.installed);
        assert_eq!(snapshot.environment.me3.version.as_deref(), Some(FIXTURE_ME3_VERSION));
        assert!(!snapshot.environment.game_running);
        let account = snapshot.environment.save_account.expect("存档账号");
        assert!(account.vanilla_present);
        assert_eq!(snapshot.active_pack_id.as_deref(), Some(SAMPLE_PACK_IDS[0]));
        assert!(snapshot.recent_launches.is_empty());
        assert!(snapshot.backups.is_empty());
    }
    #[test]
    fn snapshot_serializes_with_the_contract_field_names() {
        let mut host = host("json");
        let json = serde_json::to_value(host.snapshot()).expect("序列化");
        assert!(json.get("activePackId").is_some());
        assert!(json.get("recentLaunches").is_some());
        assert!(json.get("backups").is_some());
        assert!(json["environment"].get("saveAccount").is_some());
        assert!(json["environment"].get("gameRunning").is_some());
        assert!(json["packs"][0].get("boundSave").is_some());
        assert!(json["packs"][0].get("missingCount").is_some());
        assert!(json["saves"][0].get("hasBackupCompanion").is_some());
        assert!(json["saves"][0].get("pending").is_some());
        assert!(json["saves"][0].get("tags").is_some());
        assert_eq!(json["sample"], true);
    }
}

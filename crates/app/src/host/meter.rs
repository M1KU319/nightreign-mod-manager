//! 内置统计模组通过现有的 me3 离线配置加载。用户的整合包清单和分享码不带此开关。
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use nightferry_contract::{AppError, DamageMeterStatus, SetDamageMeterRequest, Snapshot};
use nightferry_domain::{
    GameId, MANIFEST_SCHEMA, ModEntry, ModKind, PackId, PackManifest, PackMeta, ResolvedMod,
};

use super::{Host, PackState, app_error, io_error, platform_error};
use crate::state::write_atomic;

const DLL: &str = "NightreignDamageMeter.dll";
const INI: &str = "DamageMeter.ini";
const METER_FILES: &[&str] = &[
    DLL,
    INI,
    "assets/ui/dm_ui.png",
    "assets/fonts/Cinzel-Bold.ttf",
    "assets/fonts/NotoSerifSC-Regular.ttf",
    "assets/fonts/NotoSerifSC-Semibold.ttf",
];

fn is_meter(entry: &ModEntry) -> bool {
    entry.kind == ModKind::Native
        && entry
            .entry
            .as_deref()
            .is_some_and(|name| name.eq_ignore_ascii_case(DLL))
}

fn missing_meter() -> AppError {
    app_error(
        "meter-missing",
        "未找到完整的内置 DamageMeter。请修复安装，或关闭内置统计后再启动。",
    )
}

impl Host {
    /// 只能由桌面壳提供随程序分发的资源目录，前端不能选择可执行文件。
    pub fn set_meter_resources(&mut self, root: PathBuf) {
        self.meter_resources = METER_FILES
            .iter()
            .all(|f| {
                root.join(f)
                    .metadata()
                    .is_ok_and(|m| m.is_file() && m.len() > 0)
            })
            .then_some(root);
    }

    pub(super) fn meter_status(&self) -> DamageMeterStatus {
        let mut status = DamageMeterStatus {
            available: self.meter_resources.is_some(),
            enabled: self.save_data().damage_meter,
            ..Default::default()
        };
        for pack in &self.packs {
            if pack.manifest.enabled_mods().any(is_meter) {
                status
                    .provided_packs
                    .push(pack.manifest.pack.id.as_str().to_owned());
            } else if pack.manifest.mods.iter().any(is_meter) {
                status
                    .disabled_packs
                    .push(pack.manifest.pack.id.as_str().to_owned());
            }
        }
        status
    }

    pub fn set_damage_meter(
        &mut self,
        request: &SetDamageMeterRequest,
    ) -> Result<Snapshot, AppError> {
        self.ensure_save_account(&request.steam_id)?;
        self.save_dir()?;
        if self.game_running_now() {
            return Err(app_error("game-running", "退出游戏后再更改自动统计。"));
        }
        if request.enabled && self.meter_resources.is_none() {
            return Err(missing_meter());
        }
        if request.enabled && self.packs.is_empty() {
            let (preset, dir) = self.create_meter_pack()?;
            let previous = self
                .state
                .active_pack_id
                .replace(preset.manifest.pack.id.as_str().to_owned());
            if let Err(error) = self.update_save_data(|s| s.damage_meter = true) {
                self.state.active_pack_id = previous;
                // 只移除本次新建的清单，目录内有其他文件时保留目录。
                let _ = fs::remove_file(dir.join("pack.toml"));
                let _ = fs::remove_dir(dir);
                return Err(error);
            }
            self.packs.push(preset);
        } else {
            self.update_save_data(|s| s.damage_meter = request.enabled)?;
        }
        Ok(self.snapshot())
    }

    // 首次安装时无需另外找一个含游戏内容的整合包。仍要由玩家绑定存档副本。
    fn create_meter_pack(&self) -> Result<(PackState, PathBuf), AppError> {
        let probe = self.probe();
        let game_version = probe
            .game_version
            .ok_or_else(|| app_error("game-version", "请先安装游戏并让 Steam 识别游戏版本。"))?;
        let me3_version = probe.me3_version.ok_or_else(|| {
            let message = if probe.environment.me3.bundled {
                "内置模组加载器不完整，请重新安装 NIGHTFERRY 后再开启统计。"
            } else {
                "首次启用统计前，请安装 me3 并确认版本。"
            };
            app_error("me3-version", message)
        })?;
        let id = "nightferry-stats";
        let manifest = PackManifest {
            pack: PackMeta {
                schema: MANIFEST_SCHEMA,
                id: PackId::new(id).expect("固定整合包名"),
                name: "独立出征".into(),
                version: "1.0.0".into(),
                game: GameId::Nightreign,
                game_version,
                me3_version,
                description: Some("基础离线配置。自动统计使用战绩页的开关。".into()),
                author: None,
            },
            mods: Vec::new(),
            config: Vec::new(),
        };
        let root = self.packs_dir.as_ref().ok_or_else(missing_meter)?;
        let dir = root.join(id);
        fs::create_dir_all(root).map_err(|e| io_error("无法创建整合包目录", e))?;
        fs::create_dir(&dir).map_err(|e| io_error("无法新建独立出征配置，未覆盖已有目录", e))?;
        if let Err(e) = super::packs::write_pack_manifest(root, &manifest) {
            let _ = fs::remove_dir(dir);
            return Err(e);
        }
        Ok((PackState::new(manifest), dir))
    }

    pub(super) fn meter_roots(&self, id: &str) -> Result<BTreeSet<PathBuf>, AppError> {
        let data = self.platform.app_data_dir().map_err(platform_error)?;
        let mut roots = BTreeSet::new();
        // 即使已关闭开关，也能接收上一次退出时迟到的结算。
        roots.insert(data.join("matches").join(id).join("meter").join("Records"));
        for pack in &self.packs {
            for entry in pack.manifest.enabled_mods().filter(|m| is_meter(m)) {
                if let Ok(dir) = self.mod_root(pack.manifest.pack.id.as_str(), &data, entry) {
                    roots.insert(dir.join("Records"));
                }
            }
        }
        Ok(roots)
    }

    pub(super) fn use_builtin_meter(&self, pack: &PackState) -> bool {
        // 清单已声明此模组时完全尊重现有的开关，也避免双重加载。
        self.save_data().damage_meter && !pack.manifest.mods.iter().any(is_meter)
    }

    pub(super) fn attach_damage_meter(
        &self,
        pack: &PackState,
        mods: &mut Vec<ResolvedMod>,
    ) -> Result<bool, AppError> {
        if !self.use_builtin_meter(pack) {
            return Ok(false);
        }
        let src = self.meter_resources.as_deref().ok_or_else(missing_meter)?;
        let account = self
            .current_account
            .as_ref()
            .ok_or_else(|| app_error("save-account-missing", "请确认存档账号"))?;
        self.save_dir()?;
        let data = self.platform.app_data_dir().map_err(platform_error)?;
        // 安装目录可能只读。模组的配置、历史和 Records 需要可写，且不能跨账号共用。
        let dest = data.join("matches").join(&account.steam_id).join("meter");
        provision(src, &dest)?;
        mods.push(ResolvedMod {
            id: "nightferry-meter".into(),
            kind: ModKind::Native,
            path: dest.join(DLL).to_string_lossy().into_owned(),
            enabled: true,
        });
        Ok(true)
    }
}

fn provision(src: &Path, dest: &Path) -> Result<(), AppError> {
    for &file in METER_FILES {
        let path = dest.join(file);
        if file == INI && path.is_file() {
            continue;
        }
        let source = fs::read(src.join(file)).map_err(|e| io_error("无法读取内置统计模组", e))?;
        if source.is_empty() {
            return Err(missing_meter());
        }
        if fs::read(&path).is_ok_and(|bytes| bytes == source) {
            continue;
        }
        write_atomic(&path, &source).map_err(|e| io_error("无法准备统计模组", e))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::test_support::{data_dir, pack, steam_host, temp_root, watched_host};
    use nightferry_contract::{
        CreateSaveRequest, PackRequest, Readiness, SetModEnabledRequest, ShareCodeRequest,
    };
    use nightferry_platform::fixture::{FIXTURE_BUILD_ID, FIXTURE_ME3_VERSION, FixturePlatform};
    use std::sync::{Arc, Mutex, atomic::Ordering};

    const ACCOUNT: &str = "76561198000000000";
    const OTHER: &str = "76561198000000001";
    const PRESET: &str = "nightferry-stats";

    fn open(root: &Path) -> Host {
        let platform = FixturePlatform::new(root.to_owned()).unwrap();
        Host::open(Box::new(platform)).unwrap()
    }

    // 只用夹具版 me3 检查装配出的配置，不执行 DLL。
    fn resources(root: &Path) -> PathBuf {
        let dir = root.join("resources");
        for file in METER_FILES {
            let path = dir.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, file.as_bytes()).unwrap();
        }
        dir
    }

    fn toggle(enabled: bool) -> SetDamageMeterRequest {
        SetDamageMeterRequest {
            steam_id: ACCOUNT.into(),
            enabled,
        }
    }

    fn bind_copy(host: &mut Host, id: &str) -> String {
        let snapshot = host
            .create_save(&CreateSaveRequest {
                base_file: "NR0000.sl2".into(),
                bind_to_pack_id: Some(id.into()),
            })
            .unwrap();
        pack(&snapshot, id).bound_save.clone().unwrap()
    }

    fn launch_profile(host: &mut Host, id: &str) -> String {
        let record = host.launch(&PackRequest { pack_id: id.into() }).unwrap();
        assert!(host.children.last_mut().unwrap().wait().unwrap().success());
        host.poll_launches();
        let path = data_dir(&host.snapshot())
            .join("packs")
            .join(id)
            .join("profile.me3");
        let profile = fs::read_to_string(path).unwrap();
        assert!(profile.contains("start_online = false"));
        assert!(profile.contains(&format!("savefile = '{}'", record.save_file)));
        profile
    }

    #[test]
    fn first_enable_creates_offline_preset_and_requires_a_separate_save() {
        let root = temp_root("meter-first-use");
        let mut host = open(&root);
        host.set_meter_resources(resources(&root));
        let status = host.snapshot().environment.damage_meter;
        assert!(status.available && !status.enabled);
        assert!(host.snapshot().packs.is_empty());

        let enabled = host.set_damage_meter(&toggle(true)).unwrap();
        assert_eq!(enabled.active_pack_id.as_deref(), Some(PRESET));
        assert_eq!(enabled.packs.len(), 1);
        assert_eq!(pack(&enabled, PRESET).readiness, Readiness::Blocked);
        let request = PackRequest {
            pack_id: PRESET.into(),
        };
        assert_eq!(host.launch(&request).unwrap_err().code, "not-ready");
        let data = data_dir(&enabled);
        let manifest = data.join("packs").join(PRESET).join("pack.toml");
        let original = fs::read_to_string(&manifest).unwrap();
        let preset = PackManifest::from_toml(&original).unwrap();
        assert_eq!(preset.pack.game_version, FIXTURE_BUILD_ID);
        assert_eq!(preset.pack.me3_version, FIXTURE_ME3_VERSION);
        assert!(preset.mods.is_empty());
        let save = bind_copy(&mut host, PRESET);
        assert_ne!(save, "NR0000.sl2");
        drop(host);

        let mut host = open(&root);
        host.set_meter_resources(root.join("resources"));
        let restored = host.snapshot();
        assert!(restored.environment.damage_meter.enabled);
        assert_eq!(pack(&restored, PRESET).readiness, Readiness::Ready);
        let share = ShareCodeRequest {
            pack_id: PRESET.into(),
        };
        let code = host.share_code(&share).unwrap().code;
        let profile = launch_profile(&mut host, PRESET);
        let dest = data.join("matches").join(ACCOUNT).join("meter");
        assert_eq!(profile.matches("[[natives]]").count(), 1);
        assert!(profile.contains(dest.join(DLL).to_string_lossy().as_ref()));
        assert!(profile.contains(&save));
        for file in METER_FILES {
            assert_eq!(fs::read(dest.join(file)).unwrap(), file.as_bytes());
        }
        assert_eq!(
            host.snapshot().recent_launches[0].mod_names,
            ["DamageMeter"]
        );

        host.set_damage_meter(&toggle(false)).unwrap();
        let off = launch_profile(&mut host, PRESET);
        assert!(!off.contains("[[natives]]"));
        assert_eq!(host.share_code(&share).unwrap().code, code);
        assert_eq!(fs::read_to_string(manifest).unwrap(), original);
        assert!(!open(&root).snapshot().environment.damage_meter.enabled);
    }

    #[test]
    fn unreadable_state_does_not_leave_a_partial_preset() {
        let root = temp_root("meter-state");
        let state_file = root.join("data/state.json");
        fs::create_dir_all(state_file.parent().unwrap()).unwrap();
        fs::write(&state_file, b"{").unwrap();
        let mut host = open(&root);
        host.set_meter_resources(resources(&root));
        assert_eq!(
            host.set_damage_meter(&toggle(true)).unwrap_err().code,
            "state-unreadable"
        );
        let snapshot = host.snapshot();
        assert!(!snapshot.environment.damage_meter.enabled);
        assert!(snapshot.packs.is_empty());
        assert!(snapshot.active_pack_id.is_none());
        assert!(!data_dir(&snapshot).join("packs").join(PRESET).exists());
        assert_eq!(fs::read(state_file).unwrap(), b"{");
    }

    #[test]
    fn empty_meter_file_prevents_activation() {
        let root = temp_root("meter-empty");
        let mut host = open(&root);
        let dir = resources(&root);
        fs::write(dir.join(DLL), b"").unwrap();
        host.set_meter_resources(dir);
        assert!(!host.meter_status().available);
        assert_eq!(
            host.set_damage_meter(&toggle(true)).unwrap_err().code,
            "meter-missing"
        );
        assert!(!host.meter_status().enabled && host.packs.is_empty());
    }

    #[test]
    fn incomplete_install_cannot_enable_or_silently_launch_without_the_meter() {
        let root = temp_root("meter-missing");
        let mut host = open(&root);
        let dir = resources(&root);
        fs::remove_file(dir.join("assets/ui/dm_ui.png")).unwrap();
        host.set_meter_resources(dir);
        assert!(!host.meter_status().available);
        assert_eq!(
            host.set_damage_meter(&toggle(true)).unwrap_err().code,
            "meter-missing"
        );
        assert!(!host.meter_status().enabled && host.packs.is_empty());

        host.set_meter_resources(resources(&root));
        host.set_damage_meter(&toggle(true)).unwrap();
        bind_copy(&mut host, PRESET);
        host.set_meter_resources(root.join("missing"));
        let snapshot = host.snapshot();
        assert!(snapshot.environment.damage_meter.enabled);
        assert!(
            pack(&snapshot, PRESET)
                .issues
                .iter()
                .any(|i| i.code == "meter-missing")
        );
        assert!(
            host.launch(&PackRequest {
                pack_id: PRESET.into()
            })
            .is_err()
        );
        assert!(!root.join("me3-invocations.log").exists());
        host.set_damage_meter(&toggle(false)).unwrap();
        assert!(!launch_profile(&mut host, PRESET).contains(DLL));
    }

    #[test]
    fn bundled_meter_is_used_once_and_its_explicit_disable_is_respected() {
        let root = temp_root("meter-bundled");
        let dir = root.join("data").join("packs").join("custom");
        let bundled = dir.join("mods/stats");
        fs::create_dir_all(&bundled).unwrap();
        let file = DLL.to_ascii_uppercase();
        fs::write(bundled.join(&file), b"custom meter").unwrap();
        fs::write(
            dir.join("pack.toml"),
            format!(
                r#"
[pack]
id = "custom"
name = "已有统计"
version = "1"
game_version = "{FIXTURE_BUILD_ID}"
me3_version = "{FIXTURE_ME3_VERSION}"

[[mods]]
name = "自带统计"
source = "bundled"
kind = "native"
path = "mods/stats"
entry = "{file}"
"#
            ),
        )
        .unwrap();
        let mut host = open(&root);
        host.set_meter_resources(resources(&root));
        let snapshot = host.set_damage_meter(&toggle(true)).unwrap();
        assert_eq!(snapshot.packs.len(), 1);
        assert_eq!(snapshot.environment.damage_meter.provided_packs, ["custom"]);
        assert!(
            host.meter_roots(ACCOUNT)
                .unwrap()
                .contains(&bundled.join("Records"))
        );
        bind_copy(&mut host, "custom");
        let profile = launch_profile(&mut host, "custom");
        assert_eq!(profile.matches("[[natives]]").count(), 1);
        assert!(profile.contains(bundled.join(&file).to_string_lossy().as_ref()));
        assert!(
            !data_dir(&snapshot)
                .join("matches")
                .join(ACCOUNT)
                .join("meter")
                .exists()
        );

        host.set_mod_enabled(&SetModEnabledRequest {
            pack_id: "custom".into(),
            index: 0,
            enabled: false,
        })
        .unwrap();
        let status = host.meter_status();
        assert!(status.enabled && status.provided_packs.is_empty());
        assert_eq!(status.disabled_packs, ["custom"]);
        assert!(
            !host
                .meter_roots(ACCOUNT)
                .unwrap()
                .contains(&bundled.join("Records"))
        );
        assert!(!launch_profile(&mut host, "custom").contains("[[natives]]"));
    }

    #[test]
    fn switching_steam_accounts_does_not_share_settings_or_accept_stale_requests() {
        let root = temp_root("meter-steam");
        let login = Arc::new(Mutex::new(Some(ACCOUNT.to_owned())));
        let mut host = steam_host(root.clone(), login.clone());
        host.set_meter_resources(resources(&root));
        host.set_damage_meter(&toggle(true)).unwrap();
        let other = root.join("appdata/Nightreign").join(OTHER);
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("NR0000.sl2"), b"other account").unwrap();
        *login.lock().unwrap() = Some(OTHER.into());
        assert_eq!(
            host.set_damage_meter(&toggle(false)).unwrap_err().code,
            "save-account-changed"
        );
        assert!(!host.snapshot().environment.damage_meter.enabled);
        assert_eq!(
            host.set_damage_meter(&toggle(true)).unwrap_err().code,
            "save-account-changed"
        );
        *login.lock().unwrap() = Some(ACCOUNT.into());
        assert!(host.snapshot().environment.damage_meter.enabled);
    }

    #[test]
    fn running_game_locks_the_meter_setting() {
        let (mut host, running, _) = watched_host("meter-running");
        let root = data_dir(&host.snapshot());
        host.set_meter_resources(resources(&root));
        running.store(true, Ordering::SeqCst);
        assert_eq!(
            host.set_damage_meter(&toggle(true)).unwrap_err().code,
            "game-running"
        );
        assert!(!host.meter_status().enabled);
    }

    #[test]
    fn updates_replace_binaries_but_keep_local_settings_and_records() {
        let root = temp_root("meter-upgrade");
        let source = resources(&root);
        let dest = root.join("data/meter");
        provision(&source, &dest).unwrap();
        let previous = dest.join("Records/previous.json");
        fs::create_dir_all(previous.parent().unwrap()).unwrap();
        fs::write(&previous, b"old record").unwrap();
        fs::write(dest.join(INI), b"user settings").unwrap();
        fs::write(source.join(DLL), b"updated meter").unwrap();
        provision(&source, &dest).unwrap();
        assert_eq!(fs::read(dest.join(DLL)).unwrap(), b"updated meter");
        assert_eq!(fs::read(dest.join(INI)).unwrap(), b"user settings");
        assert_eq!(fs::read(previous).unwrap(), b"old record");
    }
}

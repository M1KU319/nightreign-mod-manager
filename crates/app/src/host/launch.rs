//! 通过 me3 启动游戏：生成配置、启动进程、记录出发、收尾。

use std::{
    fs,
    path::{Path, PathBuf},
};

use nightferry_contract::{AppError, AppEvent, LaunchOutcome, LaunchRecord, PackRequest, Readiness};
use nightferry_domain::{
    Me3Profile, ModEntry, ModKind as DomainModKind, ModSource, ResolvedMod, Severity as DomainSeverity, SourceKind,
};
use nightferry_platform::LaunchOptions;

use super::{app_error, io_error, now_ms, platform_error, Host, PackState};

/// 出发记录只留最近这么多条。
const MAX_LAUNCH_RECORDS: usize = 50;

impl Host {
    /// 通过 me3 启动游戏：校验 → 生成 `.me3` → 启动 → 记一条出发记录。
    pub fn launch(&mut self, request: &PackRequest) -> Result<LaunchRecord, AppError> {
        self.reap_launches();
        let probe = self.probe();
        self.record_local_versions(&probe);
        let pack = self.pack(&request.pack_id)?;
        let (summary, issues) = self.summarize(pack, &probe);
        if summary.readiness == Readiness::Blocked {
            let blocker = issues
                .iter()
                .find(|issue| issue.severity == DomainSeverity::Blocker)
                .expect("有拦截项");
            let subject = blocker.subject.as_deref().map(|subject| format!("{subject}　")).unwrap_or_default();
            return Err(AppError {
                code: if blocker.code == "config-unsupported" { blocker.code } else { "not-ready" }.to_owned(),
                message: format!("现在不能出发：{subject}{}", blocker.message),
                hint: blocker.hint.clone(),
            });
        }
        let me3 = self
            .platform
            .locate_me3()
            .map_err(platform_error)?
            .ok_or_else(|| app_error("me3-missing", "没有找到 me3"))?;
        let data_dir = self.platform.app_data_dir().map_err(platform_error)?;
        let savefile = self
            .bound_save(&request.pack_id)
            .ok_or_else(|| app_error("save-unbound", "整合包没有绑定存档"))?;
        let mut mods = self.resolve_mods(pack, &data_dir)?;
        let added_meter = self.attach_damage_meter(pack, &mut mods)?;
        self.place_config(pack, &data_dir)?;

        let profile = Me3Profile::from_resolved(Some(savefile.clone()), &mods).render();
        let profile_path = data_dir.join("packs").join(&request.pack_id).join("profile.me3");
        if let Some(parent) = profile_path.parent() {
            fs::create_dir_all(parent).map_err(|error| io_error("无法创建整合包目录", error))?;
        }
        fs::write(&profile_path, profile).map_err(|error| io_error("无法写入 me3 配置", error))?;

        let mut command = self
            .platform
            .me3_command(&me3, &profile_path, &LaunchOptions::default())
            .map_err(platform_error)?;
        let child = command
            .spawn()
            .map_err(|error| app_error("launch-failed", format!("无法启动 me3：{error}")))?;

        let started = now_ms();
        let record = LaunchRecord {
            started_unix_ms: started,
            pack_id: request.pack_id.clone(),
            pack_name: pack.manifest.pack.name.clone(),
            save_file: savefile.as_str().to_owned(),
            mod_names: pack.manifest.enabled_mods().map(|entry| entry.name.clone())
                .chain(added_meter.then(|| "DamageMeter".to_owned())).collect(),
            outcome: LaunchOutcome::Running,
            detail: None,
        };
        self.children.push(child);
        self.watch_match_session();
        self.state.launches.insert(0, record.clone());
        self.state.launches.truncate(MAX_LAUNCH_RECORDS);
        self.state.active_pack_id = Some(request.pack_id.clone());
        if let Some(pack) = self
            .packs
            .iter_mut()
            .find(|pack| pack.manifest.pack.id.as_str() == request.pack_id)
        {
            pack.last_launched_unix_ms = Some(started);
        }
        self.persist();
        Ok(record)
    }

    /// 定时调用：收走已经退出的 me3 进程，更新出发记录并发事件；清掉已经落盘的待创建存档。
    pub fn poll_launches(&mut self) {
        self.reap_launches();
        let dir = self.probe().save_dir;
        if self.prune_pending(dir.as_deref()) {
            self.persist();
            self.emit(AppEvent::StateChanged { reason: "save-created-on-disk".into() });
        }
    }

    /// 清单里的每条 Mod 解析成 me3 认识的路径。
    ///
    /// 库里的对象按内容寻址存成 Mod 目录：原生 Mod 的 DLL 是 `<对象目录>/<entry>`，
    /// 资产包就是对象目录本身。随包 Mod 在整合包目录里。
    fn resolve_mods(&self, pack: &PackState, data_dir: &Path) -> Result<Vec<ResolvedMod>, AppError> {
        let pack_id = pack.manifest.pack.id.as_str();
        pack.manifest
            .enabled_mods()
            .map(|entry| {
                let root = self.mod_root(pack_id, data_dir, entry)?;
                let path = match entry.kind {
                    DomainModKind::Native => root.join(entry.entry.as_deref().unwrap_or_default()),
                    DomainModKind::Package => root,
                };
                Ok(ResolvedMod {
                    id: entry.profile_id(),
                    kind: entry.kind,
                    path: path.to_string_lossy().into_owned(),
                    enabled: entry.enabled,
                })
            })
            .collect()
    }
    pub(super) fn mod_root(&self, pack_id: &str, data_dir: &Path, entry: &ModEntry) -> Result<PathBuf, AppError> {
        match entry.source() {
            Ok(ModSource::Bundled { path }) => Ok(data_dir.join("packs").join(pack_id).join(path)),
            Ok(ModSource::Nexus { .. }) => {
                let id = entry
                    .blob_id()
                    .map_err(|_| app_error("mod-invalid", format!("「{}」的哈希不合法", entry.name)))?
                    .ok_or_else(|| {
                        app_error(
                            "mod-unverified",
                            format!("「{}」没有声明哈希，不知道它在库里的位置", entry.name),
                        )
                    })?;
                Ok(self.library.path(&id))
            }
            Err(error) => Err(app_error("mod-invalid", error.to_string())),
        }
    }

    /// 把整合包里的配置文件放进对应 Mod 的目录。
    ///
    /// 只有随包 Mod 做得到：库里的对象是所有整合包共用的，往里面写文件会影响别的整合包。
    /// 每个整合包自己的运行目录要等 Mod 库落盘之后再做。
    fn place_config(&self, pack: &PackState, data_dir: &Path) -> Result<(), AppError> {
        let pack_id = pack.manifest.pack.id.as_str();
        let pack_dir = data_dir.join("packs").join(pack_id);
        for config in &pack.manifest.config {
            let Some(entry) = pack
                .manifest
                .enabled_mods()
                .find(|entry| entry.name.trim().eq_ignore_ascii_case(config.for_mod.trim()))
            else {
                continue;
            };
            if entry.source != SourceKind::Bundled {
                return Err(app_error(
                    "config-unsupported",
                    format!(
                        "配置 {} 要放进库里的 Mod「{}」旁边；每个整合包自己的运行目录还没实现，这份整合包先不能出发",
                        config.file, entry.name
                    ),
                ));
            }
            let target = self.mod_root(pack_id, data_dir, entry)?.join(&config.target);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|error| io_error("无法创建 Mod 目录", error))?;
            }
            fs::copy(pack_dir.join(&config.file), &target)
                .map_err(|error| io_error(&format!("无法放置配置 {}", config.file), error))?;
        }
        Ok(())
    }

    /// 收走已经退出的 me3 进程，把出发记录改成已退出，并发 `launchChanged` 事件。
    pub(super) fn reap_launches(&mut self) {
        let mut exits = Vec::new();
        let mut index = 0;
        while index < self.children.len() {
            match self.children[index].try_wait() {
                Ok(Some(status)) => {
                    self.children.remove(index);
                    exits.push(status.code());
                }
                Ok(None) => index += 1,
                Err(_) => {
                    self.children.remove(index);
                    exits.push(None);
                }
            }
        }
        if exits.is_empty() {
            return;
        }
        for code in exits {
            let Some(record) = self
                .state
                .launches
                .iter_mut()
                .find(|record| matches!(record.outcome, LaunchOutcome::Running))
            else {
                continue;
            };
            record.outcome = match code {
                Some(code) => LaunchOutcome::Exited { code: Some(code) },
                None => LaunchOutcome::Failed,
            };
            let record = record.clone();
            self.emit(AppEvent::LaunchChanged { record });
        }
        self.persist();
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::test_support::*;
    use nightferry_contract::SetModEnabledRequest;
    use nightferry_domain::ConfigEntry;
    use std::{thread::sleep, time::Duration};

    #[test]
    fn launch_writes_the_profile_and_runs_me3() {
        let (mut host, _running, events) = watched_host("launch");
        let record = host
            .launch(&PackRequest {
                pack_id: "solo-prep".to_owned(),
            })
            .expect("出发");
        assert_eq!(record.pack_id, "solo-prep");
        assert_eq!(record.pack_name, "单人备战");
        assert_eq!(record.save_file, "NRP621F0F-01.sl2");
        assert_eq!(record.mod_names.len(), 5);
        assert_eq!(record.outcome, LaunchOutcome::Running);

        let snapshot = host.snapshot();
        assert_eq!(snapshot.active_pack_id.as_deref(), Some("solo-prep"));
        assert_eq!(snapshot.recent_launches.len(), 1);
        assert_eq!(pack(&snapshot, "solo-prep").last_launched_unix_ms, Some(record.started_unix_ms));

        let profile = fs::read_to_string(data_dir(&snapshot).join("packs").join("solo-prep").join("profile.me3"))
            .expect("me3 配置");
        assert!(profile.contains("savefile = 'NRP621F0F-01.sl2'"));
        assert!(profile.contains("start_online = false"));
        assert!(profile.contains("[[natives]]"));
        assert!(profile.contains("[[packages]]"));

        // 假 me3 把调用记进了日志。它是另一个进程，要等它写完。
        let log_path = root_path("launch").join("me3-invocations.log");
        let profile_tail = Path::new("packs").join("solo-prep").join("profile.me3");
        let mut logged = false;
        for _ in 0..100 {
            if let Ok(log) = fs::read_to_string(&log_path) {
                if log.contains("launch -p ") && log.contains(profile_tail.to_string_lossy().as_ref()) {
                    logged = true;
                    break;
                }
            }
            sleep(Duration::from_millis(20));
        }
        assert!(logged, "假 me3 没有记下这次调用");

        // 等假 me3 退出：记录变成已退出，并发出 launchChanged。
        let mut outcome = None;
        for _ in 0..100 {
            host.poll_launches();
            let snapshot = host.snapshot();
            let latest = snapshot.recent_launches.first().expect("记录");
            if latest.outcome != LaunchOutcome::Running {
                outcome = Some(latest.outcome.clone());
                break;
            }
            sleep(Duration::from_millis(20));
        }
        assert_eq!(outcome, Some(LaunchOutcome::Exited { code: Some(0) }));
        let events = events.lock().expect("事件");
        assert!(events.iter().any(|event| matches!(
            event,
            AppEvent::LaunchChanged { record } if record.outcome == LaunchOutcome::Exited { code: Some(0) }
        )));
        assert!(!host.has_watchers());
    }
    #[test]
    fn launch_refuses_when_blocked_or_config_unsupported() {
        let mut host = host("launch-refuse");
        let error = host
            .launch(&PackRequest {
                pack_id: "with-friends".to_owned(),
            })
            .expect_err("缺 Mod");
        assert_eq!(error.code, "not-ready");
        assert!(error.message.contains("夜雨"));

        // 停用缺文件的夜雨之后，配置投放成了唯一的阻碍：那份配置要放进库里的 Mod 旁边。
        let (mut host, _running, _events) = watched_host("launch-config");
        host.set_mod_enabled(&SetModEnabledRequest {
            pack_id: "with-friends".to_owned(),
            index: 1,
            enabled: false,
        })
        .expect("停用");
        let error = host
            .launch(&PackRequest {
                pack_id: "with-friends".to_owned(),
            })
            .expect_err("配置");
        assert_eq!(error.code, "config-unsupported");
        assert!(error.message.contains("nrsc_settings.ini"));

        // 随包 Mod 的配置直接放进它在整合包里的目录。
        host.set_mod_enabled(&SetModEnabledRequest {
            pack_id: "boss-practice".to_owned(),
            index: 1,
            enabled: false,
        })
        .expect("停用");
        host.manifest_mut("boss-practice").config.push(ConfigEntry {
            file: "config/practice.ini".to_owned(),
            for_mod: "练习模式补丁（自研）".to_owned(),
            target: "settings.ini".to_owned(),
        });
        let data_dir = self::data_dir(&host.snapshot());
        let pack_dir = data_dir.join("packs").join("boss-practice");
        fs::create_dir_all(pack_dir.join("config")).expect("配置目录");
        fs::write(pack_dir.join("config").join("practice.ini"), b"difficulty=hard").expect("配置文件");
        host.launch(&PackRequest {
            pack_id: "boss-practice".to_owned(),
        })
        .expect("出发");
        let placed = pack_dir.join("mods").join("practice-patch").join("settings.ini");
        assert_eq!(fs::read(placed).expect("放好的配置"), b"difficulty=hard");
    }
}

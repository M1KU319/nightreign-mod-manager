//! 存档隔离：新建副本、改绑、备份与还原。游戏运行期间拒绝一切写操作。

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use nightferry_contract::{
    AppError, BackupEntry, BackupSaveRequest, BindSaveRequest, CreateSaveRequest, NextSaveNameRequest,
    RestoreBackupRequest, SaveEntry, SaveRole, SetSaveTagsRequest, Snapshot,
};
use nightferry_domain::{scan_saves, PackId, SaveFileFact, SaveName, SaveSlot, VANILLA_SAVE};

use super::{app_error, io_error, now_ms, platform_error, Host, UNIX_EPOCH};
use crate::state::PendingSave;

/// 不绑到任何整合包的存档用这个保留标识生成文件名。
/// 真实整合包如果也叫这个名字，会和它共用序号，但文件名不会重复。
const UNBOUND_PACK_ID: &str = "unbound";

fn game_running_error() -> AppError {
    app_error("game-running", "游戏正在运行，退出游戏后再操作存档")
}

fn save_not_found(file_name: &str) -> AppError {
    app_error("save-not-found", format!("没有这个存档：{file_name}"))
}

/// 一个存档最多几个 tag。
const MAX_SAVE_TAGS: usize = 8;
/// 单个 tag 最多几个字符。
const MAX_SAVE_TAG_CHARS: usize = 20;

/// 整理标签：去首尾空白、丢掉空的、去重（保留首次出现的顺序），并检查长度和个数。
fn normalize_tags(tags: &[String]) -> Result<Vec<String>, AppError> {
    let mut cleaned: Vec<String> = Vec::new();
    for tag in tags {
        let tag = tag.trim();
        if tag.is_empty() {
            continue;
        }
        if tag.chars().count() > MAX_SAVE_TAG_CHARS {
            return Err(app_error(
                "save-tag-too-long",
                format!("tag 不能超过 {MAX_SAVE_TAG_CHARS} 个字符：{tag}"),
            ));
        }
        if tag.chars().any(char::is_control) {
            return Err(app_error("save-tag-invalid", "tag 不能包含控制字符"));
        }
        if cleaned.iter().any(|existing| existing == tag) {
            continue;
        }
        cleaned.push(tag.to_owned());
    }
    if cleaned.len() > MAX_SAVE_TAGS {
        return Err(app_error(
            "save-tag-too-many",
            format!("一个存档最多 {MAX_SAVE_TAGS} 个 tag"),
        ));
    }
    Ok(cleaned)
}

impl Host {
    /// 底本是别的存档时由宿主复制文件，连同 `.bak` 伴随文件。
    pub fn create_save(&mut self, request: &CreateSaveRequest) -> Result<Snapshot, AppError> {
        self.reap_launches();
        if self.game_running_now() {
            return Err(game_running_error());
        }
        let dir = self.save_dir()?;
        let slots = scan_saves(&save_facts(&dir));
        let base = slots
            .iter()
            .find(|slot| slot.name.as_str() == request.base_file)
            .ok_or_else(|| save_not_found(&request.base_file))?;
        if let Some(pack_id) = &request.bind_to_pack_id {
            self.pack(pack_id)?;
        }
        let name = self.next_name(&request.bind_to_pack_id, &slots)?;
        if base.vanilla {
            self.state.pending.insert(
                name.clone(),
                PendingSave {
                    base_file: base.name.as_str().to_owned(),
                    created_unix_ms: now_ms(),
                },
            );
        } else {
            let companion = base.name.backup_companion();
            fs::copy(dir.join(base.name.as_str()), dir.join(&name))
                .map_err(|error| io_error("无法复制存档", error))?;
            if dir.join(&companion).is_file() {
                let target = SaveName::parse(&name).expect("刚生成的名字").backup_companion();
                fs::copy(dir.join(&companion), dir.join(target))
                    .map_err(|error| io_error("无法复制存档的伴随文件", error))?;
            }
        }
        if let Some(pack_id) = &request.bind_to_pack_id {
            self.state.bindings.insert(pack_id.clone(), name);
        }
        self.persist();
        Ok(self.snapshot())
    }

    /// 下一个存档的文件名，只算不动：界面对话框里显示用。
    pub fn next_save_name(&mut self, request: &NextSaveNameRequest) -> Result<String, AppError> {
        self.reap_launches();
        let dir = self.save_dir()?;
        self.next_name(&request.bind_to_pack_id, &scan_saves(&save_facts(&dir)))
    }

    /// 把一个存档绑定给整合包，或解除绑定。一个存档只绑一个整合包。
    pub fn bind_save(&mut self, request: &BindSaveRequest) -> Result<Snapshot, AppError> {
        self.reap_launches();
        self.pack(&request.pack_id)?;
        if self.game_running_now() {
            return Err(game_running_error());
        }
        match &request.save_file {
            None => {
                self.state.bindings.remove(&request.pack_id);
            }
            Some(file) => {
                let name = SaveName::parse(file)
                    .map_err(|_| app_error("save-invalid", format!("存档文件名不合法：{file}")))?;
                if name.is_vanilla() {
                    return Err(app_error("save-vanilla", "原版存档只读，不能绑定给整合包"));
                }
                let dir = self.save_dir()?;
                if !dir.join(file).is_file() && !self.state.pending.contains_key(file) {
                    return Err(save_not_found(file));
                }
                self.state.bindings.retain(|_, bound| bound != file);
                self.state.bindings.insert(request.pack_id.clone(), file.clone());
            }
        }
        self.persist();
        Ok(self.snapshot())
    }

    /// 备份一个存档到本程序的数据目录。游戏运行期间不做：文件可能正被改写。
    pub fn backup_save(&mut self, request: &BackupSaveRequest) -> Result<Snapshot, AppError> {
        self.reap_launches();
        if self.game_running_now() {
            return Err(game_running_error());
        }
        let dir = self.save_dir()?;
        let slots = scan_saves(&save_facts(&dir));
        let slot = slots
            .iter()
            .find(|slot| slot.name.as_str() == request.file_name)
            .ok_or_else(|| save_not_found(&request.file_name))?;
        self.backup_files(&dir, slot.name.as_str(), &slot.name.backup_companion())?;
        self.persist();
        Ok(self.snapshot())
    }

    /// 用一份备份覆盖存档。覆盖前先自动备份当前内容；原版存档永远不能被覆盖。
    pub fn restore_backup(&mut self, request: &RestoreBackupRequest) -> Result<Snapshot, AppError> {
        self.reap_launches();
        if self.game_running_now() {
            return Err(game_running_error());
        }
        let backup = self
            .state
            .backups
            .iter()
            .find(|backup| backup.id == request.backup_id)
            .cloned()
            .ok_or_else(|| app_error("backup-not-found", format!("没有这份备份：{}", request.backup_id)))?;
        if backup.save_file == VANILLA_SAVE {
            return Err(app_error("save-vanilla", "原版存档只读，不能还原覆盖"));
        }
        let dir = self.save_dir()?;
        let slots = scan_saves(&save_facts(&dir));
        let slot = slots
            .iter()
            .find(|slot| slot.name.as_str() == backup.save_file)
            .ok_or_else(|| save_not_found(&backup.save_file))?;
        let companion = slot.name.backup_companion();
        self.backup_files(&dir, slot.name.as_str(), &companion)?;

        let backups = self.platform.app_data_dir().map_err(platform_error)?.join("backups");
        fs::copy(backups.join(&backup.id), dir.join(&backup.save_file))
            .map_err(|error| io_error("无法还原存档", error))?;
        let saved_companion = backups.join(format!("{}.bak", backup.id));
        if saved_companion.is_file() {
            fs::copy(saved_companion, dir.join(&companion))
                .map_err(|error| io_error("无法还原存档的伴随文件", error))?;
        }
        self.persist();
        Ok(self.snapshot())
    }

    fn save_dir(&self) -> Result<PathBuf, AppError> {
        self.probe()
            .save_dir
            .ok_or_else(|| app_error("no-save-account", "没有找到存档目录（%APPDATA%\\Nightreign\\<SteamID>）"))
    }
    fn next_name(&self, bind_to_pack_id: &Option<String>, slots: &[SaveSlot]) -> Result<String, AppError> {
        let pack = PackId::new(bind_to_pack_id.as_deref().unwrap_or(UNBOUND_PACK_ID))
            .map_err(|error| app_error("pack-invalid", error.to_string()))?;
        let prefix = format!("NRP{}-", pack.fingerprint());
        let highest = slots
            .iter()
            .map(|slot| slot.name.as_str())
            .chain(self.state.pending.keys().map(String::as_str))
            .filter_map(|name| name.strip_prefix(&prefix)?.strip_suffix(".sl2")?.parse::<u16>().ok())
            .max()
            .unwrap_or(0);
        SaveName::generate(&pack, highest + 1)
            .map(|name| name.as_str().to_owned())
            .map_err(|_| app_error("save-sequence-exhausted", "这个整合包的存档序号已用尽（最多 99 个）"))
    }

    /// 把存档和它的伴随文件复制到本程序的数据目录，记一条备份。返回备份大小。
    fn backup_files(&mut self, dir: &Path, file_name: &str, companion: &str) -> Result<u64, AppError> {
        let backups = self.platform.app_data_dir().map_err(platform_error)?.join("backups");
        fs::create_dir_all(&backups).map_err(|error| io_error("无法创建备份目录", error))?;
        let created_unix_ms = now_ms();
        let id = format!("{created_unix_ms}-{file_name}");
        let mut size_bytes = 0;
        for (source, target) in [
            (dir.join(file_name), backups.join(&id)),
            (dir.join(companion), backups.join(format!("{id}.bak"))),
        ] {
            if !source.is_file() {
                continue;
            }
            fs::copy(&source, &target)
                .map_err(|error| io_error(&format!("无法备份 {}", source.display()), error))?;
            size_bytes += fs::metadata(&target).map(|meta| meta.len()).unwrap_or(0);
        }
        self.state.backups.insert(
            0,
            BackupEntry {
                id,
                save_file: file_name.to_owned(),
                created_unix_ms,
                size_bytes,
            },
        );
        Ok(size_bytes)
    }

    /// 改一个存档的 tag（整份替换，空列表表示清空）。
    ///
    /// tag 只是本程序记的备注，不动存档文件，所以游戏运行期间也可以改；
    /// 原版存档和还没落盘的存档也能打。
    pub fn set_save_tags(&mut self, request: &SetSaveTagsRequest) -> Result<Snapshot, AppError> {
        self.reap_launches();
        let dir = self.save_dir()?;
        let slots = scan_saves(&save_facts(&dir));
        let exists = slots.iter().any(|slot| slot.name.as_str() == request.file_name)
            || self.state.pending.contains_key(&request.file_name);
        if !exists {
            return Err(save_not_found(&request.file_name));
        }
        let tags = normalize_tags(&request.tags)?;
        if tags.is_empty() {
            self.state.save_tags.remove(&request.file_name);
        } else {
            self.state.save_tags.insert(request.file_name.clone(), tags);
        }
        self.persist();
        Ok(self.snapshot())
    }

    /// me3 已经把待创建的存档复制出来了，就不再算待创建。
    pub(super) fn prune_pending(&mut self, dir: Option<&Path>) -> bool {
        let Some(dir) = dir else {
            return false;
        };
        let before = self.state.pending.len();
        self.state.pending.retain(|name, _| !dir.join(name).is_file());
        self.state.pending.len() != before
    }

    /// 存档文件没了，它的 tag 也不留。
    pub(super) fn prune_tags(&mut self, existing: &BTreeSet<String>) -> bool {
        let before = self.state.save_tags.len();
        self.state.save_tags.retain(|name, _| existing.contains(name));
        self.state.save_tags.len() != before
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn save_entry(
        &self,
        file_name: &str,
        vanilla: bool,
        size_bytes: u64,
        modified_unix_ms: i64,
        has_backup_companion: bool,
        running: bool,
        pending: bool,
    ) -> SaveEntry {
        let owner = self.packs.iter().find(|pack| {
            self.bound_save(pack.manifest.pack.id.as_str())
                .is_some_and(|save| save.as_str() == file_name)
        });
        SaveEntry {
            file_name: file_name.to_owned(),
            role: if vanilla { SaveRole::Vanilla } else { SaveRole::Modded },
            size_bytes,
            modified_unix_ms,
            has_backup_companion,
            bound_pack_id: owner.map(|pack| pack.manifest.pack.id.as_str().to_owned()),
            bound_pack_name: owner.map(|pack| pack.manifest.pack.name.clone()),
            // 游戏运行期间所有存档都不可写；原版存档永远不可写；还没落盘的存档没有内容可写。
            writable: !running && !vanilla && !pending,
            pending,
            tags: self.state.save_tags.get(file_name).cloned().unwrap_or_default(),
        }
    }

}

/// 读存档目录里的全部文件；不是存档的文件由 `scan_saves` 过滤掉。
pub(super) fn save_facts(dir: &Path) -> Vec<SaveFileFact> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let file_name = entry.file_name().into_string().ok()?;
            let metadata = entry.metadata().ok()?;
            if !metadata.is_file() {
                return None;
            }
            let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
            Some(SaveFileFact {
                file_name,
                size_bytes: metadata.len(),
                modified_unix_ms: modified.as_millis() as i64,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        host::test_support::*,
        sample::{prepare_sample_saves, sample_packs},
    };
    use nightferry_contract::PackRequest;
    use nightferry_platform::fixture::FixturePlatform;
    use std::sync::atomic::Ordering;

    #[test]
    fn saves_are_read_from_disk_and_follow_the_binding() {
        let mut host = host("saves");
        let snapshot = host.snapshot();
        let names: Vec<&str> = snapshot.saves.iter().map(|save| save.file_name.as_str()).collect();
        assert_eq!(
            names,
            [
                "NR0000.sl2",
                "NRP4BB9A3-01.sl2",
                "NRP621F0F-01.sl2",
                "NRP621F0F-02.sl2",
                "NRP8E761E-01.sl2"
            ]
        );

        let vanilla = &snapshot.saves[0];
        assert_eq!(vanilla.role, SaveRole::Vanilla);
        assert!(!vanilla.writable);
        assert!(vanilla.has_backup_companion);
        assert_eq!(vanilla.bound_pack_id, None);

        let friends = snapshot
            .saves
            .iter()
            .find(|save| save.file_name == "NRP8E761E-01.sl2")
            .expect("存档");
        assert_eq!(friends.role, SaveRole::Modded);
        assert!(friends.writable);
        assert!(!friends.pending);
        assert_eq!(friends.bound_pack_id.as_deref(), Some("with-friends"));
        assert_eq!(friends.bound_pack_name.as_deref(), Some("和好友联机"));
        assert!(friends.size_bytes > 0);

        let orphan = snapshot
            .saves
            .iter()
            .find(|save| save.file_name == "NRP621F0F-02.sl2")
            .expect("存档");
        assert_eq!(orphan.bound_pack_id, None);
    }
    #[test]
    fn creating_from_vanilla_reserves_a_name_and_binds_it() {
        let mut host = host("create-pending");
        let request = NextSaveNameRequest {
            bind_to_pack_id: Some("with-friends".to_owned()),
        };
        assert_eq!(host.next_save_name(&request).expect("下一个名字"), "NRP8E761E-02.sl2");

        let snapshot = host
            .create_save(&CreateSaveRequest {
                base_file: VANILLA_SAVE.to_owned(),
                bind_to_pack_id: Some("with-friends".to_owned()),
            })
            .expect("新建");
        let created = snapshot
            .saves
            .iter()
            .find(|save| save.file_name == "NRP8E761E-02.sl2")
            .expect("新存档");
        assert!(created.pending);
        assert!(!created.writable);
        assert_eq!(created.bound_pack_id.as_deref(), Some("with-friends"));
        assert!(!save_dir(&snapshot).join("NRP8E761E-02.sl2").exists());

        // 绑定换成了新存档；原来的存档还在，只是没人绑。
        assert_eq!(pack(&snapshot, "with-friends").bound_save.as_deref(), Some("NRP8E761E-02.sl2"));
        assert_eq!(host.next_save_name(&request).expect("再下一个"), "NRP8E761E-03.sl2");
    }
    #[test]
    fn copying_a_modded_save_writes_the_file() {
        let mut host = host("create-copy");
        let snapshot = host
            .create_save(&CreateSaveRequest {
                base_file: "NRP8E761E-01.sl2".to_owned(),
                bind_to_pack_id: Some("boss-practice".to_owned()),
            })
            .expect("复制");
        let dir = save_dir(&snapshot);
        let source = fs::read(dir.join("NRP8E761E-01.sl2")).expect("底本");
        assert_eq!(fs::read(dir.join("NRP4BB9A3-02.sl2")).expect("新存档"), source);
        assert_eq!(
            fs::read(dir.join("NRP4BB9A3-02.sl2.bak")).expect("伴随文件"),
            fs::read(dir.join("NRP8E761E-01.sl2.bak")).expect("底本的伴随文件")
        );
        let created = snapshot
            .saves
            .iter()
            .find(|save| save.file_name == "NRP4BB9A3-02.sl2")
            .expect("新存档");
        assert!(!created.pending);
        assert!(created.writable);
        assert!(created.has_backup_companion);
        assert_eq!(created.size_bytes, source.len() as u64);
        assert_eq!(created.bound_pack_id.as_deref(), Some("boss-practice"));
    }
    #[test]
    fn save_writes_are_refused_while_the_game_runs() {
        let (mut host, running, _events) = watched_host("running");
        running.store(true, Ordering::SeqCst);

        let error = host
            .create_save(&CreateSaveRequest {
                base_file: VANILLA_SAVE.to_owned(),
                bind_to_pack_id: None,
            })
            .expect_err("运行中");
        assert_eq!(error.code, "game-running");
        let error = host
            .bind_save(&BindSaveRequest {
                pack_id: "solo-prep".to_owned(),
                save_file: None,
            })
            .expect_err("运行中");
        assert_eq!(error.code, "game-running");
        let error = host
            .backup_save(&BackupSaveRequest {
                file_name: VANILLA_SAVE.to_owned(),
            })
            .expect_err("运行中");
        assert_eq!(error.code, "game-running");
        let error = host
            .launch(&PackRequest {
                pack_id: "solo-prep".to_owned(),
            })
            .expect_err("运行中");
        assert_eq!(error.code, "not-ready");

        let snapshot = host.snapshot();
        assert!(snapshot.environment.game_running);
        assert!(snapshot.saves.iter().all(|save| !save.writable));
        assert!(snapshot.backups.is_empty());
    }
    #[test]
    fn binding_follows_the_rules() {
        let mut host = host("bind");
        let error = host
            .bind_save(&BindSaveRequest {
                pack_id: "solo-prep".to_owned(),
                save_file: Some(VANILLA_SAVE.to_owned()),
            })
            .expect_err("原版只读");
        assert_eq!(error.code, "save-vanilla");
        let error = host
            .bind_save(&BindSaveRequest {
                pack_id: "solo-prep".to_owned(),
                save_file: Some("NRP000000-01.sl2".to_owned()),
            })
            .expect_err("没有这个存档");
        assert_eq!(error.code, "save-not-found");
        let error = host
            .bind_save(&BindSaveRequest {
                pack_id: "nope".to_owned(),
                save_file: None,
            })
            .expect_err("没有这个整合包");
        assert_eq!(error.code, "pack-not-found");

        // 把 with-friends 的存档改绑给 solo-prep：with-friends 变成未绑定。
        let snapshot = host
            .bind_save(&BindSaveRequest {
                pack_id: "solo-prep".to_owned(),
                save_file: Some("NRP8E761E-01.sl2".to_owned()),
            })
            .expect("改绑");
        assert_eq!(pack(&snapshot, "solo-prep").bound_save.as_deref(), Some("NRP8E761E-01.sl2"));
        assert_eq!(pack(&snapshot, "with-friends").bound_save, None);
        let codes: Vec<&str> = pack(&snapshot, "with-friends").issues.iter().map(|issue| issue.code.as_str()).collect();
        assert_eq!(codes[0], "save-unbound");

        let snapshot = host
            .bind_save(&BindSaveRequest {
                pack_id: "solo-prep".to_owned(),
                save_file: None,
            })
            .expect("解绑");
        assert_eq!(pack(&snapshot, "solo-prep").bound_save, None);
    }
    #[test]
    fn backup_and_restore_round_trip() {
        let mut host = host("backup");
        let before = host.snapshot();
        let dir = save_dir(&before);
        let original = fs::read(dir.join("NRP8E761E-01.sl2")).expect("存档");

        let snapshot = host
            .backup_save(&BackupSaveRequest {
                file_name: "NRP8E761E-01.sl2".to_owned(),
            })
            .expect("备份");
        assert_eq!(snapshot.backups.len(), 1);
        let backup = snapshot.backups[0].clone();
        assert_eq!(backup.save_file, "NRP8E761E-01.sl2");
        assert!(backup.size_bytes > 0);
        let backups = data_dir(&snapshot).join("backups");
        assert!(backups.join(&backup.id).is_file());
        assert!(backups.join(format!("{}.bak", backup.id)).is_file());

        // 存档被改写后还原，内容回到备份时的样子；还原前自动备份了被覆盖的内容。
        fs::write(dir.join("NRP8E761E-01.sl2"), b"changed").expect("改写");
        let snapshot = host
            .restore_backup(&RestoreBackupRequest {
                backup_id: backup.id.clone(),
            })
            .expect("还原");
        assert_eq!(fs::read(dir.join("NRP8E761E-01.sl2")).expect("存档"), original);
        assert_eq!(snapshot.backups.len(), 2);
        assert_eq!(snapshot.backups[0].save_file, "NRP8E761E-01.sl2");

        // 原版存档可以备份，但永远不能被还原覆盖。
        let snapshot = host
            .backup_save(&BackupSaveRequest {
                file_name: VANILLA_SAVE.to_owned(),
            })
            .expect("备份原版");
        let error = host
            .restore_backup(&RestoreBackupRequest {
                backup_id: snapshot.backups[0].id.clone(),
            })
            .expect_err("原版只读");
        assert_eq!(error.code, "save-vanilla");
        let error = host
            .restore_backup(&RestoreBackupRequest {
                backup_id: "nope".to_owned(),
            })
            .expect_err("没有这份备份");
        assert_eq!(error.code, "backup-not-found");
    }
    #[test]
    fn pending_save_leaves_the_list_once_the_file_exists() {
        let mut host = host("pending-done");
        let request = NextSaveNameRequest { bind_to_pack_id: None };
        let expected = host.next_save_name(&request).expect("下一个名字");
        let snapshot = host
            .create_save(&CreateSaveRequest {
                base_file: VANILLA_SAVE.to_owned(),
                bind_to_pack_id: None,
            })
            .expect("新建");
        let created = snapshot
            .saves
            .iter()
            .find(|save| save.pending)
            .expect("待创建的存档")
            .file_name
            .clone();
        // 不绑定时用保留标识的指纹生成文件名，序号从 1 开始。
        assert_eq!(created, expected);
        assert_eq!(created, "NRP0E2A58-01.sl2");
        assert!(host.has_watchers());

        // me3 首次启动时把它复制出来。
        fs::write(save_dir(&snapshot).join(&created), b"me3 copied").expect("复制");
        let snapshot = host.snapshot();
        let entry = snapshot
            .saves
            .iter()
            .find(|save| save.file_name == created)
            .expect("还在列表里");
        assert!(!entry.pending);
        assert_eq!(entry.size_bytes, 10);
        assert_eq!(entry.bound_pack_id, None);
        assert!(!host.has_watchers());
    }
    fn tags_of(snapshot: &Snapshot, file_name: &str) -> Vec<String> {
        snapshot
            .saves
            .iter()
            .find(|save| save.file_name == file_name)
            .expect("存档")
            .tags
            .clone()
    }

    #[test]
    fn tags_are_trimmed_deduplicated_and_limited() {
        let mut host = host("tags");
        let request = |tags: &[&str]| SetSaveTagsRequest {
            file_name: "NRP8E761E-01.sl2".to_owned(),
            tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
        };
        let snapshot = host
            .set_save_tags(&request(&["  改过数据 ", "联机", "改过数据", "   "]))
            .expect("打标签");
        assert_eq!(tags_of(&snapshot, "NRP8E761E-01.sl2"), ["改过数据", "联机"]);

        // 太长、太多、带控制字符都被拒绝，原来的标签不变。
        let too_long = "标".repeat(21);
        let error = host.set_save_tags(&request(&[&too_long])).expect_err("太长");
        assert_eq!(error.code, "save-tag-too-long");
        let many: Vec<String> = (0..9).map(|n| format!("tag{n}")).collect();
        let error = host
            .set_save_tags(&SetSaveTagsRequest {
                file_name: "NRP8E761E-01.sl2".to_owned(),
                tags: many,
            })
            .expect_err("太多");
        assert_eq!(error.code, "save-tag-too-many");
        let error = host.set_save_tags(&request(&["带\n换行"])).expect_err("控制字符");
        assert_eq!(error.code, "save-tag-invalid");
        let snapshot = host.snapshot();
        assert_eq!(tags_of(&snapshot, "NRP8E761E-01.sl2"), ["改过数据", "联机"]);

        let snapshot = host.set_save_tags(&request(&[])).expect("清空");
        assert!(tags_of(&snapshot, "NRP8E761E-01.sl2").is_empty());
    }

    #[test]
    fn tags_are_allowed_while_the_game_runs_and_on_any_save() {
        let (mut host, running, _events) = watched_host("tags-running");
        let created = host
            .create_save(&CreateSaveRequest {
                base_file: VANILLA_SAVE.to_owned(),
                bind_to_pack_id: None,
            })
            .expect("新建");
        let pending = created
            .saves
            .iter()
            .find(|save| save.pending)
            .expect("待创建的存档")
            .file_name
            .clone();
        running.store(true, Ordering::SeqCst);

        // 原版存档和还没落盘的存档都能打 tag；改绑仍然被拒绝。
        let snapshot = host
            .set_save_tags(&SetSaveTagsRequest {
                file_name: VANILLA_SAVE.to_owned(),
                tags: vec!["原版".to_owned()],
            })
            .expect("原版");
        assert_eq!(tags_of(&snapshot, VANILLA_SAVE), ["原版"]);
        let snapshot = host
            .set_save_tags(&SetSaveTagsRequest {
                file_name: pending.clone(),
                tags: vec!["待复制".to_owned()],
            })
            .expect("待创建");
        assert_eq!(tags_of(&snapshot, &pending), ["待复制"]);
        let error = host
            .bind_save(&BindSaveRequest {
                pack_id: "solo-prep".to_owned(),
                save_file: None,
            })
            .expect_err("运行中");
        assert_eq!(error.code, "game-running");

        let error = host
            .set_save_tags(&SetSaveTagsRequest {
                file_name: "GraphicsConfig.ini".to_owned(),
                tags: vec!["x".to_owned()],
            })
            .expect_err("不是存档");
        assert_eq!(error.code, "save-not-found");
    }

    #[test]
    fn tags_survive_a_restart_and_vanish_with_the_save() {
        let root = temp_root("tags-state");
        let state_file = root.join("data").join("state.json");
        let fixture = FixturePlatform::new(root.clone()).expect("夹具");
        let bindings = prepare_sample_saves(&fixture).expect("示例存档");
        let mut host = Host::new(Box::new(fixture), sample_packs(), memory_library(root.clone()), false)
            .with_state_file(state_file.clone());
        for (pack_id, name) in bindings {
            host.set_bound_save(&pack_id, Some(name)).expect("绑定");
        }
        for (file_name, tag) in [("NRP8E761E-01.sl2", "改过数据"), ("NRP621F0F-02.sl2", "旧的")] {
            host.set_save_tags(&SetSaveTagsRequest {
                file_name: file_name.to_owned(),
                tags: vec![tag.to_owned()],
            })
            .expect("打标签");
        }
        drop(host);

        // 重开：标签还在；删掉一个存档后，它的标签被清掉。
        let fixture = FixturePlatform::new(root.clone()).expect("夹具");
        prepare_sample_saves(&fixture).expect("示例存档");
        let mut host =
            Host::new(Box::new(fixture), sample_packs(), memory_library(root), false).with_state_file(state_file);
        let dir = save_dir(&host.snapshot());
        fs::remove_file(dir.join("NRP621F0F-02.sl2")).expect("删除存档");
        let snapshot = host.snapshot();
        assert_eq!(tags_of(&snapshot, "NRP8E761E-01.sl2"), ["改过数据"]);
        assert!(snapshot.saves.iter().all(|save| save.file_name != "NRP621F0F-02.sl2"));
        assert!(!host.state.save_tags.contains_key("NRP621F0F-02.sl2"));
    }

    #[test]
    fn state_file_round_trips_bindings_backups_and_pending_saves() {
        let root = temp_root("state");
        let state_file = root.join("data").join("state.json");
        {
            let fixture = FixturePlatform::new(root.clone()).expect("夹具");
            let bindings = prepare_sample_saves(&fixture).expect("示例存档");
            let mut host = Host::new(Box::new(fixture), sample_packs(), memory_library(root.clone()), false)
                .with_state_file(state_file.clone());
            for (pack_id, name) in bindings {
                host.set_bound_save(&pack_id, Some(name)).expect("绑定");
            }
            host.backup_save(&BackupSaveRequest {
                file_name: "NRP8E761E-01.sl2".to_owned(),
            })
            .expect("备份");
            host.create_save(&CreateSaveRequest {
                base_file: VANILLA_SAVE.to_owned(),
                bind_to_pack_id: None,
            })
            .expect("新建");
        }
        assert!(state_file.is_file());

        // 重新启动：状态从文件读回来。
        let fixture = FixturePlatform::new(root.clone()).expect("夹具");
        prepare_sample_saves(&fixture).expect("示例存档");
        let mut host = Host::new(Box::new(fixture), sample_packs(), memory_library(root.clone()), false).with_state_file(state_file);
        let snapshot = host.snapshot();
        assert!(!snapshot.sample);
        assert_eq!(pack(&snapshot, "with-friends").bound_save.as_deref(), Some("NRP8E761E-01.sl2"));
        assert_eq!(snapshot.backups.len(), 1);
        assert_eq!(snapshot.saves.iter().filter(|save| save.pending).count(), 1);
    }
}

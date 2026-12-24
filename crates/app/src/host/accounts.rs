//! 只接受平台实际列出的 SteamID64，界面不能指定任意文件系统路径。

use std::{path::PathBuf, sync::LazyLock};

use nightferry_contract::{
    AppError, SaveAccount, SaveDiscovery, SelectSaveAccountRequest, Snapshot,
};
use nightferry_platform::{Platform, SaveAccount as LocalAccount};

use super::{Host, app_error};
use crate::state::AccountState;

pub(super) struct SaveScan {
    pub selected: Option<LocalAccount>,
    pub info: SaveDiscovery,
}

pub(super) fn display_account(account: &LocalAccount) -> SaveAccount {
    SaveAccount {
        steam_id: account.steam_id.clone(),
        dir: account.dir.to_string_lossy().into_owned(),
        vanilla_present: account.has_vanilla_save,
    }
}

impl SaveScan {
    pub fn read(platform: &dyn Platform, manual: Option<&str>) -> Self {
        let active = platform.active_steam_id();
        // 一旦 Steam 报告当前用户，就不沿用离线时手选的账号。
        let manual = manual.filter(|_| active.is_none());
        let mut info = SaveDiscovery {
            root: platform
                .save_root()
                .map(|dir| dir.to_string_lossy().into_owned()),
            active_steam_id: active,
            manual_steam_id: manual.map(str::to_owned),
            ..SaveDiscovery::default()
        };
        let accounts = match platform.save_accounts() {
            Ok(accounts) => accounts,
            Err(error) => {
                info.error = Some(error.to_string());
                return Self {
                    selected: None,
                    info,
                };
            }
        };
        if info.root.is_none() {
            info.root = accounts
                .first()
                .and_then(|a| a.dir.parent())
                .map(|p| p.to_string_lossy().into_owned());
        }
        info.accounts = accounts.iter().map(display_account).collect();
        let selected = match info.active_steam_id.as_deref().or(manual) {
            Some(id) => accounts.into_iter().find(|account| account.steam_id == id),
            None if accounts.len() == 1 => accounts.into_iter().next(),
            None => None,
        };
        Self { selected, info }
    }
}

fn changed() -> AppError {
    app_error(
        "save-account-changed",
        "Steam 账号或存档位置已变化，请到「存档」重新扫描后再试",
    )
}

impl Host {
    pub(super) fn scan_accounts(&self) -> SaveScan {
        let mut scan = SaveScan::read(self.platform.as_ref(), self.manual_steam_id.as_deref());
        scan.info.has_unassigned_data = self.state.unassigned.is_some();
        scan
    }

    /// 仅探测账号目录和登录状态，发生变化才通知前端重新取快照。
    /// 探测本身不能直接更改旧窗口正在操作的账号。
    pub fn poll_save_accounts(&mut self) {
        let Some(previous) = &self.last_discovery else {
            return;
        };
        let info = self.scan_accounts().info;
        if &info != previous {
            self.last_discovery = Some(info);
            self.emit(nightferry_contract::AppEvent::StateChanged {
                reason: "save-accounts-changed".into(),
            });
        }
    }

    /// 选择只对本次运行生效，避免下次启动时把上次的手动选择当成 Steam 登录状态。
    pub fn select_save_account(
        &mut self,
        request: &SelectSaveAccountRequest,
    ) -> Result<Snapshot, AppError> {
        let mut scan = SaveScan::read(self.platform.as_ref(), request.steam_id.as_deref());
        if let Some(id) = &request.steam_id
            && scan
                .selected
                .as_ref()
                .is_none_or(|account| &account.steam_id != id)
        {
            return Err(app_error(
                "save-account-invalid",
                "该账号不可用，请重新扫描并确认 Steam 当前登录的账号",
            ));
        }
        scan.info.has_unassigned_data = self.state.unassigned.is_some();
        Ok(self.snapshot_for(scan))
    }

    /// IPC 在持有同一个宿主锁时核对界面上显示的账号，再执行操作。
    pub fn ensure_save_account(&self, steam_id: &str) -> Result<(), AppError> {
        match &self.current_account {
            Some(account) if account.steam_id == steam_id => Ok(()),
            _ => Err(changed()),
        }
    }

    /// 写入前重新读本机状态。账号变化时必须先刷新界面，绝不把旧请求转给新账号。
    pub(super) fn save_dir(&self) -> Result<PathBuf, AppError> {
        let scan = self.scan_accounts();
        if let Some(error) = scan.info.error {
            return Err(app_error("save-scan-failed", error));
        }
        match (&self.current_account, scan.selected) {
            (Some(current), Some(found))
                if current.steam_id == found.steam_id && current.dir == found.dir =>
            {
                Ok(found.dir)
            }
            (None, None) => Err(app_error(
                "no-save-account",
                "请在「存档」确认 Steam 存档位置",
            )),
            _ => Err(changed()),
        }
    }

    pub(super) fn save_data(&self) -> &AccountState {
        static EMPTY: LazyLock<AccountState> = LazyLock::new(AccountState::default);
        self.current_account
            .as_ref()
            .and_then(|account| self.state.accounts.get(&account.steam_id))
            .unwrap_or(&EMPTY)
    }

    pub(super) fn save_data_mut(&mut self) -> Result<&mut AccountState, AppError> {
        let account = self.current_account.as_ref().ok_or_else(changed)?;
        Ok(self
            .state
            .accounts
            .entry(account.steam_id.clone())
            .or_default())
    }

    pub(super) fn update_save_data(
        &mut self,
        edit: impl FnOnce(&mut AccountState),
    ) -> Result<(), AppError> {
        let before = self.save_data().clone();
        edit(self.save_data_mut()?);
        if let Err(error) = self.persist_state() {
            *self.save_data_mut()? = before;
            return Err(error);
        }
        Ok(())
    }

    /// 旧格式只有文件名。无法确认归属的内容保留在状态文件中，禁止跨账号还原。
    pub(super) fn migrate_legacy_saves(&mut self) {
        let mut legacy = std::mem::take(&mut self.state.legacy);
        if legacy == AccountState::default() {
            return;
        }
        let scan = self.scan_accounts();
        if let Some(account) = scan
            .selected
            .filter(|_| scan.info.accounts.len() == 1 && self.state.accounts.is_empty())
        {
            let backups = std::mem::take(&mut legacy.backups);
            self.state.accounts.insert(account.steam_id, legacy);
            legacy = AccountState {
                backups,
                ..AccountState::default()
            };
        }
        if legacy != AccountState::default() {
            self.state.unassigned = Some(legacy);
        }
        self.persist();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::test_support::{save_dir, steam_host, temp_root};
    use nightferry_contract::{
        BackupSaveRequest, BindSaveRequest, CreateSaveRequest, PackRequest, RestoreBackupRequest,
        SetSaveTagsRequest,
    };
    use std::{
        fs,
        sync::{Arc, Mutex},
    };

    const A: &str = "76561198000000000";
    const B: &str = "76561198000000001";
    const FILE: &str = "NRPABCDEF-01.sl2";

    fn choose(id: &str) -> SelectSaveAccountRequest {
        SelectSaveAccountRequest {
            steam_id: Some(id.into()),
        }
    }

    #[test]
    fn matches_logged_in_user_even_if_not_first_and_never_falls_back_to_other_users() {
        let root = temp_root("active-steam");
        let b = root.join("appdata/Nightreign").join(B);
        fs::create_dir_all(&b).unwrap();
        fs::write(b.join("NR0000.sl2"), b"other").unwrap();
        let login = Arc::new(Mutex::new(Some(B.into())));
        let mut host = steam_host(root, login.clone());
        let snapshot = host.snapshot();
        assert_eq!(save_dir(&snapshot), b);
        assert_eq!(snapshot.environment.save_discovery.accounts.len(), 2);
        assert_eq!(snapshot.saves[0].size_bytes, 5);
        assert!(host.select_save_account(&choose(A)).is_err());
        *login.lock().unwrap() = Some(A.into());
        let err = host
            .backup_save(&BackupSaveRequest {
                file_name: "NR0000.sl2".into(),
            })
            .unwrap_err();
        assert_eq!(err.code, "save-account-changed");
        assert_eq!(
            host.snapshot().environment.save_account.unwrap().steam_id,
            A
        );
        assert!(host.ensure_save_account(B).is_err());
        fs::remove_dir_all(&b).unwrap();
        *login.lock().unwrap() = Some(B.into());
        let snap = host.snapshot();
        assert_eq!(
            snap.environment.save_discovery.active_steam_id.as_deref(),
            Some(B)
        );
        assert!(snap.environment.save_account.is_none());
        assert!(snap.saves.is_empty());
        assert!(!b.exists());
    }

    #[test]
    fn ambiguous_accounts_require_explicit_choice_and_do_not_share_state() {
        let root = temp_root("disjoint-saves");
        for id in [A, B] {
            let dir = root.join("appdata/Nightreign").join(id);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(FILE), id).unwrap();
        }
        let mut host = steam_host(root.clone(), Arc::default());
        let initial = host.snapshot();
        let pack_id = initial.packs[0].id.clone();
        assert!(initial.environment.save_account.is_none());
        assert!(initial.saves.is_empty());
        assert!(host.select_save_account(&choose("../appdata")).is_err());
        assert!(
            host.select_save_account(&choose("76561198000000002"))
                .is_err()
        );
        host.select_save_account(&choose(A)).unwrap();
        host.set_save_tags(&SetSaveTagsRequest {
            file_name: FILE.into(),
            tags: vec!["账号一".into()],
        })
        .unwrap();
        host.bind_save(&BindSaveRequest {
            pack_id: pack_id.clone(),
            save_file: Some(FILE.into()),
        })
        .unwrap();
        host.create_save(&CreateSaveRequest {
            base_file: "NR0000.sl2".into(),
            bind_to_pack_id: None,
        })
        .unwrap();
        let backup_id = host
            .backup_save(&BackupSaveRequest {
                file_name: FILE.into(),
            })
            .unwrap()
            .backups[0]
            .id
            .clone();
        let snapshot = host.select_save_account(&choose(B)).unwrap();
        assert!(
            snapshot
                .saves
                .iter()
                .all(|save| save.tags.is_empty() && !save.pending)
        );
        assert!(snapshot.backups.is_empty());
        assert!(snapshot.packs.iter().all(|pack| pack.bound_save.is_none()));
        assert_eq!(
            host.restore_backup(&RestoreBackupRequest { backup_id })
                .unwrap_err()
                .code,
            "backup-not-found"
        );
        assert_eq!(
            fs::read_to_string(save_dir(&snapshot).join(FILE)).unwrap(),
            B
        );
        assert!(host.launch(&PackRequest { pack_id }).is_err());
        drop(host);
        let mut host = steam_host(root, Arc::default());
        assert!(host.snapshot().environment.save_account.is_none());
        let snapshot = host.select_save_account(&choose(A)).unwrap();
        assert!(snapshot.saves.iter().any(|save| save.pending));
        assert!(snapshot.saves.iter().any(|save| save.tags == ["账号一"]));
        assert_eq!(snapshot.backups.len(), 1);
        assert_eq!(snapshot.packs[0].bound_save.as_deref(), Some(FILE));
    }

    #[test]
    fn missing_root_and_failed_scans_preserve_tags_and_show_expected_path() {
        let root = temp_root("存档 目录");
        let mut host = steam_host(root.clone(), Arc::default());
        let dir = root.join("appdata").join("Nightreign");
        let moved = root.join("temporarily-away");
        host.set_save_tags(&SetSaveTagsRequest {
            file_name: "NR0000.sl2".into(),
            tags: vec!["保留".into()],
        })
        .unwrap();
        fs::rename(&dir, &moved).unwrap();
        let snapshot = host.snapshot();
        assert!(snapshot.environment.save_account.is_none());
        assert_eq!(
            snapshot.environment.save_discovery.root.as_deref(),
            dir.to_str()
        );
        assert!(!dir.exists());
        fs::write(&dir, b"not a directory").unwrap();
        let failed = host.snapshot();
        assert!(failed.environment.save_discovery.error.is_some());
        assert!(failed.saves.is_empty());
        fs::remove_file(&dir).unwrap();
        fs::rename(&moved, &dir).unwrap();
        assert_eq!(host.snapshot().saves[0].tags, ["保留"]);
    }

    #[test]
    fn legacy_single_account_keeps_tags_but_unattributed_backups_are_quarantined() {
        let root = temp_root("legacy-saves");
        fs::create_dir_all(root.join("data")).unwrap();
        let state = root.join("data/state.json");
        fs::write(&state, r#"{"saveTags":{"NR0000.sl2":["原版"]},"backups":[{"id":"old","saveFile":"NRPABCDEF-01.sl2","createdUnixMs":1,"sizeBytes":2}]}"#).unwrap();
        let mut host = steam_host(root.clone(), Arc::default());
        let snap = host.snapshot();
        assert_eq!(snap.saves[0].tags, ["原版"]);
        assert!(snap.backups.is_empty());
        assert!(snap.environment.save_discovery.has_unassigned_data);
        let disk: serde_json::Value = serde_json::from_slice(&fs::read(&state).unwrap()).unwrap();
        assert_eq!(disk["unassigned"]["backups"][0]["id"], "old");
        assert_eq!(disk["accounts"][A]["saveTags"]["NR0000.sl2"][0], "原版");
        assert!(disk.get("backups").is_none());
    }
}

//! 存档隔离：取下一个文件名、新建副本、改绑、备份与还原。

use nightferry_contract::{
    AccountRequest, BackupSaveRequest, BindSaveRequest, CreateSaveRequest, NextSaveNameRequest,
    RestoreBackupRequest, SelectSaveAccountRequest, SetSaveTagsRequest, Snapshot,
};
use tauri::{AppHandle, State};

use super::{AppState, CommandResult, lock, lock_account, note, notify};

#[tauri::command]
pub fn select_save_account(
    app: AppHandle,
    state: State<'_, AppState>,
    request: SelectSaveAccountRequest,
) -> CommandResult<Snapshot> {
    let snapshot = lock(&state)?.select_save_account(&request)?;
    notify(&app, "save-account-selected")?;
    Ok(snapshot)
}

/// 对话框里显示的下一个存档文件名，只算不动。
#[tauri::command]
pub fn next_save_name(
    state: State<'_, AppState>,
    request: AccountRequest<NextSaveNameRequest>,
) -> CommandResult<String> {
    note(|| format!("next_save_name {:?}", request.action.bind_to_pack_id));
    lock_account(&state, &request.steam_id)?.next_save_name(&request.action)
}

#[tauri::command]
pub fn create_save(
    app: AppHandle,
    state: State<'_, AppState>,
    request: AccountRequest<CreateSaveRequest>,
) -> CommandResult<Snapshot> {
    note(|| {
        format!(
            "create_save {} -> {:?}",
            request.action.base_file, request.action.bind_to_pack_id
        )
    });
    let snapshot = lock_account(&state, &request.steam_id)?.create_save(&request.action)?;
    notify(&app, "save-created")?;
    Ok(snapshot)
}

#[tauri::command]
pub fn bind_save(
    app: AppHandle,
    state: State<'_, AppState>,
    request: AccountRequest<BindSaveRequest>,
) -> CommandResult<Snapshot> {
    note(|| {
        format!(
            "bind_save {} <- {:?}",
            request.action.pack_id, request.action.save_file
        )
    });
    let snapshot = lock_account(&state, &request.steam_id)?.bind_save(&request.action)?;
    notify(&app, "save-bound")?;
    Ok(snapshot)
}

#[tauri::command]
pub fn backup_save(
    app: AppHandle,
    state: State<'_, AppState>,
    request: AccountRequest<BackupSaveRequest>,
) -> CommandResult<Snapshot> {
    note(|| format!("backup_save {}", request.action.file_name));
    let snapshot = lock_account(&state, &request.steam_id)?.backup_save(&request.action)?;
    notify(&app, "save-backed-up")?;
    Ok(snapshot)
}

/// 改一个存档的 tag（整份替换）。tag 不动存档文件，游戏运行期间也可以改。
#[tauri::command]
pub fn set_save_tags(
    app: AppHandle,
    state: State<'_, AppState>,
    request: AccountRequest<SetSaveTagsRequest>,
) -> CommandResult<Snapshot> {
    note(|| {
        format!(
            "set_save_tags {} {:?}",
            request.action.file_name, request.action.tags
        )
    });
    let snapshot = lock_account(&state, &request.steam_id)?.set_save_tags(&request.action)?;
    notify(&app, "save-tagged")?;
    Ok(snapshot)
}

#[tauri::command]
pub fn restore_backup(
    app: AppHandle,
    state: State<'_, AppState>,
    request: AccountRequest<RestoreBackupRequest>,
) -> CommandResult<Snapshot> {
    note(|| format!("restore_backup {}", request.action.backup_id));
    let snapshot = lock_account(&state, &request.steam_id)?.restore_backup(&request.action)?;
    notify(&app, "save-restored")?;
    Ok(snapshot)
}

//! 存档隔离：取下一个文件名、新建副本、改绑、备份与还原。

use nightferry_contract::{
    BackupSaveRequest, BindSaveRequest, CreateSaveRequest, NextSaveNameRequest, RestoreBackupRequest,
    SetSaveTagsRequest, Snapshot,
};
use tauri::{AppHandle, State};

use super::{lock, note, notify, AppState, CommandResult};

/// 对话框里显示的下一个存档文件名，只算不动。
#[tauri::command]
pub fn next_save_name(state: State<'_, AppState>, request: NextSaveNameRequest) -> CommandResult<String> {
    note(|| format!("next_save_name {:?}", request.bind_to_pack_id));
    lock(&state)?.next_save_name(&request)
}

#[tauri::command]
pub fn create_save(app: AppHandle, state: State<'_, AppState>, request: CreateSaveRequest) -> CommandResult<Snapshot> {
    note(|| format!("create_save {} -> {:?}", request.base_file, request.bind_to_pack_id));
    let snapshot = lock(&state)?.create_save(&request)?;
    notify(&app, "save-created")?;
    Ok(snapshot)
}

#[tauri::command]
pub fn bind_save(app: AppHandle, state: State<'_, AppState>, request: BindSaveRequest) -> CommandResult<Snapshot> {
    note(|| format!("bind_save {} <- {:?}", request.pack_id, request.save_file));
    let snapshot = lock(&state)?.bind_save(&request)?;
    notify(&app, "save-bound")?;
    Ok(snapshot)
}

#[tauri::command]
pub fn backup_save(app: AppHandle, state: State<'_, AppState>, request: BackupSaveRequest) -> CommandResult<Snapshot> {
    note(|| format!("backup_save {}", request.file_name));
    let snapshot = lock(&state)?.backup_save(&request)?;
    notify(&app, "save-backed-up")?;
    Ok(snapshot)
}

/// 改一个存档的 tag（整份替换）。tag 不动存档文件，游戏运行期间也可以改。
#[tauri::command]
pub fn set_save_tags(app: AppHandle, state: State<'_, AppState>, request: SetSaveTagsRequest) -> CommandResult<Snapshot> {
    note(|| format!("set_save_tags {} {:?}", request.file_name, request.tags));
    let snapshot = lock(&state)?.set_save_tags(&request)?;
    notify(&app, "save-tagged")?;
    Ok(snapshot)
}

#[tauri::command]
pub fn restore_backup(
    app: AppHandle,
    state: State<'_, AppState>,
    request: RestoreBackupRequest,
) -> CommandResult<Snapshot> {
    note(|| format!("restore_backup {}", request.backup_id));
    let snapshot = lock(&state)?.restore_backup(&request)?;
    notify(&app, "save-restored")?;
    Ok(snapshot)
}

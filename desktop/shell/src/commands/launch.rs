//! 通过 me3 启动游戏。宿主会发 `launchChanged` 事件，这里再告诉界面状态变了。

use nightferry_contract::{AccountRequest, LaunchRecord, PackRequest};
use tauri::{AppHandle, State};

use super::{AppState, CommandResult, lock_account, note, notify};

#[tauri::command]
pub fn launch(
    app: AppHandle,
    state: State<'_, AppState>,
    request: AccountRequest<PackRequest>,
) -> CommandResult<LaunchRecord> {
    note(|| format!("launch {}", request.action.pack_id));
    let record = lock_account(&state, &request.steam_id)?.launch(&request.action)?;
    notify(&app, "launch-started")?;
    Ok(record)
}

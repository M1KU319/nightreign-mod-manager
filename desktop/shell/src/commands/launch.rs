//! 通过 me3 启动游戏。宿主会发 `launchChanged` 事件，这里再告诉界面状态变了。

use nightferry_contract::{LaunchRecord, PackRequest};
use tauri::{AppHandle, State};

use super::{lock, note, notify, AppState, CommandResult};

#[tauri::command]
pub fn launch(app: AppHandle, state: State<'_, AppState>, request: PackRequest) -> CommandResult<LaunchRecord> {
    note(|| format!("launch {}", request.pack_id));
    let record = lock(&state)?.launch(&request)?;
    notify(&app, "launch-started")?;
    Ok(record)
}

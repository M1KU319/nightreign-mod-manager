//! 整合包：快照、详情、启停与排序。

use nightferry_contract::{MoveModRequest, PackDetail, PackRequest, SetModEnabledRequest, Snapshot};
use tauri::{AppHandle, State};

use super::{lock, note, notify, AppState, CommandResult};

/// 界面启动时、以及收到 `stateChanged` 之后，一次取回全量状态。
#[tauri::command]
pub fn snapshot(state: State<'_, AppState>) -> CommandResult<Snapshot> {
    note(|| "snapshot".to_owned());
    Ok(lock(&state)?.snapshot())
}

#[tauri::command]
pub fn pack_detail(state: State<'_, AppState>, request: PackRequest) -> CommandResult<PackDetail> {
    note(|| format!("pack_detail {}", request.pack_id));
    lock(&state)?.pack_detail(&request.pack_id)
}

#[tauri::command]
pub fn set_mod_enabled(
    app: AppHandle,
    state: State<'_, AppState>,
    request: SetModEnabledRequest,
) -> CommandResult<PackDetail> {
    note(|| {
        format!(
            "set_mod_enabled {} #{} enabled={}",
            request.pack_id, request.index, request.enabled
        )
    });
    let detail = lock(&state)?.set_mod_enabled(&request)?;
    notify(&app, "mod-toggled")?;
    Ok(detail)
}

#[tauri::command]
pub fn move_mod(app: AppHandle, state: State<'_, AppState>, request: MoveModRequest) -> CommandResult<PackDetail> {
    note(|| format!("move_mod {} #{} -> #{}", request.pack_id, request.from, request.to));
    let detail = lock(&state)?.move_mod(&request)?;
    notify(&app, "mod-moved")?;
    Ok(detail)
}

/// 只读预览整合包的 `pack.toml`（规范 TOML 文本）。
#[tauri::command]
pub fn pack_manifest(state: State<'_, AppState>, request: PackRequest) -> CommandResult<String> {
    note(|| format!("pack_manifest {}", request.pack_id));
    lock(&state)?.pack_manifest_toml(&request.pack_id)
}

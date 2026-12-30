//! 扫描和落盘都不占用窗口线程。大文件解压期间释放宿主锁，仍可取消。
use nightferry_contract::{
    CancelLocalScanRequest, InstallLocalModsRequest, LocalInstallResult, LocalPreview, PackRequest,
    ScanLocalModsRequest,
};
use tauri::{AppHandle, Manager, State};

use super::{AppState, CommandResult, app_error, lock, notify};

#[tauri::command]
pub async fn scan_local_mods(
    state: State<'_, AppState>,
    request: ScanLocalModsRequest,
) -> CommandResult<LocalPreview> {
    let job = lock(&state)?.begin_local_import(request)?;
    let draft = tauri::async_runtime::spawn_blocking(move || job.scan())
        .await
        .map_err(|_| app_error("local-scan", "文件扫描中断，请检查文件或手动解压。"))??;
    lock(&state)?.finish_local_import(draft)
}

#[tauri::command]
pub async fn cancel_local_import(app: AppHandle, request: CancelLocalScanRequest) -> CommandResult<()> {
    tauri::async_runtime::spawn_blocking(move || {
        lock(&app.state::<AppState>())?.cancel_local_import(&request.scan_id);
        Ok(())
    })
    .await
    .map_err(|_| app_error("local-cancel", "无法清理临时目录。"))?
}

#[tauri::command]
pub async fn install_local_mods(
    app: AppHandle,
    request: InstallLocalModsRequest,
) -> CommandResult<LocalInstallResult> {
    tauri::async_runtime::spawn_blocking(move || {
        let result = lock(&app.state::<AppState>())?.install_local_mods(&request)?;
        let _ = notify(&app, "local-import");
        Ok(result)
    })
    .await
    .map_err(|_| app_error("local-install", "导入被中断，请重新打开管理器检查整合包。"))?
}

#[tauri::command]
pub fn activate_pack(app: AppHandle, state: State<'_, AppState>, request: PackRequest) -> CommandResult<()> {
    lock(&state)?.activate_pack(&request.pack_id)?;
    notify(&app, "pack-activated")
}

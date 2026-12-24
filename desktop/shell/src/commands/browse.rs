//! 浏览：N 网榜单（热门 / 月榜 / 最近更新），带本地缓存与限流退避。

use nightferry_contract::{BrowseList, BrowseRequest};
use tauri::{AppHandle, Manager};

use super::{app_error, lock, note, AppState, CommandResult};

/// 取一个榜单。网络请求最长可等 60 秒，放到阻塞线程里执行，避免卡住界面线程。
#[tauri::command]
pub async fn browse_list(app: AppHandle, request: BrowseRequest) -> CommandResult<BrowseList> {
    note(|| format!("browse_list {:?} refresh={}", request.kind, request.refresh));
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        lock(&state)?.browse_list(&request)
    })
    .await
    .map_err(|error| app_error("host", format!("浏览任务失败：{error}")))?
}

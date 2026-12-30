//! 壳的命令，按板块分文件。
//!
//! 每条命令只做三件事：记一条日志、把契约层的请求原样转给宿主、在改动之后通知界面。
//! 新增板块时在这里加一行 `pub mod`，再把它的命令登记进 `main.rs` 的 `generate_handler!`。

pub mod browse;
pub mod install;
pub mod launch;
pub mod local;
pub mod matches;
pub mod packs;
pub mod saves;

use std::sync::{Mutex, MutexGuard};

use nightferry_app::Host;
use nightferry_contract::{AppError, AppEvent};
use tauri::{AppHandle, Emitter};

/// 宿主发往界面的事件名，契约里写死了。
pub const EVENT_NAME: &str = "nightferry://event";

pub struct AppState {
    pub host: Mutex<Host>,
}

pub type CommandResult<T> = Result<T, AppError>;

pub fn app_error(code: &str, message: impl Into<String>) -> AppError {
    AppError {
        code: code.to_owned(),
        message: message.into(),
        hint: None,
    }
}

pub fn lock(state: &AppState) -> CommandResult<MutexGuard<'_, Host>> {
    state
        .host
        .lock()
        .map_err(|_| app_error("host", "宿主状态已损坏，请重启夜渡"))
}

pub fn lock_account<'a>(state: &'a AppState, steam_id: &str) -> CommandResult<MutexGuard<'a, Host>> {
    let host = lock(state)?;
    host.ensure_save_account(steam_id)?;
    Ok(host)
}

/// 开发构建里把每条命令记到标准错误和临时目录里的 trace 文件，
/// 用来确认界面确实调到了宿主（从桌面直接启动时看不到标准错误）。
pub fn note(message: impl FnOnce() -> String) {
    if !cfg!(debug_assertions) {
        return;
    }
    let message = message();
    eprintln!("[nightferry] {message}");
    let path = std::env::temp_dir().join("nightferry-trace.log");
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        use std::io::Write;
        let _ = writeln!(file, "[nightferry] {message}");
    }
}

/// 告诉界面状态变了；界面收到后重新取快照。
pub fn notify(app: &AppHandle, reason: &str) -> CommandResult<()> {
    app.emit(EVENT_NAME, AppEvent::StateChanged { reason: reason.to_owned() })
        .map_err(|error| app_error("event", format!("无法通知界面：{error}")))
}

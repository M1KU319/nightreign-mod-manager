//! 按运行平台组装宿主。
//!
//! Windows 上是真实平台（`WindowsPlatform`），由 `Host::open` 从数据目录加载整合包、Mod 库和状态文件；
//! 其它平台默认使用预置示例，加 import-preview 可在模拟平台验证文件落盘。

use nightferry_contract::AppError;

/// 返回当前平台上的宿主。
pub fn build_host() -> Result<nightferry_app::Host, AppError> {
    #[cfg(target_os = "windows")]
    {
        windows_host()
    }
    #[cfg(all(not(target_os = "windows"), feature = "import-preview"))]
    {
        nightferry_app::Host::import_preview(std::env::temp_dir().join("nightferry-import-preview"))
    }
    #[cfg(all(not(target_os = "windows"), not(feature = "import-preview")))]
    {
        nightferry_app::sample_host(std::env::temp_dir().join("nightferry-sample"))
    }
}

/// Windows：真实平台，从数据目录加载整合包、Mod 库和状态文件。
#[cfg(target_os = "windows")]
fn windows_host() -> Result<nightferry_app::Host, AppError> {
    use nightferry_platform::WindowsPlatform;

    // Windows 上 Tauri 的资源目录就是客户端 exe 所在目录，与启动时的工作目录无关。
    let executable = std::env::current_exe()
        .map_err(|e| super::commands::app_error("executable", format!("无法确定安装目录。{e}")))?;
    let resources = executable
        .parent()
        .ok_or_else(|| super::commands::app_error("executable", "无法确定安装目录。"))?;
    let directory = resources.join("me3");
    let platform = if cfg!(feature = "bundled-me3") || directory.try_exists().unwrap_or(true) {
        WindowsPlatform::with_bundled_me3(directory)
    } else {
        WindowsPlatform::new()
    };
    nightferry_app::Host::open(Box::new(platform))
}

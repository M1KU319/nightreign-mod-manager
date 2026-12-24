//! 按运行平台组装宿主。
//!
//! Windows 上是真实平台（`WindowsPlatform`），由 `Host::open` 从数据目录加载整合包、Mod 库和状态文件；
//! 其它平台（macOS 开发机、CI）仍然返回演示宿主，方便没有游戏的机器上跑界面。

use nightferry_contract::AppError;

/// 返回当前平台上的宿主。
pub fn build_host() -> Result<nightferry_app::Host, AppError> {
    #[cfg(target_os = "windows")]
    {
        windows_host()
    }
    #[cfg(not(target_os = "windows"))]
    {
        nightferry_app::sample_host(std::env::temp_dir().join("nightferry-sample"))
    }
}

/// Windows：真实平台，从数据目录加载整合包、Mod 库和状态文件。
#[cfg(target_os = "windows")]
fn windows_host() -> Result<nightferry_app::Host, AppError> {
    use nightferry_platform::WindowsPlatform;

    nightferry_app::Host::open(Box::new(WindowsPlatform::new()))
}

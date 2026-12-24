//! 夜渡界面：Leptos，编译到 WebAssembly，在 Tauri 的 WebView 里运行。
//!
//! 界面不保存业务状态，也不判断规则：启动时取宿主的快照，之后每次宿主发来
//! `stateChanged` 事件就重新取。能不能出发、缺什么文件，都以宿主给的
//! `readiness` 和 `issues` 为准。

mod ipc;
mod view;

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(view::App);
}

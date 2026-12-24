//! 夜渡的桌面壳：Tauri 2。
//!
//! 壳本身没有业务逻辑：命令把契约层的请求原样转给宿主，宿主的变化以事件发给界面。
//! 界面按 `nightferry://event` 这个固定名字订阅。
//!
//! 命令按板块放在 `commands/` 下，每个板块一个文件；这里只负责搭窗口、登记命令、
//! 把宿主的事件转给界面，以及定时收走已经退出的 me3 进程。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod platform;

use std::{sync::Mutex, thread, time::Duration};

use nightferry_contract::AppEvent;
use tauri::{Emitter, Manager};

use commands::{AppState, EVENT_NAME};

fn main() {
    // nxm:// 深链与单实例：第二个实例（例如浏览器用 nxm:// 协议再启动一次）把链接转给
    // 正在运行的实例后退出；第一个实例把收到的链接排进队列，由界面事件线程交给宿主。
    let startup_link = commands::install::link_from_args();
    let link_queue = commands::install::new_link_queue();
    if commands::install::forward_to_running(startup_link.as_deref()) {
        return;
    }
    commands::install::start_instance_listener(link_queue.clone());
    if let Some(link) = startup_link {
        commands::install::enqueue_link(&link_queue, link);
    }
    let setup_links = link_queue.clone();

    let host = match platform::build_host() {
        Ok(host) => host,
        Err(error) => {
            eprintln!("无法启动夜渡：{}", error.message);
            std::process::exit(1);
        }
    };
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState { host: Mutex::new(host) })
        .invoke_handler(tauri::generate_handler![
            commands::packs::snapshot,
            commands::packs::pack_detail,
            commands::packs::set_mod_enabled,
            commands::packs::move_mod,
            commands::packs::pack_manifest,
            commands::saves::select_save_account,
            commands::saves::next_save_name,
            commands::saves::create_save,
            commands::saves::bind_save,
            commands::saves::backup_save,
            commands::saves::restore_backup,
            commands::saves::set_save_tags,
            commands::launch::launch,
            commands::matches::match_history,
            commands::matches::save_match,
            commands::matches::delete_match,
            commands::browse::browse_list,
            commands::install::share_code,
            commands::install::plan_install,
            commands::install::start_install,
            commands::install::cancel_job,
            commands::install::open_plan_pages,
            commands::install::import_files,
            commands::install::set_nexus_key
        ])
        .setup(move |app| {
            let handle = app.handle().clone();
            if let Ok(mut host) = app.state::<AppState>().host.lock() {
                let emitter = handle.clone();
                host.set_notifier(move |event: AppEvent| {
                    let _ = emitter.emit(EVENT_NAME, event);
                });
            }
            // 定时把收到的 nxm:// 链接交给宿主（宿主会转给正在等待的安装任务）。
            let link_handle = app.handle().clone();
            let pending_links = setup_links.clone();
            thread::spawn(move || loop {
                thread::sleep(Duration::from_millis(100));
                commands::install::drain_links(&link_handle, &pending_links);
            });
            // 定时收走已经退出的 me3 进程，宿主借此更新出发记录并发事件。
            thread::spawn(move || loop {
                thread::sleep(Duration::from_secs(1));
                let state = handle.state::<AppState>();
                let Ok(mut host) = state.host.lock() else {
                    continue;
                };
                if host.has_watchers() {
                    host.poll_launches();
                }
                host.poll_save_accounts();
                host.poll_matches();
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("运行夜渡");
    app.run(move |_handle, event| {
        // 用户把文件拖进窗口：把路径交给界面，由界面按当前的安装计划决定怎么导入。
        if let tauri::RunEvent::WindowEvent {
            event: tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }),
            ..
        } = &event
        {
            let paths: Vec<String> = paths.iter().map(|path| path.to_string_lossy().into_owned()).collect();
            if !paths.is_empty() {
                let _ = _handle.emit(EVENT_NAME, AppEvent::FilesDropped { paths });
            }
        }
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "android"))]
        if let tauri::RunEvent::Opened { urls } = event {
            for url in urls {
                let link = url.as_str();
                if link.starts_with("nxm://") {
                    commands::install::enqueue_link(&link_queue, link);
                }
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
        let _ = (&_handle, &event);
    });
}

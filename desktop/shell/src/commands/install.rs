//! 分享与安装：分享码、安装计划、安装任务与取消；以及 nxm:// 深链的单实例转发。
//!
//! 深链走法：Windows 上用浏览器点“Download with manager”时，系统会用 nxm:// 参数再启动一次本程序；
//! 第二个实例把链接通过本机回环端口转交给正在运行的实例后退出。第一个实例在后台线程里
//! 把收到的链接交给宿主（Host::receive_nxm），宿主据此推进免费账号的安装流程。

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use nightferry_contract::{
    CancelJobRequest, ImportFilesRequest, ImportResult, InstallPlan, JobHandle, PlanInstallRequest, PlanRequest,
    SetNexusKeyRequest, ShareCode, ShareCodeRequest, Snapshot, StartInstallRequest,
};
use tauri::{AppHandle, Manager, State};

use super::{app_error, lock, note, notify, AppState, CommandResult};

// ---- Tauri 命令 ----

/// 把整合包清单编码成可粘贴的分享码。
#[tauri::command]
pub fn share_code(state: State<'_, AppState>, request: ShareCodeRequest) -> CommandResult<ShareCode> {
    note(|| format!("share_code {}", request.pack_id));
    lock(&state)?.share_code(&request)
}

/// 解码分享码并算出安装计划。
#[tauri::command]
pub fn plan_install(state: State<'_, AppState>, request: PlanInstallRequest) -> CommandResult<InstallPlan> {
    note(|| format!("plan_install ({} 字符)", request.code.chars().count()));
    lock(&state)?.plan_install(&request)
}

/// 开始执行安装计划：后台跑，进度和结果通过 nightferry://event 发给界面。
#[tauri::command]
pub fn start_install(
    app: AppHandle,
    state: State<'_, AppState>,
    request: StartInstallRequest,
) -> CommandResult<JobHandle> {
    note(|| format!("start_install {}", request.plan_id));
    let handle = lock(&state)?.start_install(&request)?;
    notify(&app, "install-started")?;
    Ok(handle)
}

/// 取消正在运行的安装任务。
#[tauri::command]
pub fn cancel_job(app: AppHandle, state: State<'_, AppState>, request: CancelJobRequest) -> CommandResult<()> {
    note(|| format!("cancel_job {}", request.job_id));
    lock(&state)?.cancel_job(&request)?;
    notify(&app, "install-cancelling")?;
    Ok(())
}

/// 用系统浏览器打开计划里需要下载的 Mod 的 N 网文件页。不需要 API key。
#[tauri::command]
pub fn open_plan_pages(state: State<'_, AppState>, request: PlanRequest) -> CommandResult<u32> {
    note(|| format!("open_plan_pages {}", request.plan_id));
    lock(&state)?.open_plan_pages(&request)
}

/// 导入用户下载好的文件：按 sha256 对上计划里缺的 Mod 就放进库。文件可能很大，放到阻塞线程。
#[tauri::command]
pub async fn import_files(app: AppHandle, request: ImportFilesRequest) -> CommandResult<ImportResult> {
    note(|| format!("import_files {} 个文件", request.paths.len()));
    let notifier = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        lock(&state)?.import_files(&request)
    })
    .await
    .map_err(|error| app_error("host", format!("导入任务失败：{error}")))??;
    notify(&notifier, "install-imported")?;
    Ok(result)
}

/// 保存或清除用户的 N 网 API key。只记"设置了"还是"清除了"，不记 key 本身。
#[tauri::command]
pub fn set_nexus_key(app: AppHandle, state: State<'_, AppState>, request: SetNexusKeyRequest) -> CommandResult<Snapshot> {
    note(|| {
        if request.api_key.trim().is_empty() {
            "set_nexus_key 清除".to_owned()
        } else {
            "set_nexus_key 已设置".to_owned()
        }
    });
    let snapshot = lock(&state)?.set_nexus_key(&request)?;
    notify(&app, "nexus-key-changed")?;
    Ok(snapshot)
}

// ---- nxm:// 深链与单实例 ----

/// 待交给宿主的链接队列：监听线程和界面事件线程之间共享。
pub type LinkQueue = Arc<Mutex<Vec<String>>>;

const INSTANCE_PORT_FILE: &str = "nightferry-instance.port";
const NXM_PREFIX: &str = "nightferry-nxm ";
const PING_MESSAGE: &str = "nightferry-ping";
const ACK_MESSAGE: &str = "nightferry-ok";

pub fn new_link_queue() -> LinkQueue {
    Arc::new(Mutex::new(Vec::new()))
}

fn instance_file() -> PathBuf {
    std::env::temp_dir().join(INSTANCE_PORT_FILE)
}

/// 从进程参数里找 nxm:// 链接（Windows 通过协议启动时会带在参数里）。
pub fn link_from_args() -> Option<String> {
    std::env::args()
        .skip(1)
        .map(|arg| arg.trim().trim_matches('"').to_owned())
        .find(|arg| arg.starts_with("nxm://"))
}

pub fn enqueue_link(queue: &LinkQueue, link: impl Into<String>) {
    let link = link.into().trim().to_owned();
    if !link.starts_with("nxm://") {
        return;
    }
    if let Ok(mut pending) = queue.lock() {
        pending.push(link);
    }
}

pub fn take_links(queue: &LinkQueue) -> Vec<String> {
    match queue.lock() {
        Ok(mut pending) => std::mem::take(&mut *pending),
        Err(_) => Vec::new(),
    }
}

/// 把已经收到的链接交给宿主：宿主会广播 nxmReceived 并转给正在等待的任务。
pub fn drain_links(app: &AppHandle, queue: &LinkQueue) {
    for link in take_links(queue) {
        let state = app.state::<AppState>();
        let Ok(mut host) = state.host.lock() else {
            continue;
        };
        host.receive_nxm(&link);
    }
}

/// 如果已经有一个夜渡在运行，把链接（或空唤醒）转给它并返回 true，调用方应直接退出。
pub fn forward_to_running(link: Option<&str>) -> bool {
    let Ok(text) = fs::read_to_string(instance_file()) else {
        return false;
    };
    let Ok(addr) = text.trim().parse::<SocketAddr>() else {
        return false;
    };
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(400)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(600)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(600)));
    let message = match link {
        Some(link) if link.starts_with("nxm://") => format!("{NXM_PREFIX}{link}\n"),
        _ => format!("{PING_MESSAGE}\n"),
    };
    if stream.write_all(message.as_bytes()).is_err() {
        return false;
    }
    let _ = stream.flush();
    let mut reply = String::new();
    match BufReader::new(stream).read_line(&mut reply) {
        Ok(_) => reply.trim() == ACK_MESSAGE,
        Err(_) => false,
    }
}

/// 作为第一个实例：监听本机回环端口，把第二个实例或系统转来的 nxm:// 链接放进队列。
pub fn start_instance_listener(queue: LinkQueue) {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("夜渡：无法监听本机深链端口：{error}");
            return;
        }
    };
    let addr = match listener.local_addr() {
        Ok(addr) => addr,
        Err(error) => {
            eprintln!("夜渡：无法读取本机深链端口：{error}");
            return;
        }
    };
    if let Err(error) = fs::write(instance_file(), addr.to_string()) {
        eprintln!("夜渡：无法记录本机深链端口：{error}");
    }
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                continue;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut line = String::new();
            let read = {
                let mut reader = BufReader::new(&mut stream);
                reader.read_line(&mut line)
            };
            if read.is_err() {
                continue;
            }
            let line = line.trim().trim_end_matches('\r');
            if let Some(link) = line.strip_prefix(NXM_PREFIX) {
                if link.starts_with("nxm://") {
                    enqueue_link(&queue, link);
                }
                let _ = stream.write_all(format!("{ACK_MESSAGE}\n").as_bytes());
                let _ = stream.flush();
            } else if line == PING_MESSAGE {
                let _ = stream.write_all(format!("{ACK_MESSAGE}\n").as_bytes());
                let _ = stream.flush();
            }
        }
    });
}

//! 分享与安装：生成分享码、解析并算出安装计划、后台安装任务、完成后的一致性校验。
//!
//! 免费账号的流程：逐个用系统浏览器打开 N 网文件页（链接只由清单里的 domain / mod_id /
//! file_id 拼出），注册并接管 nxm://；浏览器把链接交回来后调用 Downloader 下载，
//! 核对清单声明的 sha256，再交给 Library::put 收进库。下载这一步是可替换的接口，
//! 测试里用不联网的假下载器。
//!
//! Premium 自动下载这一轮不接：计划里原本的“自动下载”条目按“需要手动下载”处理，
//! 并在 detail 里说明原因。

use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, RecvTimeoutError, Sender},
        Arc, Mutex, MutexGuard,
    },
    thread,
    time::Duration,
};

use nightferry_contract::{
    AppError, AppEvent, CancelJobRequest, ImportFilesRequest, ImportResult, InstallMode, InstallPlan, Issue, JobHandle,
    NexusStatus, PlanAction, PlanInstallRequest, PlanItem, PlanRequest, SetNexusKeyRequest, Severity, ShareCode,
    ShareCodeRequest, Snapshot, StartInstallRequest, VerificationReport,
};
use nightferry_domain::{
    decode_share_code, encode_share_code, plan_install as domain_plan, BlobId,
    InstallMode as DomainInstallMode, ModSource, PackManifest, PlanAction as DomainPlanAction, SaveName, VerifyInput,
};
use sha2::{Digest, Sha256};
use thiserror::Error;

use super::{app_error, io_error, map_issue, map_readiness, platform_error, Host};

/// 一次下载需要的全部信息。link 是浏览器交回的 nxm:// 链接。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadRequest {
    pub name: String,
    pub link: String,
    pub domain: String,
    pub mod_id: u64,
    pub file_id: u64,
    /// 清单声明的 sha256；清单没有声明时为 None，下载后只记录、不校验。
    pub expected_sha256: Option<String>,
}

#[derive(Debug, Error)]
pub enum DownloadError {
    #[error("下载失败：{0}")]
    Failed(String),
    #[error("无法写入下载目录：{0}")]
    Io(#[from] std::io::Error),
}

/// 下载通道。实现负责把 request.link 对应的文件写入 destination 目录并返回文件路径。
pub trait Downloader: Send + Sync {
    fn available(&self) -> bool { true }

    fn download(&self, request: &DownloadRequest, destination: &Path) -> Result<PathBuf, DownloadError>;
}

/// 默认下载器：还没有接真实的下载通道，明确失败而不是假装成功。
pub struct UnavailableDownloader;

impl Downloader for UnavailableDownloader {
    fn available(&self) -> bool { false }

    fn download(&self, _request: &DownloadRequest, _destination: &Path) -> Result<PathBuf, DownloadError> {
        Err(DownloadError::Failed(
            "还没有接入可用的下载通道（N 网下载接口的响应字段尚未核实）".to_owned(),
        ))
    }
}

/// 宿主里所有安装相关的共享状态：待开始的计划、正在跑的任务、N 网账号信息和下载器。
#[derive(Clone)]
pub(crate) struct InstallHub {
    inner: Arc<Mutex<HubInner>>,
    sequence: Arc<AtomicU64>,
    downloader: Arc<dyn Downloader>,
}

impl Default for InstallHub {
    fn default() -> Self {
        Self {
            inner: Arc::new(Mutex::new(HubInner::default())),
            sequence: Arc::new(AtomicU64::new(0)),
            downloader: Arc::new(UnavailableDownloader),
        }
    }
}

#[derive(Default)]
struct HubInner {
    /// 解析过、还没开始安装的计划。
    plans: BTreeMap<String, StoredPlan>,
    /// 后台已落盘的新清单。主线程在下一次快照前接收。
    completed: Vec<PackManifest>,
    /// 正在运行的任务。
    jobs: BTreeMap<String, JobControl>,
    nexus_api_key: Option<String>,
    nexus_premium: Option<bool>,
}

struct StoredPlan {
    manifest: PackManifest,
    plan: InstallPlan,
}

impl Clone for StoredPlan {
    fn clone(&self) -> Self {
        Self {
            manifest: self.manifest.clone(),
            plan: self.plan.clone(),
        }
    }
}

struct JobControl {
    cancel: Arc<AtomicBool>,
    nxm: Sender<String>,
}

impl InstallHub {
    fn lock(&self) -> MutexGuard<'_, HubInner> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn next_id(&self, prefix: &str) -> String {
        let sequence = self.sequence.fetch_add(1, Ordering::SeqCst);
        format!("{prefix}-{}-{sequence}", super::now_ms())
    }

    #[allow(dead_code)]
    fn set_downloader(&mut self, downloader: Arc<dyn Downloader>) {
        self.downloader = downloader;
    }

    fn downloader(&self) -> Arc<dyn Downloader> {
        self.downloader.clone()
    }

    fn nexus_account(&self) -> (bool, Option<bool>) {
        let inner = self.lock();
        (inner.nexus_api_key.is_some(), inner.nexus_premium)
    }

    fn set_api_key(&mut self, api_key: &str) {
        let trimmed = api_key.trim();
        let mut inner = self.lock();
        let next = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        if next != inner.nexus_api_key {
            inner.plans.clear();
            inner.nexus_premium = None;
            for job in inner.jobs.values() {
                job.cancel.store(true, Ordering::SeqCst);
            }
        }
        inner.nexus_api_key = next;
    }

    fn set_premium(&mut self, premium: Option<bool>) {
        self.lock().nexus_premium = premium;
    }

    fn store_plan(&self, manifest: PackManifest, plan: InstallPlan) {
        let mut inner = self.lock();
        inner.plans.insert(plan.plan_id.clone(), StoredPlan { manifest, plan });
        while inner.plans.len() > 8 {
            inner.plans.pop_first();
        }
    }

    fn plan(&self, plan_id: &str) -> Option<StoredPlan> {
        self.lock().plans.get(plan_id).cloned()
    }

    fn take_plan(&self, plan_id: &str) -> Option<StoredPlan> {
        self.lock().plans.remove(plan_id)
    }

    fn add_job(&self, job_id: &str, cancel: Arc<AtomicBool>, nxm: Sender<String>) {
        self.lock().jobs.insert(job_id.to_owned(), JobControl { cancel, nxm });
    }

    fn remove_job(&self, job_id: &str) {
        self.lock().jobs.remove(job_id);
    }

    fn cancel(&self, job_id: &str) -> bool {
        let inner = self.lock();
        match inner.jobs.get(job_id) {
            Some(job) => {
                job.cancel.store(true, Ordering::SeqCst);
                true
            }
            None => false,
        }
    }

    /// 把链接交给所有正在等待的任务；每个任务自己核对是不是当前这一项。
    fn route_nxm(&self, link: &str) {
        let inner = self.lock();
        for job in inner.jobs.values() {
            let _ = job.nxm.send(link.to_owned());
        }
    }
}

impl Host {
    /// 换一个下载器（测试或以后接入真实下载通道用）。
    #[allow(dead_code)]
    pub(crate) fn with_downloader(mut self, downloader: Box<dyn Downloader>) -> Self {
        self.install.set_downloader(Arc::from(downloader));
        self
    }

    /// 设置 N 网 API key；空白等同于清除。有 key 后安装模式至少是 Free。
    pub fn set_nexus_api_key(&mut self, api_key: &str) {
        self.install.set_api_key(api_key);
    }

    /// 账号是否是 Premium。Some(true) 时计划走 Premium；未知按 Free 处理。
    pub fn set_nexus_premium(&mut self, premium: Option<bool>) {
        self.install.set_premium(premium);
    }

    pub(super) fn nexus_status(&self) -> NexusStatus {
        let (hub_key, premium) = self.install.nexus_account();
        // 和浏览页用同一个来源：数据目录里的 key 文件或环境变量。
        let stored_key = self
            .platform
            .app_data_dir()
            .ok()
            .and_then(|dir| super::browse::host_api_key(&dir))
            .is_some();
        NexusStatus {
            api_key_present: hub_key || stored_key,
            premium,
            hourly_remaining: None,
            daily_remaining: None,
            reset_at_unix_ms: None,
        }
    }

    /// 保存或清除用户的 N 网 API key（只存在本机数据目录）。返回最新快照。
    pub fn set_nexus_key(&mut self, request: &SetNexusKeyRequest) -> Result<Snapshot, AppError> {
        let data_dir = self.platform.app_data_dir().map_err(platform_error)?;
        let path = super::browse::api_key_path(&data_dir);
        let key = request.api_key.trim();
        if key.is_empty() {
            if let Err(e) = fs::remove_file(&path)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                return Err(io_error("无法移除本机保存的 API key", e));
            }
            self.install.set_api_key("");
        } else {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|error| io_error("无法创建 N 网配置目录", error))?;
            }
            fs::write(&path, key).map_err(|error| io_error("无法保存 N 网 API key", error))?;
            restrict_to_owner(&path);
            self.install.set_api_key(key);
        }
        Ok(self.snapshot())
    }

    /// 用系统浏览器打开计划里需要下载的 Mod 的 N 网文件页，返回打开了几页。不需要 API key。
    pub fn open_plan_pages(&mut self, request: &PlanRequest) -> Result<u32, AppError> {
        let stored = self.install.plan(&request.plan_id).ok_or_else(|| plan_not_found(&request.plan_id))?;
        let mut opened = 0u32;
        for (entry, item) in stored.manifest.enabled_mods().zip(stored.plan.items.iter()) {
            if item.action != PlanAction::ManualDownload {
                continue;
            }
            let Ok(ModSource::Nexus { domain, mod_id, file_id }) = entry.source() else {
                continue;
            };
            let url = file_page_url(&NexusSource { domain, mod_id, file_id });
            self.platform
                .open_url(&url)
                .map_err(|error| app_error("open-url", format!("无法打开「{}」的文件页：{error}", item.name)))?;
            opened += 1;
        }
        Ok(opened)
    }

    /// 手动导入用户下载好的文件：算 sha256，对上清单里缺的 Mod 就放进库。
    ///
    /// 不需要 API key；用户的原文件不会被改动或删除。
    pub fn import_files(&mut self, request: &ImportFilesRequest) -> Result<ImportResult, AppError> {
        let stored = self.install.plan(&request.plan_id).ok_or_else(|| plan_not_found(&request.plan_id))?;
        let mut expected: BTreeMap<BlobId, String> = BTreeMap::new();
        for (entry, item) in stored.manifest.enabled_mods().zip(stored.plan.items.iter()) {
            if item.action != PlanAction::ManualDownload || !matches!(entry.source(), Ok(ModSource::Nexus { .. })) {
                continue;
            }
            if let Ok(Some(id)) = entry.blob_id() {
                expected.insert(id, item.name.clone());
            }
        }

        let mut present = self.library.ids();
        let mut result = ImportResult {
            imported: Vec::new(),
            unmatched: Vec::new(),
            failed: Vec::new(),
            still_missing: Vec::new(),
        };
        for path in &request.paths {
            let path = Path::new(path);
            let file_name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            let id = match sha256_file(path) {
                Ok(id) => id,
                Err(reason) => {
                    result.failed.push(format!("{file_name}：{reason}"));
                    continue;
                }
            };
            let Some(name) = expected.get(&id) else {
                result.unmatched.push(file_name);
                continue;
            };
            if present.contains(&id) {
                continue;
            }
            match self.library.put(&id, path) {
                Ok(()) => {
                    present.insert(id);
                    if !result.imported.contains(name) {
                        result.imported.push(name.clone());
                    }
                }
                Err(error) => result.failed.push(format!("{file_name}：{error}")),
            }
        }
        result.still_missing = expected
            .iter()
            .filter(|(id, _)| !present.contains(id))
            .map(|(_, name)| name.clone())
            .collect();
        // 仅在用户主动导入、所有启用的文件均核对成功后安装。
        // 解析分享码从不写入。意外中断或缺文件时可以再次导入。
        if !result.imported.is_empty()
            && result.still_missing.is_empty()
            && result.unmatched.is_empty()
            && result.failed.is_empty()
            && stored.plan.blockers.is_empty()
            && !stored.plan.installed
            && stored.manifest.enabled_mods().all(|entry| {
                entry.blob_id().ok().flatten().is_some_and(|id| present.contains(&id))
            })
        {
            match install_manifest(self.packs_dir.as_deref(), &stored.manifest, self.library.as_ref()) {
                Ok(()) => self.accept_manifest(stored.manifest),
                Err(error) => result.failed.push(error.message),
            }
        }
        Ok(result)
    }

    fn accept_manifest(&mut self, manifest: PackManifest) {
        if self.packs.iter().any(|p| p.manifest.pack.id == manifest.pack.id) {
            return;
        }
        self.state.active_pack_id.get_or_insert_with(|| manifest.pack.id.as_str().to_owned());
        self.packs.push(super::PackState::new(manifest));
    }

    pub(super) fn accept_installs(&mut self) {
        let completed = std::mem::take(&mut self.install.lock().completed);
        for manifest in completed {
            self.accept_manifest(manifest);
        }
    }

    /// 把整合包清单编码成一段可粘贴的分享码。
    pub fn share_code(&self, request: &ShareCodeRequest) -> Result<ShareCode, AppError> {
        let pack = self.pack(&request.pack_id)?;
        let code = encode_share_code(&pack.manifest).map_err(|error| AppError {
            code: "share-code".to_owned(),
            message: error.to_string(),
            hint: Some("检查整合包清单是否完整、字段是否合法".to_owned()),
        })?;
        let length = code.chars().count() as u32;
        Ok(ShareCode { code, length })
    }

    /// 解码分享码并算出安装计划。计划只读：不改库、不下载、不落盘。
    pub fn plan_install(&mut self, request: &PlanInstallRequest) -> Result<InstallPlan, AppError> {
        let manifest = decode_share_code(&request.code).map_err(|error| AppError {
            code: "share-code".to_owned(),
            message: error.to_string(),
            hint: Some("从聊天记录里重新复制一份完整的分享码".to_owned()),
        })?;
        let status = self.nexus_status();
        let domain_mode = if !status.api_key_present {
            DomainInstallMode::Offline
        } else if status.premium == Some(true) {
            DomainInstallMode::Premium
        } else {
            DomainInstallMode::Free
        };
        let summary = domain_plan(&manifest, &self.library.ids(), domain_mode);
        let can_download = domain_mode != DomainInstallMode::Offline && self.install.downloader.available();
        let mode = match domain_mode {
            DomainInstallMode::Premium => InstallMode::Premium,
            DomainInstallMode::Free => InstallMode::Free,
            DomainInstallMode::Offline => InstallMode::Offline,
        };
        let items = summary
            .items
            .into_iter()
            .map(|item| {
                let (action, detail) = match item.action {
                    // Premium 自动下载这一轮不接：按手动下载处理，并说清原因。
                    DomainPlanAction::Download => (
                        PlanAction::ManualDownload,
                        "暂不支持 Premium 自动下载。请在浏览器中手动下载文件，再导入核对。".to_owned(),
                    ),
                    DomainPlanAction::ManualDownload if !can_download => (
                        PlanAction::ManualDownload,
                        "在浏览器中打开来源页，下载原文件后拖进窗口核对。".to_owned(),
                    ),
                    other => (map_action(other), item.detail),
                };
                PlanItem {
                    name: item.name,
                    action,
                    detail,
                    size_bytes: None,
                }
            })
            .collect();
        let mut blockers: Vec<Issue> = summary
            .blockers
            .into_iter()
            .map(|message| Issue {
                code: "plan-blocked".to_owned(),
                severity: Severity::Blocker,
                subject: None,
                message,
                hint: None,
            })
            .collect();
        self.accept_installs();
        let pack_id = manifest.pack.id.as_str().to_owned();
        let existing = self.packs.iter().find(|p| p.manifest.pack.id == manifest.pack.id);
        let installed = existing.is_some_and(|p| p.manifest == manifest);
        if existing.is_some() && !installed {
            blockers.push(Issue {
                code: "pack-conflict".into(),
                severity: Severity::Blocker,
                subject: Some(pack_id.clone()),
                message: format!("本地已有同一 ID（{pack_id}）的不同清单。为保留现有设置，请让分享方换一个 ID。"),
                hint: None,
            });
        }
        let plan_id = self.install.next_id("plan");
        let plan = InstallPlan {
            plan_id,
            pack_id,
            installed,
            can_download,
            pack_name: manifest.pack.name.clone(),
            pack_version: manifest.pack.version.clone(),
            mode,
            items,
            blockers,
        };
        self.install.store_plan(manifest, plan.clone());
        Ok(plan)
    }

    /// 开始执行一份安装计划：后台逐项打开文件页、等待 nxm 链接、下载并校验，最后做一次一致性校验。
    pub fn start_install(&mut self, request: &StartInstallRequest) -> Result<JobHandle, AppError> {
        let stored = self
            .install
            .plan(&request.plan_id)
            .ok_or_else(|| plan_not_found(&request.plan_id))?;
        let needs_browser = stored.plan.items.iter()
            .any(|item| item.action == PlanAction::ManualDownload);
        if needs_browser && (stored.plan.mode == InstallMode::Offline || !self.nexus_status().api_key_present) {
            return Err(app_error(
                "plan-offline",
                "没有 N 网 API key：由本程序接管下载需要 key；请在浏览器里下载后手动导入",
            ));
        }
        if let Some(blocker) = stored.plan.blockers.first() {
            return Err(AppError {
                code: "plan-blocked".to_owned(),
                message: format!("这份计划还不能开始：{}", blocker.message),
                hint: blocker.hint.clone(),
            });
        }
        if needs_browser {
            if !stored.plan.can_download || !self.install.downloader.available() {
                return Err(app_error(
                    "download-unavailable",
                    "此版本不接管浏览器下载。请从来源页下载原文件后手动导入。"
                ));
            }
            self.platform.register_url_scheme("nxm").map_err(platform_error)?;
        }
        let data_dir = self.platform.app_data_dir().map_err(platform_error)?;
        let bound_save = self.bound_save(stored.manifest.pack.id.as_str());
        let save_problem = self.save_problem(&self.probe(), bound_save.as_ref());
        let _ = self.install.take_plan(&request.plan_id);

        let job_id = self.install.next_id("job");
        let (nxm, receiver) = mpsc::channel::<String>();
        let cancel = Arc::new(AtomicBool::new(false));
        self.install.add_job(&job_id, cancel.clone(), nxm);
        let worker = InstallWorker {
            job_id: job_id.clone(),
            manifest: stored.manifest,
            plan: stored.plan,
            platform: self.platform.clone(),
            library: self.library.clone(),
            downloader: self.install.downloader(),
            notifier: self.notifier.clone(),
            hub: self.install.clone(),
            cancel,
            nxm: receiver,
            data_dir,
            packs_dir: self.packs_dir.clone(),
            bound_save,
            save_problem,
        };
        if let Err(error) = thread::Builder::new()
            .name("nightferry-install".to_owned())
            .spawn(move || worker.run())
        {
            self.install.remove_job(&job_id);
            return Err(app_error("job-spawn", format!("无法启动安装任务：{error}")));
        }
        Ok(JobHandle { job_id })
    }

    /// 取消一个正在运行的任务；任务在下一个检查点停下并发 jobFinished。
    pub fn cancel_job(&mut self, request: &CancelJobRequest) -> Result<(), AppError> {
        if self.install.cancel(&request.job_id) {
            Ok(())
        } else {
            Err(app_error("job-not-found", format!("没有这个安装任务：{}", request.job_id)))
        }
    }

    /// 浏览器把 nxm:// 链接交给了本程序：先广播事件，再交给正在等待的任务。
    pub fn receive_nxm(&mut self, link: &str) {
        let link = link.trim();
        if link.is_empty() {
            return;
        }
        // 原始下载凭据只传给下载器，界面和事件记录只需要文件标识。
        let public_link = link.split(['?', '#']).next().unwrap_or_default();
        self.emit(AppEvent::NxmReceived { link: public_link.to_owned() });
        self.install.route_nxm(link);
    }
}

fn map_action(action: DomainPlanAction) -> PlanAction {
    match action {
        DomainPlanAction::Present => PlanAction::Present,
        DomainPlanAction::Download => PlanAction::Download,
        DomainPlanAction::ManualDownload => PlanAction::ManualDownload,
        DomainPlanAction::BundleMissing => PlanAction::BundleMissing,
        DomainPlanAction::Unverified => PlanAction::Unverified,
    }
}

/// 后台安装任务的一步；失败或取消都只结束这一个任务。
enum Stop {
    Cancelled,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct NexusSource {
    domain: String,
    mod_id: u64,
    file_id: u64,
}

/// 一项真正要下载的 Mod。
struct Work {
    name: String,
    source: NexusSource,
    expected: Option<BlobId>,
}

struct InstallWorker {
    job_id: String,
    manifest: PackManifest,
    plan: InstallPlan,
    platform: Arc<dyn nightferry_platform::Platform>,
    library: Arc<dyn crate::library::Library>,
    downloader: Arc<dyn Downloader>,
    notifier: Arc<dyn Fn(AppEvent) + Send + Sync>,
    hub: InstallHub,
    cancel: Arc<AtomicBool>,
    nxm: mpsc::Receiver<String>,
    data_dir: PathBuf,
    packs_dir: Option<PathBuf>,
    bound_save: Option<SaveName>,
    save_problem: Option<nightferry_domain::SaveProblem>,
}

impl InstallWorker {
    fn run(mut self) {
        let outcome = self.execute();
        match outcome {
            Ok(report) => {
                self.emit(AppEvent::InstallVerified {
                    job_id: self.job_id.clone(),
                    report: report.clone(),
                });
                self.emit(AppEvent::JobFinished {
                    job_id: self.job_id.clone(),
                    ok: true,
                    message: Some(finished_message(&report)),
                });
            }
            Err(Stop::Cancelled) => self.emit(AppEvent::JobFinished {
                job_id: self.job_id.clone(),
                ok: false,
                message: Some("安装已取消".to_owned()),
            }),
            Err(Stop::Failed(message)) => self.emit(AppEvent::JobFinished {
                job_id: self.job_id.clone(),
                ok: false,
                message: Some(message),
            }),
        }
        self.hub.remove_job(&self.job_id);
        self.emit(AppEvent::StateChanged {
            reason: "install-finished".to_owned(),
        });
    }

    fn emit(&self, event: AppEvent) {
        (self.notifier)(event);
    }

    fn progress(&self, phase: &str, completed: u64, total: u64, message: String) {
        self.emit(AppEvent::JobProgress {
            job_id: self.job_id.clone(),
            phase: phase.to_owned(),
            completed,
            total: Some(total),
            message,
        });
    }

    fn check_cancel(&self) -> Result<(), Stop> {
        if self.cancel.load(Ordering::SeqCst) {
            Err(Stop::Cancelled)
        } else {
            Ok(())
        }
    }

    fn execute(&mut self) -> Result<VerificationReport, Stop> {
        let work = self.collect_work();
        let total = work.len() as u64;
        self.progress(
            "preparing",
            0,
            total,
            format!("准备安装「{}」，共 {total} 项需要下载", self.plan.pack_name),
        );
        let mut completed = 0u64;
        for item in &work {
            self.check_cancel()?;
            self.install_one(item, completed, total)?;
            completed += 1;
        }
        self.check_cancel()?;
        self.progress("verifying", completed, total, "全部完成，正在做一致性校验…".to_owned());
        if !self.plan.installed {
            install_manifest(self.packs_dir.as_deref(), &self.manifest, self.library.as_ref())
                .map_err(|error| Stop::Failed(error.message))?;
            self.hub.lock().completed.push(self.manifest.clone());
        }
        Ok(self.verify())
    }

    /// 把计划里需要下载的项和清单里对应的来源、哈希对上。只看启用的 Mod。
    fn collect_work(&self) -> Vec<Work> {
        let mut work = Vec::new();
        for (entry, item) in self.manifest.enabled_mods().zip(self.plan.items.iter()) {
            match item.action {
                PlanAction::Present | PlanAction::BundleMissing | PlanAction::Download => continue,
                PlanAction::ManualDownload | PlanAction::Unverified => {
                    let Ok(ModSource::Nexus {
                        domain,
                        mod_id,
                        file_id,
                    }) = entry.source()
                    else {
                        continue;
                    };
                    let expected = if item.action == PlanAction::ManualDownload {
                        entry.blob_id().ok().flatten()
                    } else {
                        // 未声明哈希（或哈希写法有误）的条目下载后只记录，不比对。
                        None
                    };
                    work.push(Work {
                        name: item.name.clone(),
                        source: NexusSource {
                            domain,
                            mod_id,
                            file_id,
                        },
                        expected,
                    });
                }
            }
        }
        work
    }

    fn install_one(&mut self, work: &Work, completed: u64, total: u64) -> Result<(), Stop> {
        let source = &work.source;
        let url = file_page_url(source);
        self.progress("opening", completed, total, format!("正在打开「{}」的文件页…", work.name));
        self.platform
            .open_url(&url)
            .map_err(|error| Stop::Failed(format!("无法打开「{}」的文件页：{error}", work.name)))?;
        self.progress(
            "waiting",
            completed,
            total,
            format!("等待浏览器交回「{}」的 nxm:// 下载链接…", work.name),
        );
        let link = self.wait_for_link(work, completed, total)?;
        self.check_cancel()?;
        self.progress(
            "downloading",
            completed,
            total,
            format!("已收到「{}」的下载链接，开始下载并核对哈希…", work.name),
        );
        let directory = self.data_dir.join("downloads").join(&self.job_id);
        let request = DownloadRequest {
            name: work.name.clone(),
            link: link.clone(),
            domain: source.domain.clone(),
            mod_id: source.mod_id,
            file_id: source.file_id,
            expected_sha256: work.expected.as_ref().map(|id| id.as_str().to_owned()),
        };
        let path = self
            .downloader
            .download(&request, &directory)
            .map_err(|error| Stop::Failed(format!("「{}」{error}", work.name)))?;
        self.check_cancel()?;
        let actual = sha256_file(&path)
            .map_err(|reason| Stop::Failed(format!("无法读取下载好的「{}」：{reason}", work.name)))?;
        if let Some(expected) = &work.expected {
            if expected != &actual {
                let _ = fs::remove_file(&path);
                return Err(Stop::Failed(format!(
                    "「{}」下载文件的哈希不符：清单要求 {}，实际是 {}；已拒绝收进 Mod 库",
                    work.name, expected, actual
                )));
            }
        }
        let id = work.expected.clone().unwrap_or(actual);
        self.library
            .put(&id, &path)
            .map_err(|error| Stop::Failed(format!("无法把「{}」收进 Mod 库：{error}", work.name)))?;
        let _ = fs::remove_file(&path);
        let note = if work.expected.is_some() {
            "并校验通过"
        } else {
            "（清单未声明哈希，只记录）"
        };
        self.progress(
            "installed",
            completed + 1,
            total,
            format!("「{}」已进库{note}", work.name),
        );
        Ok(())
    }

    fn wait_for_link(&self, work: &Work, completed: u64, total: u64) -> Result<String, Stop> {
        loop {
            self.check_cancel()?;
            match self.nxm.recv_timeout(Duration::from_millis(100)) {
                Ok(link) => match parse_nxm(&link) {
                    Ok(parsed) if parsed.matches(&work.source) => return Ok(link),
                    Ok(parsed) => self.progress(
                        "waiting",
                        completed,
                        total,
                        format!(
                            "收到的 nxm 链接（Mod {} · 文件 {}）与当前等待的「{}」不符，继续等待…",
                            parsed.mod_id, parsed.file_id, work.name
                        ),
                    ),
                    Err(reason) => self.progress(
                        "waiting",
                        completed,
                        total,
                        format!("收到的不是有效的 nxm 链接（{reason}），继续等待「{}」…", work.name),
                    ),
                },
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(Stop::Cancelled),
            }
        }
    }

    fn verify(&self) -> VerificationReport {
        let game = self.platform.locate_game().ok().flatten();
        let game_installed = game.is_some();
        let game_version = game
            .as_ref()
            .and_then(|game| self.platform.game_version(game).ok().flatten());
        let me3 = self.platform.locate_me3().ok().flatten();
        let me3_installed = me3.is_some();
        let me3_version = me3.as_ref().and_then(|me3| me3.version.clone());
        let game_running = self.platform.is_game_running().unwrap_or(false);
        let ids = self.library.ids();
        let input = VerifyInput {
            game_installed,
            game_version: game_version.as_deref(),
            me3_installed,
            me3_bundled: self.platform.uses_bundled_me3(),
            me3_version: me3_version.as_deref(),
            library: &ids,
            bound_save: self.bound_save.as_ref(),
            save_problem: self.save_problem,
            game_running,
        };
        let (readiness, issues) = super::packs::verify_installed(
            &self.manifest, &input, self.library.as_ref(), self.packs_dir.as_deref(),
        );
        VerificationReport {
            pack_id: self.manifest.pack.id.as_str().to_owned(),
            readiness: map_readiness(readiness),
            issues: issues.iter().map(map_issue).collect(),
        }
    }
}

/// 分享码不携带随包资源或配置，不能只凭计划里的文件数断言已可安装。
/// 新包只写进本次独占创建的目录，避免覆盖同 ID 的本地清单、绑定或手工改动。
fn install_manifest(
    root: Option<&Path>,
    manifest: &PackManifest,
    library: &dyn crate::library::Library,
) -> Result<(), AppError> {
    let ids = library.ids();
    let check = domain_plan(manifest, &ids, DomainInstallMode::Offline);
    if !check.blockers.is_empty() || check.items.iter().any(|i| i.action != DomainPlanAction::Present) {
        return Err(app_error("pack-incomplete", "尚有未核对的模组或随包文件，未保存清单"));
    }
    let Some(root) = root else { return Ok(()) };
    let id = manifest.pack.id.as_str();
    if let Some(entry) = manifest.enabled_mods().find(|entry| super::packs::files_missing(entry, id, library, Some(root))) {
        return Err(app_error("mod-missing", format!("找不到「{}」指定的模组入口，请核对文件名和解压目录", entry.name)));
    }
    fs::create_dir_all(root).map_err(|e| io_error("无法创建整合包根目录", e))?;
    let dir = root.join(id);
    if let Err(error) = fs::create_dir(&dir) {
        if error.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(io_error("无法创建整合包目录", error));
        }
        // 再次导入同一份清单时允许复用，但禁止改写不同内容。
        if fs::read_to_string(dir.join("pack.toml")).ok()
            .and_then(|s| PackManifest::from_toml(&s).ok()).as_ref() == Some(manifest)
        {
            return Ok(());
        }
        return Err(app_error("pack-conflict", format!("已有同名目录 {id}，保留原文件，未写入清单")));
    }
    if let Err(error) = super::packs::write_pack_manifest(root, manifest) {
        let _ = fs::remove_dir(&dir); // 仅清理本次创建且仍为空的目录。
        return Err(error);
    }
    Ok(())
}

fn finished_message(report: &VerificationReport) -> String {
    match report.readiness {
        nightferry_contract::Readiness::Ready => "安装完成，一致性校验通过".to_owned(),
        nightferry_contract::Readiness::Attention => {
            format!("安装完成，一致性校验有 {} 项需要留意", report.issues.len())
        }
        nightferry_contract::Readiness::Blocked => {
            let blockers = report
                .issues
                .iter()
                .filter(|issue| issue.severity == Severity::Blocker)
                .count();
            format!("安装完成，但一致性校验有 {blockers} 项拦截，暂不能出发")
        }
    }
}

struct NxmRef {
    domain: String,
    mod_id: u64,
    file_id: u64,
}

impl NxmRef {
    fn matches(&self, source: &NexusSource) -> bool {
        self.domain.eq_ignore_ascii_case(&source.domain)
            && self.mod_id == source.mod_id
            && self.file_id == source.file_id
    }
}

fn plan_not_found(plan_id: &str) -> AppError {
    app_error("plan-not-found", format!("没有这个安装计划：{plan_id}；请重新解析分享码"))
}

/// 只用清单里的来源信息拼 N 网文件页链接；不带会话，不带文件。
fn file_page_url(source: &NexusSource) -> String {
    format!(
        "https://www.nexusmods.com/{}/mods/{}?tab=files&file_id={}",
        source.domain, source.mod_id, source.file_id
    )
}

/// 流式算文件的 sha256（文件可能很大，不整块读进内存）。
fn sha256_file(path: &Path) -> Result<BlobId, String> {
    let file = fs::File::open(path).map_err(|error| format!("无法读取：{error}"))?;
    let mut reader = std::io::BufReader::with_capacity(1024 * 1024, file);
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let read = reader.read(&mut buffer).map_err(|error| format!("读取失败：{error}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let hex: String = hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    BlobId::parse(&hex).map_err(|error| error.to_string())
}

/// key 文件只让当前用户能读。
#[cfg(unix)]
fn restrict_to_owner(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict_to_owner(_path: &Path) {}

/// 解析 nxm://<domain>/mods/<mod_id>/files/<file_id>?key=…&expires=… 里的来源部分。
/// 链接来自浏览器，不能信任：只取需要的字段，格式不对就拒绝。
fn parse_nxm(link: &str) -> Result<NxmRef, String> {
    let rest = link
        .trim()
        .strip_prefix("nxm://")
        .ok_or_else(|| "不是 nxm:// 链接".to_owned())?;
    let (path, _query) = rest.split_once('?').unwrap_or((rest, ""));
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() != 5 || parts[1] != "mods" || parts[3] != "files" {
        return Err("路径应为 nxm://<domain>/mods/<mod_id>/files/<file_id>".to_owned());
    }
    let domain = parts[0];
    if domain.is_empty()
        || !domain
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err("域名不合法".to_owned());
    }
    let number = |value: &str, what: &str| {
        value
            .parse::<u64>()
            .ok()
            .filter(|number| *number > 0)
            .ok_or_else(|| format!("{what} 不是正整数"))
    };
    Ok(NxmRef {
        domain: domain.to_owned(),
        mod_id: number(parts[2], "mod_id")?,
        file_id: number(parts[4], "file_id")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        host::test_support::temp_root,
        library::{Library, LibraryError},
    };
    use nightferry_contract::{CancelJobRequest, Readiness};
    use nightferry_platform::{
        fixture::FixturePlatform, GameInstall, LaunchOptions, Me3Install, Platform, PlatformError,
        SaveAccount as PlatformSaveAccount,
    };
    use std::{
        collections::BTreeSet,
        process::Command,
        thread::sleep,
        time::Duration,
    };

    // ---- 测试替身：平台、库、下载器 ----

    struct SharedPlatform(Arc<FixturePlatform>);

    impl Platform for SharedPlatform {
        fn name(&self) -> &'static str {
            self.0.name()
        }
        fn app_data_dir(&self) -> Result<PathBuf, PlatformError> {
            self.0.app_data_dir()
        }
        fn locate_game(&self) -> Result<Option<GameInstall>, PlatformError> {
            self.0.locate_game()
        }
        fn game_version(&self, game: &GameInstall) -> Result<Option<String>, PlatformError> {
            self.0.game_version(game)
        }
        fn save_accounts(&self) -> Result<Vec<PlatformSaveAccount>, PlatformError> {
            self.0.save_accounts()
        }
        fn locate_me3(&self) -> Result<Option<Me3Install>, PlatformError> {
            self.0.locate_me3()
        }
        fn is_game_running(&self) -> Result<bool, PlatformError> {
            self.0.is_game_running()
        }
        fn me3_command(
            &self,
            me3: &Me3Install,
            profile: &Path,
            options: &LaunchOptions,
        ) -> Result<Command, PlatformError> {
            self.0.me3_command(me3, profile, options)
        }
        fn register_url_scheme(&self, scheme: &str) -> Result<(), PlatformError> {
            self.0.register_url_scheme(scheme)
        }
        fn open_url(&self, url: &str) -> Result<(), PlatformError> {
            self.0.open_url(url)
        }
    }

    /// 落盘到临时目录的库。
    #[derive(Clone)]
    struct TempLibrary {
        root: PathBuf,
        ids: Arc<Mutex<BTreeSet<BlobId>>>,
    }

    impl TempLibrary {
        fn new(root: PathBuf, ids: impl IntoIterator<Item = BlobId>) -> Self {
            Self {
                root,
                ids: Arc::new(Mutex::new(ids.into_iter().collect())),
            }
        }
        fn file_path(&self, id: &BlobId) -> PathBuf {
            self.root.join(id.relative_path())
        }
    }

    impl Library for TempLibrary {
        fn ids(&self) -> BTreeSet<BlobId> {
            self.ids.lock().expect("库").clone()
        }
        fn path(&self, id: &BlobId) -> PathBuf {
            self.root.join(id.relative_path())
        }
        fn put(&self, id: &BlobId, downloaded: &Path) -> Result<(), LibraryError> {
            let bytes = fs::read(downloaded)?;
            if BlobId::from_bytes(&bytes) != *id {
                return Err(LibraryError::Other("测试库收到哈希不符的文件".to_owned()));
            }
            let path = self.file_path(id);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&path, bytes)?;
            self.ids.lock().expect("库").insert(id.clone());
            Ok(())
        }
    }

    /// 不联网的下载器：按 file_id 返回预先放好的字节，并记下每次请求。
    #[derive(Clone, Default)]
    struct FakeDownloader {
        responses: Arc<Mutex<BTreeMap<u64, Vec<u8>>>>,
        requests: Arc<Mutex<Vec<DownloadRequest>>>,
    }

    impl FakeDownloader {
        fn respond(&self, file_id: u64, bytes: &[u8]) {
            self.responses.lock().expect("下载").insert(file_id, bytes.to_vec());
        }
        fn requests(&self) -> Vec<DownloadRequest> {
            self.requests.lock().expect("下载").clone()
        }
    }

    impl Downloader for FakeDownloader {
        fn download(&self, request: &DownloadRequest, destination: &Path) -> Result<PathBuf, DownloadError> {
            self.requests.lock().expect("下载").push(request.clone());
            let bytes = self
                .responses
                .lock()
                .expect("下载")
                .get(&request.file_id)
                .cloned()
                .ok_or_else(|| DownloadError::Failed("测试没有准备这个文件".to_owned()))?;
            fs::create_dir_all(destination)?;
            let path = destination.join(format!("{}-{}.bin", request.mod_id, request.file_id));
            fs::write(&path, &bytes)?;
            Ok(path)
        }
    }

    struct Rig {
        host: Host,
        platform: Arc<FixturePlatform>,
        library: TempLibrary,
        downloader: FakeDownloader,
        events: Arc<Mutex<Vec<AppEvent>>>,
    }

    fn rig(label: &str, present: Vec<BlobId>) -> Rig {
        let root = temp_root(label);
        let platform = Arc::new(FixturePlatform::new(root.clone()).expect("夹具"));
        let library = TempLibrary::new(root.join("test-library"), present);
        let downloader = FakeDownloader::default();
        let mut host = Host::new(
            Box::new(SharedPlatform(platform.clone())),
            Vec::new(),
            Box::new(library.clone()),
            false,
        )
        .with_downloader(Box::new(downloader.clone()));
        host.set_nexus_api_key("test-key");
        host.set_nexus_premium(Some(false));
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        host.set_notifier(move |event| sink.lock().expect("事件").push(event));
        Rig {
            host,
            platform,
            library,
            downloader,
            events,
        }
    }

    fn manifest(pack_id: &str, mods: &[(&str, u64, u64, Option<BlobId>)]) -> PackManifest {
        let mut text = format!(
            "[pack]\nid = \"{pack_id}\"\nname = \"测试整合包\"\nversion = \"1.0.0\"\ngame_version = \"17890123\"\nme3_version = \"0.14.0\"\n"
        );
        for (name, mod_id, file_id, sha) in mods {
            text.push_str(&format!(
                "\n[[mods]]\nname = \"{name}\"\nsource = \"nexus\"\nkind = \"native\"\nentry = \"mod{mod_id}.dll\"\ndomain = \"eldenringnightreign\"\nmod_id = {mod_id}\nfile_id = {file_id}\n"
            ));
            if let Some(sha) = sha {
                text.push_str(&format!("sha256 = \"{}\"\n", sha.as_str()));
            }
        }
        PackManifest::from_toml(&text).expect("测试清单")
    }

    #[test]
    fn default_host_does_not_take_over_browser_downloads() {
        let root = temp_root("manual-with-key");
        let platform = FixturePlatform::new(root).unwrap();
        let mut host = Host::open(Box::new(platform)).unwrap();
        host.set_nexus_api_key("fixture-only");
        let pack = manifest("shared", &[("插件", 1, 10, Some(BlobId::from_bytes(b"one")))]);
        let request = PlanInstallRequest { code: encode_share_code(&pack).unwrap() };
        let plan = host.plan_install(&request).unwrap();
        assert_eq!(plan.mode, InstallMode::Free);
        assert!(!plan.can_download);
        assert!(plan.blockers.is_empty());
        assert!(plan.items[0].detail.contains("来源页"));
        let error = host.start_install(&StartInstallRequest { plan_id: plan.plan_id }).unwrap_err();
        assert_eq!(error.code, "download-unavailable");
    }

    #[test]
    fn missing_hash_blocks_download_before_opening_the_browser() {
        let mut rig = rig("missing-hash", Vec::new());
        let pack = manifest("shared-pack", &[("未校验", 2, 22, None)]);
        let code = encode_share_code(&pack).expect("分享码");
        let plan = rig.host.plan_install(&PlanInstallRequest { code }).expect("计划");
        assert_eq!(plan.items[0].action, PlanAction::Unverified);
        assert!(plan.blockers.iter().any(|i| i.message.contains("SHA-256")));
        let request = PlanRequest { plan_id: plan.plan_id.clone() };
        assert_eq!(rig.host.open_plan_pages(&request).expect("没有可下载文件"), 0);
        let error = rig.host.start_install(&StartInstallRequest { plan_id: plan.plan_id })
            .expect_err("不应启动未经校验的下载");
        assert_eq!(error.code, "plan-blocked");
        assert!(rig.platform.registered_schemes().is_empty());
    }

    #[test]
    fn offline_import_waits_for_every_file_then_survives_restart() {
        let root = temp_root("install-persist");
        let platform = FixturePlatform::new(root.clone()).unwrap();
        let path = platform.app_data_dir().unwrap().join("packs/shared/pack.toml");
        let mut host = Host::open(Box::new(platform)).unwrap();
        let pack = manifest("shared", &[
            ("第一项", 1, 10, Some(BlobId::from_bytes(b"one"))),
            ("第二项", 2, 20, Some(BlobId::from_bytes(b"two"))),
        ]);
        let request = PlanInstallRequest { code: encode_share_code(&pack).unwrap() };
        let plan = host.plan_install(&request).unwrap();
        assert!(!plan.installed && !path.exists());
        let import = |host: &mut Host, name: &str, bytes: &[u8]| {
            let file = root.join(name);
            fs::write(&file, bytes).unwrap();
            let result = host.import_files(&ImportFilesRequest {
                plan_id: plan.plan_id.clone(),
                paths: vec![file.to_string_lossy().into_owned()],
            }).unwrap();
            assert_eq!(fs::read(file).unwrap(), bytes);
            result
        };
        assert_eq!(import(&mut host, "mod1.dll", b"one").still_missing, ["第二项"]);
        assert!(!path.exists());
        assert_eq!(import(&mut host, "mod2.dll", b"wrong").unmatched, ["mod2.dll"]);
        assert!(host.snapshot().packs.is_empty());
        assert!(import(&mut host, "mod2.dll", b"two").failed.is_empty());
        assert_eq!(PackManifest::from_toml(&fs::read_to_string(&path).unwrap()).unwrap(), pack);
        assert_eq!(host.snapshot().packs.len(), 1);
        drop(host);
        let mut host = Host::open(Box::new(FixturePlatform::new(root.clone()).unwrap())).unwrap();
        assert!(host.plan_install(&request).unwrap().installed);
        assert_eq!(host.pack_detail("shared").unwrap().summary.missing_count, 0);

        let before = fs::read(&path).unwrap();
        let mut altered = pack;
        altered.mods.reverse();
        let conflict = host.plan_install(&PlanInstallRequest { code: encode_share_code(&altered).unwrap() }).unwrap();
        assert!(conflict.blockers.iter().any(|i| i.code == "pack-conflict"));
        assert!(host.start_install(&StartInstallRequest { plan_id: conflict.plan_id }).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(host.snapshot().packs.len(), 1);
    }

    #[test]
    fn imported_native_mod_must_contain_the_declared_dll() {
        let root = temp_root("install-entry");
        let mut host = Host::open(Box::new(FixturePlatform::new(root.clone()).unwrap())).unwrap();
        let pack = manifest("shared", &[("插件", 1, 11, Some(BlobId::from_bytes(b"payload")))]);
        let plan = host.plan_install(&PlanInstallRequest { code: encode_share_code(&pack).unwrap() }).unwrap();
        let file = root.join("different.dll");
        fs::write(&file, b"payload").unwrap();
        let result = host.import_files(&ImportFilesRequest {
            plan_id: plan.plan_id,
            paths: vec![file.to_string_lossy().into_owned()],
        }).unwrap();
        assert_eq!(result.failed.len(), 1);
        assert!(host.snapshot().packs.is_empty());
    }

    #[test]
    fn removing_key_invalidates_pending_downloads() {
        let mut rig = rig("install-revoke", vec![]);
        let pack = manifest("shared", &[("插件", 1, 11, Some(BlobId::from_bytes(b"payload")))]);
        let plan = rig.host.plan_install(&PlanInstallRequest { code: encode_share_code(&pack).unwrap() }).unwrap();
        assert_eq!(plan.mode, InstallMode::Free);
        rig.host.set_nexus_api_key("");
        assert!(rig.host.start_install(&StartInstallRequest { plan_id: plan.plan_id }).is_err());
        assert!(rig.platform.registered_schemes().is_empty());
    }

    fn events(rig: &Rig) -> Vec<AppEvent> {
        rig.events.lock().expect("事件").clone()
    }

    fn wait_until(mut check: impl FnMut() -> bool, what: &str) {
        for _ in 0..600 {
            if check() {
                return;
            }
            sleep(Duration::from_millis(10));
        }
        panic!("等待超时：{what}");
    }

    fn job_finished(rig: &Rig, job_id: &str) -> Option<(bool, Option<String>)> {
        events(rig).into_iter().rev().find_map(|event| match event {
            AppEvent::JobFinished { job_id: id, ok, message } if id == job_id => Some((ok, message)),
            _ => None,
        })
    }

    fn has_progress(rig: &Rig, job_id: &str, phase: &str) -> bool {
        events(rig).into_iter().any(|event| {
            matches!(event, AppEvent::JobProgress { job_id: id, phase: p, .. } if id == job_id && p == phase)
        })
    }

    // ---- 测试 ----

    #[test]
    fn share_code_round_trips_and_plans_three_modes() {
        let root = temp_root("install-share");
        let platform = Arc::new(FixturePlatform::new(root.clone()).expect("夹具"));
        let present_id = BlobId::from_bytes(b"present-in-library");
        let missing_id = BlobId::from_bytes(b"missing-from-library");
        let library = TempLibrary::new(root.join("test-library"), vec![present_id.clone()]);
        let manifest = manifest(
            "shared-pack",
            &[
                ("已有的", 1, 11, Some(present_id)),
                ("缺少的", 2, 22, Some(missing_id)),
            ],
        );
        let mut host = Host::new(
            Box::new(SharedPlatform(platform)),
            vec![manifest.clone()],
            Box::new(library),
            false,
        );
        let shared = host
            .share_code(&ShareCodeRequest {
                pack_id: "shared-pack".to_owned(),
            })
            .expect("生成分享码");
        assert!(shared.code.starts_with("NF1."));
        assert_eq!(shared.length as usize, shared.code.chars().count());
        let decoded = decode_share_code(&shared.code).expect("解码");
        assert_eq!(decoded, manifest);
        assert_eq!(decoded.enabled_mods().count(), 2);

        let plan = |host: &mut Host, code: &str| {
            host.plan_install(&PlanInstallRequest { code: code.to_owned() })
                .expect("安装计划")
        };
        let code = shared.code.clone();

        // 没有 API key：Offline，缺的文件由用户下载后手动导入；离线本身不再拦住计划。
        let offline = plan(&mut host, &code);
        assert_eq!(offline.mode, InstallMode::Offline);
        assert!(!offline.blockers.iter().any(|issue| issue.message.contains("API key")));
        assert_eq!(
            offline.items.iter().filter(|item| item.action == PlanAction::Present).count(),
            1
        );
        assert_eq!(
            offline
                .items
                .iter()
                .filter(|item| item.action == PlanAction::ManualDownload)
                .count(),
            1
        );

        // 有 API key、非 Premium：Free，没有随包文件就没有阻碍。
        host.set_nexus_api_key("test-key");
        host.set_nexus_premium(Some(false));
        let free = plan(&mut host, &code);
        assert_eq!(free.mode, InstallMode::Free);
        assert!(free.blockers.is_empty(), "{:?}", free.blockers);
        let missing: Vec<&PlanItem> = free
            .items
            .iter()
            .filter(|item| item.action == PlanAction::ManualDownload)
            .collect();
        assert_eq!(missing.len(), 1);
        assert!(missing.iter().all(|item| item.detail.contains("浏览器")));

        // 有 API key 且 Premium：计划仍是 Premium，但条目按手动下载处理并说明原因。
        host.set_nexus_premium(Some(true));
        let premium = plan(&mut host, &code);
        assert_eq!(premium.mode, InstallMode::Premium);
        assert!(premium.blockers.is_empty());
        assert!(premium.items.iter().all(|item| item.action != PlanAction::Download));
        let converted: Vec<&PlanItem> = premium
            .items
            .iter()
            .filter(|item| item.action == PlanAction::ManualDownload)
            .collect();
        assert_eq!(converted.len(), 1);
        assert!(converted
            .iter()
            .all(|item| item.detail.contains("自动下载") && item.detail.contains("手动下载")));

        // 损坏的分享码给出可读错误，没有这个整合包也有明确的错误码。
        let error = host
            .plan_install(&PlanInstallRequest {
                code: "not-a-code".to_owned(),
            })
            .expect_err("不是分享码");
        assert_eq!(error.code, "share-code");
        assert!(error.message.contains("NF1"));
        let error = host
            .share_code(&ShareCodeRequest {
                pack_id: "nope".to_owned(),
            })
            .expect_err("没有这个整合包");
        assert_eq!(error.code, "pack-not-found");
    }

    #[test]
    fn free_install_puts_manual_download_into_library_and_verifies() {
        let present_id = BlobId::from_bytes(b"present-mod");
        let mut rig = rig("install-free", vec![present_id.clone()]);
        let missing_bytes = b"nightferry-manual-mod-bytes";
        let missing_id = BlobId::from_bytes(missing_bytes);
        rig.downloader.respond(22, missing_bytes);
        let manifest = manifest(
            "shared-pack",
            &[
                ("已有的", 1, 11, Some(present_id.clone())),
                ("缺少的", 2, 22, Some(missing_id.clone())),
            ],
        );
        let code = encode_share_code(&manifest).expect("分享码");
        let plan = rig
            .host
            .plan_install(&PlanInstallRequest { code })
            .expect("计划");
        assert_eq!(plan.mode, InstallMode::Free);
        assert!(plan.blockers.is_empty());
        let actions: Vec<PlanAction> = plan.items.iter().map(|item| item.action).collect();
        assert_eq!(actions, [PlanAction::Present, PlanAction::ManualDownload]);

        let handle = rig
            .host
            .start_install(&StartInstallRequest {
                plan_id: plan.plan_id.clone(),
            })
            .expect("开始安装");
        assert_eq!(rig.platform.registered_schemes(), vec!["nxm"]);
        wait_until(|| !rig.platform.opened_urls().is_empty(), "打开文件页");
        assert_eq!(
            rig.platform.opened_urls(),
            vec!["https://www.nexusmods.com/eldenringnightreign/mods/2?tab=files&file_id=22"]
        );
        wait_until(|| has_progress(&rig, &handle.job_id, "waiting"), "等待 nxm 链接");

        let link = "nxm://eldenringnightreign/mods/2/files/22?key=secret&expires=999";
        rig.host.receive_nxm(link);
        wait_until(|| job_finished(&rig, &handle.job_id).is_some(), "安装完成");

        let (ok, message) = job_finished(&rig, &handle.job_id).expect("完成事件");
        assert!(ok, "{message:?}");
        assert!(message.unwrap_or_default().contains("安装完成"));

        // 下载请求带上了正确的来源和期望哈希。
        let requests = rig.downloader.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].link, link);
        assert_eq!(requests[0].mod_id, 2);
        assert_eq!(requests[0].file_id, 22);
        assert_eq!(requests[0].expected_sha256.as_deref(), Some(missing_id.as_str()));

        // 文件真的进了临时目录里的库。
        assert!(rig.library.ids().contains(&missing_id));
        assert_eq!(fs::read(rig.library.file_path(&missing_id)).expect("库文件"), missing_bytes);

        // 收到过 nxm 事件，进度里有打开、等待、入库、校验。
        let all = events(&rig);
        assert!(all
            .iter()
            .any(|event| matches!(event, AppEvent::NxmReceived { link: seen } if seen == "nxm://eldenringnightreign/mods/2/files/22")));
        for phase in ["opening", "waiting", "downloading", "installed", "verifying"] {
            assert!(has_progress(&rig, &handle.job_id, phase), "缺少阶段 {phase}");
        }
        let progress: Vec<(u64, Option<u64>)> = all
            .iter()
            .filter_map(|event| match event {
                AppEvent::JobProgress {
                    job_id,
                    completed,
                    total,
                    ..
                } if *job_id == handle.job_id => Some((*completed, *total)),
                _ => None,
            })
            .collect();
        assert!(progress
            .iter()
            .any(|(completed, total)| *completed == 1 && *total == Some(1)));

        // 完成后做了一次 verify_pack：Mod 不再缺失，只剩新包还没绑定存档这一条。
        let report = all
            .into_iter()
            .find_map(|event| match event {
                AppEvent::InstallVerified { job_id, report } if job_id == handle.job_id => Some(report),
                _ => None,
            })
            .expect("校验结果");
        assert_eq!(report.pack_id, "shared-pack");
        assert_eq!(report.readiness, Readiness::Blocked);
        let codes: Vec<&str> = report.issues.iter().map(|issue| issue.code.as_str()).collect();
        assert_eq!(codes, ["save-unbound"], "{report:?}");
    }

    #[test]
    fn hash_mismatch_is_rejected_and_nothing_enters_library() {
        let mut rig = rig("install-mismatch", Vec::new());
        let wanted = b"the-real-file";
        let expected_id = BlobId::from_bytes(wanted);
        rig.downloader.respond(22, b"some-other-file");
        let manifest = manifest("shared-pack", &[("缺少的", 2, 22, Some(expected_id.clone()))]);
        let code = encode_share_code(&manifest).expect("分享码");
        let plan = rig
            .host
            .plan_install(&PlanInstallRequest { code })
            .expect("计划");
        let handle = rig
            .host
            .start_install(&StartInstallRequest {
                plan_id: plan.plan_id.clone(),
            })
            .expect("开始安装");
        wait_until(|| has_progress(&rig, &handle.job_id, "waiting"), "等待 nxm 链接");
        rig.host
            .receive_nxm("nxm://eldenringnightreign/mods/2/files/22?key=secret&expires=999");
        wait_until(|| job_finished(&rig, &handle.job_id).is_some(), "任务结束");

        let (ok, message) = job_finished(&rig, &handle.job_id).expect("完成事件");
        assert!(!ok);
        let message = message.unwrap_or_default();
        assert!(message.contains("哈希不符"), "{message}");
        assert!(rig.library.ids().is_empty());
        assert!(!rig.library.file_path(&expected_id).exists());
        let all = events(&rig);
        assert!(!all.iter().any(|event| matches!(event, AppEvent::InstallVerified { .. })));
    }

    #[test]
    fn mismatched_nxm_link_is_ignored_until_cancel() {
        let mut rig = rig("install-cancel", Vec::new());
        let bytes = b"cancel-me";
        let id = BlobId::from_bytes(bytes);
        rig.downloader.respond(22, bytes);
        let manifest = manifest("shared-pack", &[("缺少的", 2, 22, Some(id.clone()))]);
        let code = encode_share_code(&manifest).expect("分享码");
        let plan = rig
            .host
            .plan_install(&PlanInstallRequest { code })
            .expect("计划");
        let handle = rig
            .host
            .start_install(&StartInstallRequest {
                plan_id: plan.plan_id.clone(),
            })
            .expect("开始安装");
        wait_until(|| has_progress(&rig, &handle.job_id, "waiting"), "等待 nxm 链接");

        // 别的 Mod 的链接：不匹配，任务继续等待，不下载也不结束。
        rig.host
            .receive_nxm("nxm://eldenringnightreign/mods/9/files/99?key=secret&expires=999");
        wait_until(
            || {
                events(&rig).into_iter().any(|event| {
                    matches!(event, AppEvent::JobProgress { job_id, message, .. } if job_id == handle.job_id && message.contains("不符"))
                })
            },
            "提示链接不符",
        );
        assert!(rig.downloader.requests().is_empty());
        assert!(job_finished(&rig, &handle.job_id).is_none());

        rig.host
            .cancel_job(&CancelJobRequest {
                job_id: handle.job_id.clone(),
            })
            .expect("取消");
        wait_until(|| job_finished(&rig, &handle.job_id).is_some(), "取消结束");
        let (ok, message) = job_finished(&rig, &handle.job_id).expect("完成事件");
        assert!(!ok);
        assert!(message.unwrap_or_default().contains("取消"));
        assert!(rig.library.ids().is_empty());
        assert!(rig.downloader.requests().is_empty());

        // 取消一个已经不存在的任务会报错。
        let error = rig
            .host
            .cancel_job(&CancelJobRequest { job_id: handle.job_id })
            .expect_err("任务已结束");
        assert_eq!(error.code, "job-not-found");
    }

    #[test]
    fn offline_plan_skips_browser_handoff_and_imports_by_hand() {
        let rig_root = temp_root("install-offline");
        let platform = Arc::new(FixturePlatform::new(rig_root.clone()).expect("夹具"));
        let library = TempLibrary::new(rig_root.join("test-library"), Vec::new());
        let mut host = Host::new(
            Box::new(SharedPlatform(platform.clone())),
            Vec::new(),
            Box::new(library.clone()),
            false,
        );
        let bytes = b"offline";
        let id = BlobId::from_bytes(bytes);
        let manifest = manifest("shared-pack", &[("缺少的", 2, 22, Some(id.clone()))]);
        let code = encode_share_code(&manifest).expect("分享码");
        let plan = host.plan_install(&PlanInstallRequest { code }).expect("计划");
        assert_eq!(plan.mode, InstallMode::Offline);
        assert!(plan.blockers.is_empty(), "离线不再拦住计划");

        // 由本程序接管下载需要 key，离线时明确拒绝。
        let error = host
            .start_install(&StartInstallRequest { plan_id: plan.plan_id.clone() })
            .expect_err("离线");
        assert_eq!(error.code, "plan-offline");
        let error = host
            .start_install(&StartInstallRequest { plan_id: "plan-nope".to_owned() })
            .expect_err("没有这个计划");
        assert_eq!(error.code, "plan-not-found");

        // 打开文件页不需要 key。
        let opened = host
            .open_plan_pages(&PlanRequest { plan_id: plan.plan_id.clone() })
            .expect("打开");
        assert_eq!(opened, 1);
        assert!(platform.opened_urls().iter().any(|url| url.contains("/mods/2?tab=files&file_id=22")));

        // 导入一个哈希对不上的文件：被拒绝，什么都不进库。
        let wrong = rig_root.join("wrong.zip");
        fs::write(&wrong, b"wrong").expect("写文件");
        let result = host
            .import_files(&ImportFilesRequest {
                plan_id: plan.plan_id.clone(),
                paths: vec![wrong.to_string_lossy().into_owned()],
            })
            .expect("导入");
        assert!(result.imported.is_empty());
        assert_eq!(result.unmatched.len(), 1);
        assert_eq!(result.still_missing, ["缺少的"]);

        // 导入正确的文件：进库，计划里不再缺；原文件不动。
        let right = rig_root.join("right.zip");
        fs::write(&right, bytes).expect("写文件");
        let result = host
            .import_files(&ImportFilesRequest {
                plan_id: plan.plan_id.clone(),
                paths: vec![right.to_string_lossy().into_owned()],
            })
            .expect("导入");
        assert_eq!(result.imported, ["缺少的"]);
        assert!(result.still_missing.is_empty());
        assert!(library.ids().contains(&id));
        assert!(right.is_file(), "原文件不动");

        // 读不了的文件记在 failed 里。
        let result = host
            .import_files(&ImportFilesRequest {
                plan_id: plan.plan_id,
                paths: vec![rig_root.join("nope.zip").to_string_lossy().into_owned()],
            })
            .expect("导入");
        assert_eq!(result.failed.len(), 1);
    }

    #[test]
    fn nexus_key_is_saved_cleared_and_reported() {
        let rig_root = temp_root("install-key");
        let platform = Arc::new(FixturePlatform::new(rig_root.clone()).expect("夹具"));
        let library = TempLibrary::new(rig_root.join("test-library"), Vec::new());
        let mut host = Host::new(Box::new(SharedPlatform(platform)), Vec::new(), Box::new(library), false);
        assert!(!host.snapshot().environment.nexus.api_key_present);

        let snapshot = host
            .set_nexus_key(&SetNexusKeyRequest { api_key: "  abc123  ".to_owned() })
            .expect("保存");
        assert!(snapshot.environment.nexus.api_key_present);
        let key_file = rig_root.join("data").join("nexus").join("api-key");
        assert_eq!(fs::read_to_string(&key_file).expect("key 文件"), "abc123");

        // 清单里的模式跟着变。
        let code = encode_share_code(&manifest("shared-pack", &[("缺少的", 2, 22, None)])).expect("分享码");
        assert_eq!(host.plan_install(&PlanInstallRequest { code: code.clone() }).expect("计划").mode, InstallMode::Free);
        let snapshot = host
            .set_nexus_key(&SetNexusKeyRequest { api_key: "   ".to_owned() })
            .expect("清除");
        assert!(!snapshot.environment.nexus.api_key_present);
        assert!(!key_file.exists());
        assert_eq!(host.plan_install(&PlanInstallRequest { code }).expect("计划").mode, InstallMode::Offline);
    }

}

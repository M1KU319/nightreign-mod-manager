//! 本地导入分两步。扫描与解压在工作线程完成，确认时只接收 ID 和条目序号。
//! 每次写到新目录，最后原子替换清单。失败时旧清单、原文件和存档绑定均不变。
mod conflicts;
pub(super) use conflicts::Conflicts;
mod plan;
mod recognize;
mod source;
#[cfg(test)]
mod tests;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use nightferry_contract::{
    AppError, AppEvent, InstallLocalModsRequest, LocalInstallResult, LocalPreview, ScanLocalModsRequest,
};
use nightferry_domain::{GameId, MANIFEST_SCHEMA, PackId, PackManifest, PackMeta};
use tempfile::TempDir;

use super::{Host, PackState, Probe, app_error, io_error, now_ms, packs::write_pack_manifest};

type Result<T> = std::result::Result<T, AppError>;
const UNRECORDED: &str = "local-pending";

fn cancelled() -> AppError {
    app_error("local-cancel", "已取消本地导入。")
}
fn expired() -> AppError {
    app_error("local-expired", "整合包或导入预览已经变更，请重新选择文件。")
}

#[derive(Default)]
pub(super) struct LocalImports {
    scan: Option<(String, Arc<AtomicBool>)>,
    draft: Option<PreparedImport>,
}

struct Installed {
    manifest: PackManifest,
    roots: Vec<Option<PathBuf>>,
}

pub struct LocalImportJob {
    id: String,
    cancel: Arc<AtomicBool>,
    notify: Arc<dyn Fn(AppEvent) + Send + Sync>,
    parent: PathBuf,
    paths: Vec<PathBuf>,
    installed: Vec<Installed>,
}

pub struct PreparedImport {
    cancel: Arc<AtomicBool>,
    staging: TempDir,
    sources: Vec<String>,
    found: recognize::Found,
    previous: Vec<PackManifest>,
    preview: LocalPreview,
}

fn ensure_dir(dir: &Path) -> Result<()> {
    match fs::create_dir(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && source::checked_metadata(dir)?.is_dir() => {
            Ok(())
        }
        Err(e) => Err(io_error("无法建立模组目录", e)),
    }
}

impl LocalImportJob {
    /// 锁外执行。原件只读，临时目录不在游戏、存档或任何整合包目录内。
    pub fn scan(self) -> Result<PreparedImport> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(cancelled());
        }
        fs::create_dir_all(&self.parent).map_err(|e| io_error("无法建立数据目录", e))?;
        let staging = tempfile::Builder::new()
            .prefix("import-")
            .rand_bytes(12)
            .tempdir_in(&self.parent)
            .map_err(|e| io_error("无法创建临时目录", e))?;
        let mut reader = source::Reader::new(&self, staging.path());
        let sources = reader.read()?;
        let mut found = recognize::find(&self, &sources, &staging.path().join("ready"))?;
        if reader.skipped > 0 {
            found.warnings.push(format!(
                "跳过了 {} 项，包括启动器、脚本、存档或其他无关内容。",
                reader.skipped
            ));
        }
        let preview = plan::preview(&self, &found)?;
        if self.cancel.load(Ordering::Relaxed) {
            return Err(cancelled());
        }
        Ok(PreparedImport {
            staging,
            found,
            preview,
            cancel: self.cancel,
            sources: self
                .paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
            previous: self.installed.into_iter().map(|p| p.manifest).collect(),
        })
    }
}

impl Host {
    pub(super) fn local_import_label(&self, id: &str) -> Option<String> {
        let items = self.state.local_sources.get(id)?;
        let name = Path::new(items.first()?).file_name()?.to_string_lossy();
        Some(if items.len() > 1 {
            format!("{name} 等 {} 个来源", items.len())
        } else {
            name.into_owned()
        })
    }

    pub fn begin_local_import(&mut self, mut request: ScanLocalModsRequest) -> Result<LocalImportJob> {
        if let Some(id) = &request.previous_pack_id {
            self.pack(id)?;
            if !request.paths.is_empty() {
                return Err(app_error("local-selection", "请选择一种导入方式。"));
            }
            request.paths = self
                .state
                .local_sources
                .get(id)
                .cloned()
                .ok_or_else(|| app_error("local-origin", "尚未记录来源，请选择新版文件。"))?;
        }
        if request.scan_id.is_empty()
            || request.scan_id.len() > 80
            || request.paths.is_empty()
            || request.paths.len() > 256
        {
            return Err(app_error("local-selection", "请选择 1 至 256 个文件或目录。"));
        }
        let data = self
            .packs_dir
            .as_deref()
            .and_then(Path::parent)
            .ok_or_else(|| app_error("local-sample", "演示环境不写入文件。请使用桌面客户端。"))?;
        let installed = self
            .packs
            .iter()
            .map(|pack| {
                let manifest = pack.manifest.clone();
                let roots = manifest
                    .mods
                    .iter()
                    .map(|entry| self.mod_root(manifest.pack.id.as_str(), data, entry).ok())
                    .collect();
                Installed { manifest, roots }
            })
            .collect();
        let cancel = Arc::new(AtomicBool::new(false));
        let id = request.scan_id;
        if let Some((_, old)) = self.local_import.scan.replace((id.clone(), cancel.clone())) {
            old.store(true, Ordering::Relaxed);
        }
        self.local_import.draft = None;
        Ok(LocalImportJob {
            id,
            cancel,
            notify: self.notifier.clone(),
            parent: data.to_owned(),
            installed,
            paths: request.paths.into_iter().map(PathBuf::from).collect(),
        })
    }

    pub fn finish_local_import(&mut self, draft: PreparedImport) -> Result<LocalPreview> {
        if !self
            .local_import
            .scan
            .as_ref()
            .is_some_and(|(_, active)| Arc::ptr_eq(active, &draft.cancel))
        {
            return Err(cancelled());
        }
        let preview = draft.preview.clone();
        self.local_import.draft = Some(draft);
        Ok(preview)
    }

    pub fn cancel_local_import(&mut self, id: &str) {
        if let Some((current, flag)) = &self.local_import.scan
            && current == id
        {
            flag.store(true, Ordering::Relaxed);
            self.local_import = LocalImports::default();
        }
    }

    pub fn activate_pack(&mut self, id: &str) -> Result<()> {
        self.pack(id)?;
        let previous = self.state.active_pack_id.replace(id.to_owned());
        if let Err(error) = self.persist_state() {
            self.state.active_pack_id = previous;
            return Err(error);
        }
        Ok(())
    }

    fn new_local_pack(&self, name: &str, draft: &PreparedImport, root: &Path) -> Result<PackManifest> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
            return Err(app_error("local-name", "请输入 1 至 80 个字符的整合包名称。"));
        }
        let probe = self.probe();
        let mut pack = match &draft.found.meta {
            Some(meta) => meta.clone(),
            None => PackMeta {
                id: PackId::new(format!("local-{}", now_ms())).expect("时间戳标识"),
                schema: MANIFEST_SCHEMA,
                name: name.to_owned(),
                version: "1.0.0".into(),
                game: GameId::Nightreign,
                game_version: probe.game_version.unwrap_or_else(|| UNRECORDED.into()),
                me3_version: probe.me3_version.unwrap_or_else(|| UNRECORDED.into()),
                description: None,
                author: None,
            },
        };
        pack.name = name.to_owned();
        if source::relative(pack.id.as_str()).is_err()
            || root.join(pack.id.as_str()).exists()
            || self.pack(pack.id.as_str()).is_ok()
        {
            let suffix = draft
                .staging
                .path()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_ascii_lowercase();
            pack.id = PackId::new(format!("local-{suffix}"))
                .map_err(|_| app_error("local-name", "无法生成整合包标识。"))?;
        }
        Ok(PackManifest {
            pack,
            mods: Vec::new(),
            config: Vec::new(),
        })
    }

    /// 允许先整理模组再安装游戏或 me3。首次识别到本机版本后立即固定，后续照常检查。
    pub(super) fn record_local_versions(&mut self, probe: &Probe) {
        let Some(root) = &self.packs_dir else {
            return;
        };
        for pack in &mut self.packs {
            let meta = &pack.manifest.pack;
            if !meta.id.as_str().starts_with("local-")
                || (meta.game_version != UNRECORDED && meta.me3_version != UNRECORDED)
            {
                continue;
            }
            let mut manifest = pack.manifest.clone();
            if meta.game_version == UNRECORDED
                && let Some(version) = &probe.game_version
            {
                manifest.pack.game_version = version.clone();
            }
            if meta.me3_version == UNRECORDED
                && let Some(version) = &probe.me3_version
            {
                manifest.pack.me3_version = version.clone();
            }
            if &manifest.pack != meta && write_pack_manifest(root, &manifest).is_ok() {
                pack.manifest = manifest;
            }
        }
    }

    pub fn install_local_mods(&mut self, req: &InstallLocalModsRequest) -> Result<LocalInstallResult> {
        self.reap_launches();
        self.accept_installs();
        if self.game_running_now() {
            return Err(app_error("game-running", "请退出游戏，再确认导入。"));
        }
        let draft = self
            .local_import
            .draft
            .as_ref()
            .filter(|d| d.preview.scan_id == req.scan_id)
            .ok_or_else(expired)?;
        let root_dir = self.packs_dir.clone().ok_or_else(expired)?;
        let root = root_dir.as_path();
        let mut manifest = if let Some(id) = &req.pack_id {
            let current = &self.pack(id)?.manifest;
            if !draft.previous.contains(current) {
                return Err(expired());
            }
            let dir = root.join(id);
            source::checked_metadata(root)?;
            source::checked_metadata(&dir)?;
            let file = dir.join("pack.toml");
            source::checked_metadata(&file)?;
            let text = fs::read_to_string(&file).map_err(|e| io_error("无法核对原清单", e))?;
            if PackManifest::from_toml(&text).ok().as_ref() != Some(current) {
                return Err(expired());
            }
            current.clone()
        } else {
            self.new_local_pack(&req.name, draft, root)?
        };
        let batch = draft
            .staging
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string();
        let selection = draft.apply(req, &mut manifest, &batch)?;
        let result = LocalInstallResult {
            pack_id: manifest.pack.id.to_string(),
            name: manifest.pack.name.clone(),
            added: selection.added,
            updated: selection.updated,
            skipped: selection.skipped,
        };
        // 从此处起预览只可消费一次。校验错误留在上面，玩家可修正勾选后重试。
        let draft = self.local_import.draft.take().ok_or_else(expired)?;
        self.local_import.scan = None;
        let ready = draft.staging.path().join("ready");
        for i in 0..draft.found.items.len() {
            if !selection.keep.contains(&i) {
                fs::remove_dir_all(ready.join(i.to_string())).map_err(|e| io_error("无法移除未选条目", e))?;
            }
        }
        let id = &result.pack_id;
        ensure_dir(root)?;
        let dir = root.join(id);
        let local = dir.join("local");
        let dest = local.join(&batch);
        if req.pack_id.is_none() {
            fs::create_dir(&dir).map_err(|e| io_error("无法新建整合包，未覆盖原目录", e))?;
        }
        let mut moved = false;
        let committed = (|| {
            ensure_dir(&local)?;
            if dest.try_exists().map_err(|e| io_error("无法核对目标目录", e))? {
                return Err(expired());
            }
            if result.updated > 0 {
                fs::copy(dir.join("pack.toml"), ready.join("previous.toml"))
                    .map_err(|e| io_error("无法保留更新前的清单", e))?;
            }
            fs::rename(&ready, &dest).map_err(|e| io_error("无法保存模组文件", e))?;
            moved = true;
            let previous = self.state.active_pack_id.replace(id.clone());
            let old_paths = self.state.local_sources.insert(id.clone(), draft.sources);
            let saved = self.persist_state();
            let wrote_state = saved.is_ok();
            if let Err(error) = saved.and_then(|_| write_pack_manifest(root, &manifest)) {
                self.state.active_pack_id = previous;
                match old_paths {
                    Some(paths) => {
                        self.state.local_sources.insert(id.clone(), paths);
                    }
                    None => {
                        self.state.local_sources.remove(id);
                    }
                }
                if wrote_state {
                    self.persist();
                }
                return Err(error);
            }
            Ok(())
        })();
        if let Err(error) = committed {
            if moved {
                let _ = fs::remove_dir_all(dest);
            }
            if req.pack_id.is_none() {
                let _ = fs::remove_dir(local);
                let _ = fs::remove_dir(dir);
            }
            return Err(error);
        }
        if req.pack_id.is_some() {
            let pack = self.pack_mut(id)?;
            pack.manifest = manifest;
            pack.conflicts.take();
        } else {
            self.packs.push(PackState::new(manifest));
        }
        Ok(result)
    }
}

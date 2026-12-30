//! 每个文件都先写进临时目录的数字槽位。用户给的路径和压缩包里的名字只用来认模组。
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{BufReader, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use nightferry_contract::{AppError, AppEvent};
use sevenz_rust2::{ArchiveReader, Password};
use sha2::{Digest, Sha256};
use zip::ZipArchive;

use super::{LocalImportJob, Result, app_error, io_error};

const MAX_ENTRIES: usize = 50_000;
pub(super) const MAX_BYTES: u64 = 16 * 1024 * 1024 * 1024;
const MAX_DEPTH: usize = 24;
const MAX_LIST: u64 = 1024 * 1024;

#[derive(Clone)]
pub(super) struct Stored {
    pub temp: PathBuf,
    pub bytes: u64,
    pub hash: [u8; 32],
}

pub(super) struct Source {
    pub label: String,
    pub name: String,
    pub files: BTreeMap<String, Stored>,
    names: BTreeSet<String>,
}

impl Source {
    fn new(label: String, name: String) -> Self {
        Self {
            label,
            name,
            files: BTreeMap::new(),
            names: BTreeSet::new(),
        }
    }
}

fn unsafe_name(path: &str) -> AppError {
    app_error(
        "local-path",
        format!(
            "不安全或 Windows 不支持的路径「{}」。请检查来源。",
            path.chars().take(160).collect::<String>()
        ),
    )
}

pub(super) fn relative(path: &str) -> Result<String> {
    let replaced = path.replace('\\', "/");
    let replaced = replaced.strip_prefix("./").unwrap_or(&replaced);
    let path = replaced.strip_suffix('/').unwrap_or(replaced);
    if path.is_empty() || path.len() > 900 || path.split('/').count() > MAX_DEPTH {
        return Err(unsafe_name(path));
    }
    for part in path.split('/') {
        let device = part
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        if part.is_empty()
            || part.ends_with([' ', '.'])
            || part.encode_utf16().count() > 240
            || part.contains([':', '"', '<', '>', '|', '?', '*'])
            || part
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
            || matches!(
                device.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            )
            || ["COM", "LPT"].iter().any(|p| {
                device
                    .strip_prefix(p)
                    .is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n))
            })
        {
            return Err(unsafe_name(path));
        }
    }
    Ok(path.to_owned())
}

pub(super) fn checked_metadata(path: &Path) -> Result<fs::Metadata> {
    let meta = path
        .symlink_metadata()
        .map_err(|e| io_error("无法读取文件信息", e))?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(unsafe_name(&path.to_string_lossy()));
        }
    }
    if meta.is_symlink() || !(meta.is_dir() || meta.is_file()) {
        return Err(unsafe_name(&path.to_string_lossy()));
    }
    Ok(meta)
}

fn file_name(path: &Path) -> Result<String> {
    let value = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| unsafe_name(&path.to_string_lossy()))?;
    if value.contains('\\') {
        return Err(unsafe_name(value));
    }
    relative(value)
}

pub(super) fn ext(name: &str) -> &str {
    name.rsplit('/')
        .next()
        .unwrap_or(name)
        .rsplit_once('.')
        .map(|(_, e)| e)
        .unwrap_or("")
}

fn exclude(path: &str) -> bool {
    let leaf = path.rsplit('/').next().unwrap_or(path);
    path.split('/').any(|n| {
        n.starts_with('.')
            || matches!(
                n,
                "__macosx" | "saves" | "savegames" | "backups" | "logs" | "userdata" | "crashdumps"
            )
    }) || matches!(
        leaf,
        "desktop.ini"
            | "thumbs.db"
            | "steam_api64.dll"
            | "steam_api.dll"
            | "steamclient64.dll"
            | "steamclient.dll"
            | "modengine2.dll"
            | "me3_mod_host.dll"
            | "winhttp.dll"
            | "dinput8.dll"
            | "version.dll"
            | "dxgi.dll"
            | "winmm.dll"
    ) || matches!(
        ext(leaf),
        "exe"
            | "com"
            | "msi"
            | "cmd"
            | "ps1"
            | "bat"
            | "vbs"
            | "hta"
            | "js"
            | "lnk"
            | "url"
            | "scr"
            | "sys"
            | "sl2"
            | "co2"
            | "bak"
            | "backup"
            | "dmp"
            | "log"
            | "pdb"
            | "zip"
            | "7z"
            | "rar"
            | "key"
            | "pem"
            | "pfx"
            | "ssh"
            | "env"
            | "doc"
            | "docx"
            | "xls"
            | "xlsx"
            | "pdf"
            | "ppt"
            | "pptx"
            | "sql"
            | "sqlite"
            | "db"
            | "vhd"
            | "iso"
    ) || leaf.starts_with("nr0000.")
        || leaf.starts_with("er0000.")
        || leaf.contains("credential")
        || leaf.contains("apikey")
        || leaf.contains("api_key")
}

pub(super) fn limit() -> AppError {
    app_error(
        "local-limit",
        "一次最多扫描 50,000 项，解压后总大小不超过 16 GB。请分批导入。",
    )
}

fn archive_error(e: impl std::fmt::Display) -> AppError {
    app_error(
        "local-archive",
        format!("无法完整读取压缩包，请检查文件，或手动解压后选择文件夹。{e}"),
    )
}

pub(super) struct Reader<'a> {
    job: &'a LocalImportJob,
    staging: &'a Path,
    entries: usize,
    bytes: u64,
    last_event: Instant,
    pub skipped: u32,
}

impl<'a> Reader<'a> {
    pub fn new(job: &'a LocalImportJob, staging: &'a Path) -> Self {
        Self {
            job,
            staging,
            entries: 0,
            bytes: 0,
            last_event: Instant::now(),
            skipped: 0,
        }
    }

    fn check(&mut self) -> Result<()> {
        if self.job.cancel.load(Ordering::Relaxed) {
            return Err(super::cancelled());
        }
        if self.last_event.elapsed() >= Duration::from_millis(250) {
            self.last_event = Instant::now();
            (self.job.notify)(AppEvent::JobProgress {
                job_id: self.job.id.clone(),
                phase: "local-scan".into(),
                completed: self.bytes,
                total: None,
                message: format!("已扫描 {} 项", self.entries),
            });
        }
        Ok(())
    }

    fn store(
        &mut self,
        src: &mut Source,
        path: &str,
        len: u64,
        folder: bool,
        reader: &mut dyn Read,
    ) -> Result<()> {
        self.check()?;
        self.entries += 1;
        if self.entries > MAX_ENTRIES || len > MAX_BYTES - self.bytes {
            return Err(limit());
        }
        if folder && matches!(path, "." | "./" | ".\\") {
            return Ok(());
        }
        let path = relative(path)?;
        if folder {
            return Ok(());
        }
        let key = path.to_lowercase();
        if !src.names.insert(key.clone()) {
            return Err(app_error(
                "local-duplicate-path",
                format!("存在重名文件「{path}」，请清理后再导入。"),
            ));
        }
        if key
            .rsplit('/')
            .next()
            .is_some_and(|n| matches!(n, "nightreign.exe" | "eldenring.exe"))
        {
            return Err(app_error(
                "local-game",
                "选中了游戏安装目录。请选择下载的模组或其中的 mods 文件夹。",
            ));
        }
        if (key.ends_with("pack.toml") || key.ends_with(".me3")) && len > MAX_LIST {
            return Err(app_error("local-manifest", "整合包清单超过 1 MB，已停止导入。"));
        }
        let temp = self.staging.join(self.entries.to_string());
        let mut out = if exclude(&key) {
            self.skipped += 1;
            None
        } else {
            Some(File::create_new(&temp).map_err(|e| io_error("无法新建临时文件", e))?)
        };
        // 7z 的固实压缩块必须顺序读完，跳过的文件也计入解压限额。
        let mut hash = Sha256::new();
        let mut count = 0u64;
        let mut buf = [0u8; 64 * 1024];
        loop {
            self.check()?;
            let n = reader
                .read(&mut buf)
                .map_err(|e| io_error("读取或校验模组文件失败", e))?;
            if n == 0 {
                break;
            }
            count += n as u64;
            if count > len {
                return Err(archive_error("文件长度异常"));
            }
            self.bytes += n as u64;
            if let Some(out) = &mut out {
                out.write_all(&buf[..n])
                    .map_err(|e| io_error("临时写入失败，请检查可用空间", e))?;
                hash.update(&buf[..n]);
            }
        }
        if count != len {
            return Err(archive_error("文件长度不符"));
        }
        if out.is_some() {
            src.files.insert(
                path,
                Stored {
                    temp,
                    bytes: count,
                    hash: hash.finalize().into(),
                },
            );
        }
        Ok(())
    }

    fn folder(&mut self, src: &mut Source, dir: &Path, prefix: &str) -> Result<()> {
        for item in fs::read_dir(dir).map_err(|e| io_error("无法打开模组文件夹", e))? {
            self.check()?;
            let path = item.map_err(|e| io_error("无法读取模组文件夹", e))?.path();
            let name = file_name(&path)?;
            let rel = relative(&format!("{prefix}{name}"))?;
            let meta = checked_metadata(&path)?;
            if meta.is_dir() {
                self.entries += 1;
                if self.entries > MAX_ENTRIES {
                    return Err(limit());
                }
                if exclude(&rel.to_lowercase()) {
                    self.skipped += 1;
                    continue;
                }
                self.folder(src, &path, &format!("{rel}/"))?;
            } else {
                self.store(src, &rel, meta.len(), false, &mut open(&path)?)?;
            }
        }
        Ok(())
    }

    fn zip(&mut self, src: &mut Source, path: &Path) -> Result<()> {
        let mut archive = ZipArchive::new(BufReader::new(open(path)?)).map_err(archive_error)?;
        if archive.len() > MAX_ENTRIES - self.entries {
            return Err(limit());
        }
        for i in 0..archive.len() {
            let mut f = archive.by_index(i).map_err(archive_error)?;
            let name = f.name().map_err(archive_error)?.into_owned();
            if f.is_symlink() || f.encrypted() {
                return Err(unsafe_name(&name));
            }
            self.store(src, &name, f.size(), f.is_dir(), &mut f)?;
        }
        Ok(())
    }

    fn seven_zip(&mut self, src: &mut Source, path: &Path) -> Result<()> {
        let mut archive =
            ArchiveReader::new(BufReader::new(open(path)?), Password::empty()).map_err(archive_error)?;
        archive.set_thread_count(1);
        if archive.archive().files.len() > MAX_ENTRIES - self.entries {
            return Err(limit());
        }
        let mut problem = None;
        let result = archive.for_each_entries(|entry, reader| {
            let attr = entry.windows_attributes();
            let read = if entry.is_anti_item() || attr & 0x400 != 0 || (attr >> 16) & 0xf000 == 0xa000 {
                Err(unsafe_name(entry.name()))
            } else {
                self.store(src, entry.name(), entry.size(), entry.is_directory(), reader)
            };
            if let Err(err) = read {
                problem = Some(err);
                return Err(sevenz_rust2::Error::Other("已停止导入".into()));
            }
            Ok(true)
        });
        if let Some(error) = problem {
            return Err(error);
        }
        result.map_err(archive_error)
    }

    pub fn read(&mut self) -> Result<Vec<Source>> {
        let mut sources = Vec::new();
        let mut loose = BTreeMap::<PathBuf, usize>::new();
        let mut seen = BTreeSet::new();
        let staging = fs::canonicalize(self.staging).map_err(|e| io_error("无法定位临时目录", e))?;
        for path in &self.job.paths {
            self.check()?;
            if !path.is_absolute() {
                return Err(unsafe_name(&path.to_string_lossy()));
            }
            let meta = checked_metadata(path).map_err(|e| {
                if !path.exists() {
                    app_error("local-origin", "找不到所选文件，请重新选择压缩包或模组文件夹。")
                } else {
                    e
                }
            })?;
            let canonical = fs::canonicalize(path).map_err(|e| io_error("找不到所选文件", e))?;
            if !seen.insert(canonical.clone()) {
                continue;
            }
            let label = file_name(path)?;
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&label)
                .to_owned();
            if meta.is_dir() {
                if path.parent().is_none() || staging.starts_with(&canonical) || canonical.starts_with(&staging)
                {
                    return Err(app_error(
                        "local-parent",
                        "请选择具体的模组文件夹，不能导入管理器的数据目录。",
                    ));
                }
                let mut src = Source::new(label.clone(), label);
                self.folder(&mut src, path, "")?;
                sources.push(src);
                continue;
            }
            if meta.len() > MAX_BYTES {
                return Err(limit());
            }
            match ext(&label).to_ascii_lowercase().as_str() {
                "zip" | "7z" => {
                    let mut src = Source::new(label.clone(), name);
                    if ext(&label).eq_ignore_ascii_case("zip") {
                        self.zip(&mut src, path)?;
                    } else {
                        self.seven_zip(&mut src, path)?;
                    }
                    sources.push(src);
                }
                "rar" | "001" => {
                    return Err(app_error(
                        "local-archive",
                        "请先把 RAR 或分卷压缩包完整解压，再点「选择文件夹」。",
                    ));
                }
                "exe" | "msi" | "bat" => {
                    return Err(app_error(
                        "local-loader",
                        "启动器不能作为模组导入。请打开整合包目录，选择里面的模组文件夹。",
                    ));
                }
                "dcx" => {
                    // 只使用已选文件。父目录能说明它在游戏内的位置时无需用户重新打包。
                    let mut rel = label.clone();
                    let mut found = None;
                    for parent in path.ancestors().skip(1).take(MAX_DEPTH - 1) {
                        let Some(part) = parent.file_name().and_then(|n| n.to_str()) else {
                            break;
                        };
                        rel = format!("{part}/{rel}");
                        if super::recognize::asset_root(&rel).is_some() {
                            found = Some((parent.parent().unwrap_or(parent).to_path_buf(), relative(&rel)?));
                            break;
                        }
                    }
                    let (base,rel)=found.ok_or_else(||app_error("local-location","无法判断 DCX 属于哪个游戏目录。请保留 parts、chr 或 map 等原始目录，再选择整个模组文件夹。"))?;
                    let index = *loose.entry(base).or_insert_with(|| {
                        sources.push(Source::new(label.clone(), name));
                        sources.len() - 1
                    });
                    self.store(&mut sources[index], &rel, meta.len(), false, &mut open(path)?)?;
                }
                "dll" | "ini" | "cfg" | "toml" | "json" | "yaml" | "yml" | "xml" | "bin" => {
                    if label.eq_ignore_ascii_case("pack.toml") {
                        return Err(app_error(
                            "local-manifest",
                            "请用「选择文件夹」导入包含 pack.toml 和模组文件的整个目录。",
                        ));
                    }
                    let parent = canonical.parent().ok_or_else(|| unsafe_name(&label))?.to_owned();
                    let index = *loose.entry(parent).or_insert_with(|| {
                        sources.push(Source::new(label.clone(), name));
                        sources.len() - 1
                    });
                    self.store(&mut sources[index], &label, meta.len(), false, &mut open(path)?)?;
                }
                _ => {
                    return Err(app_error(
                        "local-format",
                        format!(
                            "无法单独导入「{label}」。请选 ZIP、7z、DLL、regulation.bin 或保留原目录结构的模组文件夹。"
                        ),
                    ));
                }
            }
        }
        Ok(sources)
    }
}

fn open(path: &Path) -> Result<File> {
    File::open(path).map_err(|e| io_error("无法打开模组文件", e))
}

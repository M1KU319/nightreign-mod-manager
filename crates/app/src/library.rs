//! 本地 Mod 库：按内容寻址，库里每个对象是一份 Mod 目录。
//!
//! 这是宿主对库的接口。落盘的实现（把下载好的文件解成 Mod 目录、算目录哈希、
//! 去重）由“整合包与 Mod 库”那条线提供；这里只有不落盘的 [`MemoryLibrary`]，
//! 演示宿主和测试用它。其它板块只按这个接口写，不要直接读库目录。

use std::{
    collections::BTreeSet,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use nightferry_domain::BlobId;

#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error("无法写入 Mod 库：{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
}

/// 宿主眼里的 Mod 库。
///
/// - 校验和安装计划用 [`ids`](Library::ids) / [`contains`](Library::contains) 判断对象在不在；
/// - 启动用 [`path`](Library::path) 找 Mod 目录：原生 Mod 的 DLL 是 `<目录>/<entry>`，
///   资产包就是目录本身；
/// - 安装用 [`put`](Library::put) 把下载好的文件收进库。
pub trait Library: Send + Sync {
    /// 库里现有的全部对象。
    fn ids(&self) -> BTreeSet<BlobId>;

    fn contains(&self, id: &BlobId) -> bool {
        self.ids().contains(id)
    }

    /// 对象在磁盘上的目录。
    fn path(&self, id: &BlobId) -> PathBuf;

    /// 收下一份下载好的文件（哈希已经核对过）。库里已有时什么也不做。
    fn put(&self, id: &BlobId, downloaded: &Path) -> Result<(), LibraryError>;
}

/// 不落盘的库：只记着有哪些对象，路径按约定算出来。
#[derive(Debug, Clone)]
pub struct MemoryLibrary {
    ids: BTreeSet<BlobId>,
    root: PathBuf,
}

impl MemoryLibrary {
    pub fn new(ids: BTreeSet<BlobId>, root: PathBuf) -> Self {
        Self { ids, root }
    }
}

impl Library for MemoryLibrary {
    fn ids(&self) -> BTreeSet<BlobId> {
        self.ids.clone()
    }

    fn path(&self, id: &BlobId) -> PathBuf {
        self.root.join(id.relative_path())
    }

    fn put(&self, _id: &BlobId, _downloaded: &Path) -> Result<(), LibraryError> {
        Err(LibraryError::Other("内存库不落盘，收不了文件".to_owned()))
    }
}

/// 落盘的库。根目录是 `<数据目录>/library`，对象目录是 `root.join(id.relative_path())`，
/// 和 [`MemoryLibrary`] 的层级一致。
///
/// # 对象目录的约定
///
/// 契约里的 sha256 是**下载文件**的哈希，而 [`Library::path`] 把对象当 Mod 目录用
/// （原生 Mod 的 DLL 是 `<目录>/<entry>`，资产包就是目录本身）。两头这样对上：
///
/// ```text
/// <root>/sha256/<前两位>/<后两位>/<完整 sha256>/
///   payload   下载到的原始文件，一个字节不改
///   mod/      解出来的 Mod 根目录；[`Library::path`] 返回的就是它
/// ```
///
/// [`Library::put`] 的规则（不猜下载来源，只看文件名和内容）：
///
/// - 下载文件名以 `.zip` 结尾（不区分大小写），或内容以 ZIP 魔数开头时，按 zip 解包：
///   条目按包内相对路径解到 `mod/` 下，**不剥掉顶层目录**；包含 `..`、绝对路径或盘符的
///   条目直接拒绝，不会写到对象目录外面。
/// - 否则按单个文件处理：原样拷进 `mod/`，文件名沿用下载文件的名字。
/// - 原始下载文件始终保存在对象目录的 `payload` 里，方便以后重新解包或核对。
/// - 先在对象目录旁边的临时目录里拼好再改名，失败会清掉临时目录；对象目录已经完整
///   （有 `mod/` 子目录）时什么也不做。
///
/// [`ids`](Library::ids) 扫的就是这些对象目录：只认层级和哈希对得上、并且已经有 `mod/` 的目录。
#[derive(Debug, Clone)]
pub struct DiskLibrary {
    root: PathBuf,
}

impl DiskLibrary {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// 库的根目录（`<数据目录>/library`）。
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 对象目录：`root.join(id.relative_path())`，里面放 `payload` 和 `mod/`。
    pub fn object_dir(&self, id: &BlobId) -> PathBuf {
        self.root.join(id.relative_path())
    }

    fn mod_dir(&self, id: &BlobId) -> PathBuf {
        self.object_dir(id).join("mod")
    }
}

impl Library for DiskLibrary {
    fn ids(&self) -> BTreeSet<BlobId> {
        let mut ids = BTreeSet::new();
        let Ok(first_level) = fs::read_dir(self.root.join("sha256")) else {
            return ids;
        };
        for first in first_level.flatten() {
            let Some(first_name) = first.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Ok(second_level) = fs::read_dir(first.path()) else {
                continue;
            };
            for second in second_level.flatten() {
                let Some(second_name) = second.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                let Ok(objects) = fs::read_dir(second.path()) else {
                    continue;
                };
                for object in objects.flatten() {
                    let path = object.path();
                    if !path.is_dir() || !path.join("mod").is_dir() {
                        continue;
                    }
                    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                        continue;
                    };
                    let Ok(id) = BlobId::parse(name) else {
                        continue;
                    };
                    // 只认层级和哈希对得上的目录，别的目录不算对象。
                    if first_name != id.as_str()[..2] || second_name != id.as_str()[62..] {
                        continue;
                    }
                    ids.insert(id);
                }
            }
        }
        ids
    }

    fn path(&self, id: &BlobId) -> PathBuf {
        self.mod_dir(id)
    }

    fn put(&self, id: &BlobId, downloaded: &Path) -> Result<(), LibraryError> {
        let dir = self.object_dir(id);
        if dir.join("mod").is_dir() {
            return Ok(());
        }
        let metadata = fs::metadata(downloaded)?;
        if !metadata.is_file() {
            return Err(LibraryError::Other(format!("下载结果不是文件：{}", downloaded.display())));
        }
        let file_name = downloaded
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| LibraryError::Other(format!("下载文件没有可用的文件名：{}", downloaded.display())))?
            .to_owned();

        let parent = dir
            .parent()
            .ok_or_else(|| LibraryError::Other(format!("对象目录没有上级目录：{}", dir.display())))?
            .to_path_buf();
        fs::create_dir_all(&parent)?;
        let counter = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
        let staging = parent.join(format!(".staging-{}-{}-{counter}", id.as_str(), std::process::id()));
        if staging.exists() {
            fs::remove_dir_all(&staging)?;
        }
        if let Err(error) = build_object(&staging, downloaded, &file_name) {
            let _ = fs::remove_dir_all(&staging);
            return Err(error);
        }

        // 半成品的旧对象目录（没有 mod/）不直接信任，删掉重建；完整的上面已经返回。
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        if let Err(error) = fs::rename(&staging, &dir) {
            let _ = fs::remove_dir_all(&staging);
            // 并发写入时另一个线程可能已经把完整的对象放好了。
            if dir.join("mod").is_dir() {
                return Ok(());
            }
            return Err(error.into());
        }
        Ok(())
    }
}

static STAGING_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 在临时目录里拼出一个完整的对象：`payload` 加解出来的 `mod/`。
fn build_object(staging: &Path, downloaded: &Path, file_name: &str) -> Result<(), LibraryError> {
    fs::create_dir_all(staging)?;
    let payload = staging.join("payload");
    fs::copy(downloaded, &payload)?;
    let mod_dir = staging.join("mod");
    fs::create_dir_all(&mod_dir)?;
    if is_zip(file_name, &payload)? {
        extract_zip(&payload, &mod_dir)?;
    } else {
        fs::copy(&payload, mod_dir.join(file_name))?;
    }
    Ok(())
}

/// 是不是 zip：先看扩展名，再看魔数（本地文件头、空归档、分卷）。
fn is_zip(file_name: &str, payload: &Path) -> Result<bool, LibraryError> {
    if file_name.to_ascii_lowercase().ends_with(".zip") {
        return Ok(true);
    }
    let mut head = [0u8; 4];
    let read = fs::File::open(payload)?.read(&mut head)?;
    Ok(read == 4
        && matches!(
            head,
            [0x50, 0x4b, 0x03, 0x04] | [0x50, 0x4b, 0x05, 0x06] | [0x50, 0x4b, 0x07, 0x08]
        ))
}

fn extract_zip(payload: &Path, destination: &Path) -> Result<(), LibraryError> {
    let file = fs::File::open(payload)?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|error| LibraryError::Other(format!("zip 打不开：{error}")))?;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| LibraryError::Other(format!("zip 第 {} 个条目读不出来：{error}", index + 1)))?;
        let relative = entry
            .enclosed_name()
            .map(|path| path.to_path_buf())
            .ok_or_else(|| LibraryError::Other(format!("zip 里有越界路径：{:?}", entry.name())))?;
        if relative.is_absolute()
            || relative
                .components()
                .any(|part| !matches!(part, std::path::Component::Normal(_)))
        {
            return Err(LibraryError::Other(format!("zip 里有越界路径：{:?}", entry.name())));
        }
        let target = destination.join(&relative);
        if entry.is_dir() {
            fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = fs::File::create(&target)?;
        io::copy(&mut entry, &mut out)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("nightferry-library-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("临时目录");
        root
    }

    fn zip_archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in entries {
            writer.start_file(*name, options).expect("写 zip 条目");
            writer.write_all(bytes).expect("写 zip 内容");
        }
        writer.finish().expect("完成 zip").into_inner()
    }

    fn write_download(root: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let path = root.join(name);
        fs::write(&path, bytes).expect("写下载文件");
        path
    }

    #[test]
    fn disk_put_stores_payload_and_single_file_under_mod() {
        let root = temp_root("single");
        let library = DiskLibrary::new(root.join("library"));
        let bytes = b"dll-bytes";
        let id = BlobId::from_bytes(bytes);
        let download = write_download(&root, "nrsc.dll", bytes);
        library.put(&id, &download).expect("收下文件");

        assert!(library.contains(&id));
        assert_eq!(library.ids(), BTreeSet::from([id.clone()]));
        let object = library.object_dir(&id);
        assert_eq!(object, root.join("library").join(id.relative_path()));
        assert_eq!(library.path(&id), object.join("mod"));
        assert_eq!(fs::read(object.join("payload")).expect("payload"), bytes);
        assert_eq!(fs::read(library.path(&id).join("nrsc.dll")).expect("dll"), bytes);

        // 库里已有时什么也不做：换一份下载文件再放一次不会覆盖。
        let another = write_download(&root, "nrsc.dll", b"another");
        library.put(&id, &another).expect("重复收下");
        assert_eq!(fs::read(library.path(&id).join("nrsc.dll")).expect("dll"), bytes);
    }

    #[test]
    fn disk_put_extracts_zip_into_mod_without_stripping_top_level() {
        let root = temp_root("zip");
        let library = DiskLibrary::new(root.join("library"));
        let bytes = zip_archive(&[
            ("nrsc.dll", b"dll"),
            ("config/nrsc_settings.ini", b"player_count = 3\n"),
        ]);
        let id = BlobId::from_bytes(&bytes);
        // 故意不用 .zip 扩展名：靠 ZIP 魔数识别。
        let download = write_download(&root, "download.bin", &bytes);
        library.put(&id, &download).expect("收下 zip");

        let object = library.object_dir(&id);
        assert_eq!(fs::read(object.join("payload")).expect("payload"), bytes);
        let mod_dir = library.path(&id);
        assert_eq!(fs::read(mod_dir.join("nrsc.dll")).expect("dll"), b"dll");
        assert_eq!(
            fs::read(mod_dir.join("config").join("nrsc_settings.ini")).expect("配置"),
            b"player_count = 3\n"
        );
        assert!(!mod_dir.join("download.bin").exists());
    }

    #[test]
    fn disk_put_recognizes_zip_by_extension_too() {
        let root = temp_root("zip-ext");
        let library = DiskLibrary::new(root.join("library"));
        let bytes = zip_archive(&[("mods/patch/data.bin", b"data")]);
        let id = BlobId::from_bytes(&bytes);
        let download = write_download(&root, "PATCH.ZIP", &bytes);
        library.put(&id, &download).expect("收下 zip");

        let mod_dir = library.path(&id);
        assert_eq!(fs::read(mod_dir.join("mods").join("patch").join("data.bin")).expect("data"), b"data");
    }

    #[test]
    fn disk_ids_scans_only_complete_object_directories() {
        let root = temp_root("ids");
        let library = DiskLibrary::new(root.join("library"));
        let first = BlobId::from_bytes(b"one");
        let second = BlobId::from_bytes(b"two");
        library
            .put(&first, &write_download(&root, "one.dll", b"one"))
            .expect("第一个");
        library
            .put(&second, &write_download(&root, "two.zip", &zip_archive(&[("a.txt", b"a")])))
            .expect("第二个");

        // 残缺的对象目录（没有 mod/）不算在库里。
        fs::create_dir_all(library.object_dir(&BlobId::from_bytes(b"half"))).expect("残缺目录");
        // 随便塞一个非哈希目录和散落文件。
        let junk = root.join("library").join("sha256").join("aa").join("bb");
        fs::create_dir_all(junk.join("not-a-hash").join("mod")).expect("杂项目录");
        fs::write(junk.join("stray.txt"), b"x").expect("杂项文件");

        assert_eq!(library.ids(), BTreeSet::from([first, second]));
    }

    #[test]
    fn disk_put_rejects_zip_entries_that_escape_mod() {
        let root = temp_root("traversal");
        let library = DiskLibrary::new(root.join("library"));
        let bytes = zip_archive(&[("../escape.txt", b"nope")]);
        let id = BlobId::from_bytes(&bytes);
        let download = write_download(&root, "evil.zip", &bytes);
        let error = library.put(&id, &download).expect_err("越界条目应当被拒绝");
        assert!(error.to_string().contains("越界"), "{error}");
        assert!(library.ids().is_empty());
        assert!(!library.object_dir(&id).exists());
    }
}

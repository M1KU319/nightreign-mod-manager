//! 优先遵循整合包声明。没有清单时，按游戏资源的相对位置与 DLL 入口分组。
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    sync::atomic::Ordering,
};

use nightferry_domain::{ModEntry, ModKind, PackManifest, PackMeta, SourceKind};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::{
    LocalImportJob, Result, app_error, io_error,
    source::{Source, Stored, ext, relative},
};

pub(super) const MAX_MODS: usize = 256;
type Files<'a> = BTreeMap<String, &'a Stored>;

pub(super) struct Candidate {
    pub entry: ModEntry,
    pub origin: String,
    pub files: BTreeMap<String, (u64, [u8; 32])>,
    pub bytes: u64,
}

#[derive(Default)]
pub(super) struct Found {
    pub items: Vec<Candidate>,
    pub meta: Option<PackMeta>,
    pub name: String,
    pub warnings: Vec<String>,
}

fn clean_name(name: &str) -> String {
    let name = name.trim().chars().take(80).collect::<String>();
    if name.is_empty() {
        "本地模组".into()
    } else {
        name
    }
}

fn stem(path: &str) -> &str {
    let leaf = path.rsplit('/').next().unwrap_or(path);
    leaf.rsplit_once('.').map_or(leaf, |(name, _)| name)
}

fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn join(root: &str, path: &str) -> String {
    if root.is_empty() {
        path.to_owned()
    } else {
        format!("{root}/{path}")
    }
}

fn subpath<'a>(root: &str, file: &'a str) -> Option<&'a str> {
    if root.is_empty() {
        Some(file)
    } else {
        file.strip_prefix(root)?.strip_prefix('/')
    }
}

fn is_dll(file: &str) -> bool {
    ext(file).eq_ignore_ascii_case("dll")
}

fn config(path: &str) -> bool {
    matches!(
        ext(path).to_ascii_lowercase().as_str(),
        "ini" | "cfg" | "toml" | "json" | "yaml" | "yml" | "xml" | "config" | "txt"
    )
}

pub(super) fn asset_root(file: &str) -> Option<&str> {
    let (folder, leaf) = split(file);
    if leaf.eq_ignore_ascii_case("regulation.bin") {
        return Some(folder);
    }
    let mut offset = 0usize;
    for segment in folder.split('/') {
        if matches!(
            segment.to_ascii_lowercase().as_str(),
            "action"
                | "asset"
                | "chr"
                | "cutscene"
                | "event"
                | "facegen"
                | "font"
                | "map"
                | "menu"
                | "movie"
                | "msg"
                | "obj"
                | "other"
                | "param"
                | "parts"
                | "script"
                | "sfx"
                | "shader"
                | "sound"
                | "material"
                | "sd"
                | "talk"
        ) {
            return Some(&file[..offset.saturating_sub(1)]);
        }
        offset += segment.len() + 1;
    }
    None
}

fn asset_name(src: &Source, root: &str) -> String {
    let preferred = root.rsplit('/').find(|s| {
        !matches!(
            s.to_ascii_lowercase().as_str(),
            "" | "mod" | "mods" | "game" | "content" | "data" | "eldenringnightreign"
        )
    });
    // 更新压缩包时，文件名常从 Name v1.0.zip 变成 Name v1.1.zip。
    let name = preferred.unwrap_or(&src.name);
    for (i, _) in name.match_indices([' ', '_', '-']) {
        let v = name[i + 1..].trim_start().trim_start_matches(['v', 'V']);
        if !v.is_empty()
            && v.starts_with(|c: char| c.is_ascii_digit())
            && v.chars().all(|c| c.is_ascii_digit() || c == '.')
            && i > 0
        {
            return clean_name(name[..i].trim_end_matches([' ', '_', '-']));
        }
    }
    clean_name(name)
}

fn generated(name: String, entry: Option<String>) -> ModEntry {
    ModEntry {
        name,
        source: SourceKind::Bundled,
        kind: if entry.is_some() {
            ModKind::Native
        } else {
            ModKind::Package
        },
        enabled: true,
        version: None,
        sha256: None,
        domain: None,
        mod_id: None,
        file_id: None,
        path: None,
        entry,
    }
}

fn read_text(source: &Source, file: &str) -> Result<String> {
    let text = fs::read_to_string(&source.files[file].temp).map_err(|e| io_error("无法读取整合包清单", e))?;
    Ok(text.trim_start_matches('\u{feff}').to_owned())
}

#[derive(Deserialize)]
struct Profile {
    #[serde(rename = "profileVersion")]
    version: String,
    #[serde(default)]
    supports: Vec<Support>,
    #[serde(default, alias = "native")]
    natives: Vec<ProfileMod>,
    #[serde(default, alias = "package")]
    packages: Vec<ProfileMod>,
}
#[derive(Deserialize)]
struct Support {
    game: String,
}
#[derive(Deserialize)]
struct ProfileMod {
    path: String,
    id: Option<String>,
    enabled: Option<bool>,
}

struct Collector<'a> {
    out: &'a Path,
    job: &'a LocalImportJob,
    found: Found,
    hashes: BTreeSet<(bool, String)>,
    names: BTreeSet<String>,
    file_count: usize,
    output_bytes: u64,
    linked: BTreeSet<std::path::PathBuf>,
}

impl Collector<'_> {
    fn add(&mut self, mut entry: ModEntry, origin: String, files: Files<'_>) -> Result<()> {
        if self.job.cancel.load(Ordering::Relaxed) {
            return Err(super::cancelled());
        }
        if files.is_empty()
            || entry
                .entry
                .as_ref()
                .is_some_and(|dll| !is_dll(dll) || !files.contains_key(dll))
        {
            return Err(app_error(
                "local-missing",
                format!(
                    "「{}」缺少{}。请检查模组目录。",
                    entry.name,
                    entry.entry.as_deref().unwrap_or("资源文件")
                ),
            ));
        }
        if self.found.items.len() >= MAX_MODS || self.file_count + files.len() > 100_000 {
            return Err(app_error(
                "local-limit",
                "一次最多导入 256 个模组、100,000 份文件。请分批选择。",
            ));
        }
        let mut hash = Sha256::new();
        let mut bytes = 0;
        let mut keys = BTreeSet::new();
        for (file, stored) in &files {
            if !keys.insert(file.to_lowercase())
                || stored.bytes == 0 && (is_dll(file) || file.eq_ignore_ascii_case("regulation.bin"))
            {
                return Err(app_error(
                    "local-file",
                    format!("文件为空或重名「{file}」。请重新检查模组。"),
                ));
            }
            hash.update(file.to_lowercase().as_bytes());
            hash.update([0]);
            hash.update(stored.hash);
            bytes += stored.bytes;
        }
        let digest: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if !self
            .hashes
            .insert((entry.kind == ModKind::Native, digest.clone()))
        {
            self.found
                .warnings
                .push(format!("「{}」在本批中重复，只保留一份。", entry.name));
            return Ok(());
        }
        self.output_bytes += bytes;
        if self.output_bytes > super::source::MAX_BYTES {
            return Err(super::source::limit());
        }
        entry.sha256 = Some(digest);
        entry.name = clean_name(&entry.name);
        if !self.names.insert(entry.name.to_lowercase()) {
            let base: String = entry.name.chars().take(70).collect();
            let mut i = 2;
            loop {
                entry.name = format!("{base} ({i})");
                if self.names.insert(entry.name.to_lowercase()) {
                    break;
                }
                i += 1;
            }
        }
        // 先在同卷的临时目录组好每个条目。只链接已经复制的临时文件，不链接用户原件。
        let slot = self.out.join(self.found.items.len().to_string());
        for (name, stored) in &files {
            if self.job.cancel.load(Ordering::Relaxed) {
                return Err(super::cancelled());
            }
            let dest = slot.join(name);
            fs::create_dir_all(dest.parent().expect("槽位有父目录"))
                .map_err(|e| io_error("无法创建模组目录", e))?;
            // 不同模组即便共用同一个配置样本，安装后也必须能分别修改。
            if !self.linked.insert(stored.temp.clone()) || fs::hard_link(&stored.temp, &dest).is_err() {
                let mut out = fs::File::create_new(&dest).map_err(|e| io_error("无法整理模组文件", e))?;
                let mut input = fs::File::open(&stored.temp).map_err(|e| io_error("无法读取临时文件", e))?;
                std::io::copy(&mut input, &mut out).map_err(|e| io_error("无法复制模组文件", e))?;
            }
        }
        self.file_count += files.len();
        self.found.items.push(Candidate {
            entry,
            origin,
            bytes,
            files: files
                .into_iter()
                .map(|(name, f)| (name, (f.bytes, f.hash)))
                .collect(),
        });
        Ok(())
    }

    fn declared(
        &mut self,
        src: &Source,
        root: &str,
        mut entry: ModEntry,
        cfg: &[(String, String)],
    ) -> Result<()> {
        let mut files = Files::new();
        if let Some(dll) = &entry.entry {
            relative(dll)?;
            if !is_dll(dll) || dll.contains(['/', '\\']) {
                return Err(app_error("local-entry", "原生模组的入口必须是 DLL 文件名。"));
            }
        }
        for (file, stored) in &src.files {
            let Some(tail) = subpath(root, file) else { continue };
            if tail.eq_ignore_ascii_case("pack.toml") || ext(tail).eq_ignore_ascii_case("me3") {
                continue;
            }
            if is_dll(tail) {
                if entry
                    .entry
                    .as_ref()
                    .is_some_and(|dll| dll.eq_ignore_ascii_case(tail))
                {
                    entry.entry = Some(tail.to_owned());
                } else {
                    continue;
                }
            } else if entry.kind == ModKind::Native && !(config(tail) || support_file(tail)) {
                continue;
            }
            files.insert(tail.to_owned(), stored);
        }
        for (file, target) in cfg {
            if !config(target) || target.contains(['/', '\\']) {
                return Err(app_error("local-config", "随包配置只能写入模组内的配置文件。"));
            }
            let stored = src
                .files
                .get(file)
                .ok_or_else(|| app_error("local-config", format!("缺少配置文件 {file}")))?;
            files.insert(relative(target)?, stored);
        }
        self.add(entry, join(&src.label, root), files)
    }

    fn manifest(&mut self, src: &Source, path: &str) -> Result<()> {
        let manifest = PackManifest::from_toml(&read_text(src, path)?)
            .map_err(|e| app_error("local-manifest", format!("pack.toml 无法解析。{e}")))?;
        if manifest.mods.is_empty() || manifest.mods.len() > MAX_MODS {
            return Err(app_error("local-manifest", "清单需包含 1 至 256 个模组。"));
        }
        if manifest.mods.iter().any(|m| m.source != SourceKind::Bundled) {
            return Err(app_error(
                "local-nexus",
                "这份清单引用了 Nexus 下载文件。请用「分享与安装」核对来源，或单独选择已解压的模组文件夹。",
            ));
        }
        let base = split(path).0;
        self.found.name = manifest.pack.name.clone();
        self.found.meta = Some(manifest.pack);
        for entry in manifest.mods {
            let root = join(base, &relative(entry.path.as_deref().unwrap_or_default())?);
            let mut cfg = Vec::new();
            for c in manifest
                .config
                .iter()
                .filter(|c| c.for_mod.trim().eq_ignore_ascii_case(entry.name.trim()))
            {
                cfg.push((join(base, &relative(&c.file)?), c.target.clone()));
            }
            self.declared(src, &root, entry, &cfg)?;
        }
        Ok(())
    }

    fn profile(&mut self, src: &Source, path: &str) -> Result<()> {
        let profile: Profile = toml::from_str(&read_text(src, path)?)
            .map_err(|_| app_error("local-profile", "无法读取 me3 配置，请选择其中的模组文件夹。"))?;
        if profile.version != "v1"
            || !profile
                .supports
                .iter()
                .any(|s| s.game.eq_ignore_ascii_case("nightreign"))
        {
            return Err(app_error(
                "local-profile",
                "只识别声明支持 Nightreign 的 me3 v1 配置。",
            ));
        }
        let base = split(path).0;
        for (entries, is_native) in [(profile.natives, true), (profile.packages, false)] {
            for item in entries {
                let path = item.path.replace('\\', "/");
                let path = relative(path.strip_prefix("./").unwrap_or(&path)).map_err(|_| {
                    app_error(
                        "local-profile",
                        "me3 配置只能指向包内相对路径。也可以直接选择模组文件夹。",
                    )
                })?;
                let (root, dll) = if is_native {
                    let (folder, file) = split(&path);
                    (folder, Some(file.to_owned()))
                } else {
                    (path.as_str(), None)
                };
                let mut entry = generated(item.id.unwrap_or_else(|| stem(&path).into()), dll);
                entry.enabled = item.enabled.unwrap_or(true);
                self.declared(src, &join(base, root), entry, &[])?;
            }
        }
        self.found
            .warnings
            .push("已读取 me3 的模组列表。启动参数、联机和存档设置仍由管理器控制。".into());
        Ok(())
    }

    fn raw(&mut self, src: &Source) -> Result<()> {
        let mut assets = BTreeMap::<&str, Files>::new();
        let mut dlls = Vec::new();
        let prefix = if matches!(
            src.name.to_ascii_lowercase().as_str(),
            "parts"
                | "chr"
                | "map"
                | "msg"
                | "event"
                | "menu"
                | "param"
                | "asset"
                | "sfx"
                | "action"
                | "script"
                | "sound"
                | "sd"
        ) {
            Some(&src.name)
        } else {
            None
        };
        for (path, file) in &src.files {
            if is_dll(path) {
                dlls.push(path);
                continue;
            }
            if let Some(root) = asset_root(path) {
                assets
                    .entry(root)
                    .or_default()
                    .insert(subpath(root, path).unwrap().into(), file);
            } else if let Some(prefix) = prefix {
                assets.entry("").or_default().insert(join(prefix, path), file);
            }
        }
        if dlls.len() + assets.len() > MAX_MODS {
            return Err(app_error(
                "local-limit",
                "检测到超过 256 个入口。请选择具体的模组目录。",
            ));
        }
        for path in &dlls {
            let (root, dll) = split(path);
            let mut files = Files::new();
            files.insert(dll.to_owned(), &src.files[*path]);
            for (file, stored) in &src.files {
                let Some(tail) = subpath(root, file) else {
                    continue;
                };
                if !(config(tail) || support_file(tail)) || asset_root(tail).is_some() {
                    continue;
                }
                // 同一目录有多个入口时，按同名文件及子目录分配配置，防止带上其他模组的设置。
                if dlls.len() > 1
                    && dlls.iter().any(|p| {
                        p != path
                            && split(p).0 == root
                            && (stem(tail).eq_ignore_ascii_case(stem(p))
                                || tail
                                    .split('/')
                                    .next()
                                    .is_some_and(|s| s.eq_ignore_ascii_case(stem(p))))
                    })
                {
                    continue;
                }
                files.insert(tail.to_owned(), stored);
            }
            let origin = if is_dll(&src.label) {
                path.to_string()
            } else {
                join(&src.label, path)
            };
            self.add(
                generated(stem(dll).to_owned(), Some(dll.to_owned())),
                origin,
                files,
            )?;
        }
        for (root, files) in assets {
            let name = asset_name(src, root);
            self.add(generated(name, None), join(&src.label, root), files)?;
        }
        if dlls.len() > 1 {
            self.found.warnings.push(format!(
                "「{}」包含多个 DLL。请按作者说明勾选入口，依赖库不应单独启动。",
                src.label
            ));
        }
        Ok(())
    }
}

fn support_file(path: &str) -> bool {
    matches!(
        ext(path).to_ascii_lowercase().as_str(),
        "png" | "dds" | "jpg" | "ttf" | "otf" | "wav" | "csv" | "dat" | "lng" | "bmp"
    )
}

pub(super) fn find(job: &LocalImportJob, sources: &[Source], out: &Path) -> Result<Found> {
    let mut c = Collector {
        job,
        out,
        found: Found::default(),
        hashes: BTreeSet::new(),
        names: BTreeSet::new(),
        file_count: 0,
        output_bytes: 0,
        linked: BTreeSet::new(),
    };
    for src in sources {
        let before = c.found.items.len();
        let manifests = src
            .files
            .keys()
            .filter(|f| split(f).1.eq_ignore_ascii_case("pack.toml"))
            .collect::<Vec<_>>();
        let profiles = src
            .files
            .keys()
            .filter(|f| ext(f).eq_ignore_ascii_case("me3"))
            .collect::<Vec<_>>();
        if manifests.len() > 1 || !manifests.is_empty() && sources.len() > 1 {
            return Err(app_error(
                "local-many-packs",
                "请一次选择一个带 pack.toml 的整合包。散装模组可以多选。",
            ));
        }
        if let Some(path) = manifests.first() {
            c.manifest(src, path)?;
        } else if profiles.len() == 1 {
            c.profile(src, profiles[0])?;
        } else {
            if profiles.len() > 1 {
                return Err(app_error(
                    "local-many-profiles",
                    "检测到多个 me3 配置。请选择其中一套的模组目录。",
                ));
            }
            c.raw(src)?;
        }
        if c.found.items.len() == before && !src.files.is_empty() {
            c.found
                .warnings
                .push(format!("「{}」没有可新增的模组。", src.label));
        }
    }
    if c.found.items.is_empty() {
        return Err(app_error(
            "local-empty",
            "没有找到可加载的模组。请选择含 DLL、regulation.bin 或 parts、chr、map 等资源目录的文件夹或压缩包。",
        ));
    }
    if c.found.name.is_empty() {
        c.found.name = if sources.len() == 1
            && c.found.items.len() == 1
            && (sources[0].label != sources[0].name || sources[0].name.eq_ignore_ascii_case("mod"))
        {
            c.found.items[0].entry.name.clone()
        } else if sources.len() == 1 {
            clean_name(&sources[0].name)
        } else {
            "我的整合包".into()
        };
    }
    Ok(c.found)
}

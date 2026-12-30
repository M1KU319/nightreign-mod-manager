//! 整合包：详情、启停与排序。库里在不在、能不能出发，都按 `verify_pack` 的结果说。

use nightferry_contract::{
    AppError, ModKind, ModRow, ModSourceKind, ModState, MoveModRequest, PackDetail, PackSummary, SetModEnabledRequest,
};
use std::{fs, path::Path};

use nightferry_domain::{
    verify_pack, Issue as DomainIssue, ModEntry, ModKind as DomainModKind, PackManifest, SaveName, SourceKind,
    SaveProblem, Severity, VerifyInput,
};

use super::{app_error, io_error, map_issue, map_readiness, Host, PackState, Probe};

impl Host {
    /// 一个整合包的详情：摘要加上按加载顺序排列的 Mod 行。
    pub fn pack_detail(&self, pack_id: &str) -> Result<PackDetail, AppError> {
        let pack = self.pack(pack_id)?;
        let probe = self.probe();
        let (summary, _) = self.summarize(pack, &probe);
        let mods = pack
            .manifest
            .mods
            .iter()
            .enumerate()
            .map(|(index, entry)| self.mod_row(pack_id, index, entry))
            .collect();
        Ok(PackDetail { summary, mods })
    }

    /// 启用或停用一个 Mod。数组顺序不变，所以只影响出发前校验。
    /// 落盘的宿主（[`Host::open`]）改完立刻把清单写回 `packs/<id>/pack.toml`。
    pub fn set_mod_enabled(&mut self, request: &SetModEnabledRequest) -> Result<PackDetail, AppError> {
        let mut manifest = self.pack(&request.pack_id)?.manifest.clone();
        let entry = manifest
            .mods
            .get_mut(request.index as usize)
            .ok_or_else(|| mod_not_found(&request.pack_id, request.index))?;
        entry.enabled = request.enabled;
        self.save_changes(&request.pack_id, manifest)
    }

    /// 调整加载顺序：把第 `from` 个 Mod 挪到第 `to` 个位置。
    /// 落盘的宿主（[`Host::open`]）改完立刻把清单写回 `packs/<id>/pack.toml`。
    pub fn move_mod(&mut self, request: &MoveModRequest) -> Result<PackDetail, AppError> {
        let mut manifest = self.pack(&request.pack_id)?.manifest.clone();
        let len = manifest.mods.len() as u32;
        if request.from >= len {
            return Err(mod_not_found(&request.pack_id, request.from));
        }
        if request.to >= len {
            return Err(mod_not_found(&request.pack_id, request.to));
        }
        let entry = manifest.mods.remove(request.from as usize);
        manifest.mods.insert(request.to as usize, entry);
        self.save_changes(&request.pack_id, manifest)
    }

    // 先写完整文件。磁盘写入失败时保留内存里的旧版本。
    fn save_changes(&mut self, pack_id: &str, manifest: PackManifest) -> Result<PackDetail, AppError> {
        if let Some(root) = &self.packs_dir {
            write_pack_manifest(root, &manifest)?;
        }
        self.pack_mut(pack_id)?.manifest = manifest;
        self.pack_detail(pack_id)
    }

    /// 整合包清单的只读预览：`pack.toml` 的规范写法，字段顺序与后端结构体一致。
    pub fn pack_manifest_toml(&self, pack_id: &str) -> Result<String, AppError> {
        let pack = self.pack(pack_id)?;
        pack.manifest
            .to_toml()
            .map_err(|error| app_error("pack-manifest-write", format!("无法生成整合包清单：{error}")))
    }


    /// 新建存档副本。
    ///
    /// 底本是原版存档时只取名（并按需绑定），文件由 me3 首次启动时从原版存档复制；
    /// 绑定的存档（没有绑定时为 `None`）。
    pub(crate) fn set_bound_save(&mut self, pack_id: &str, save: Option<SaveName>) -> Result<(), AppError> {
        let id = self.pack(pack_id)?.manifest.pack.id.as_str().to_owned();
        match save {
            Some(save) => {
                self.save_data_mut()?.bindings.insert(id, save.as_str().to_owned());
            }
            None => {
                self.save_data_mut()?.bindings.remove(&id);
            }
        }
        self.persist();
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn manifest_mut(&mut self, pack_id: &str) -> &mut nightferry_domain::PackManifest {
        &mut self.pack_mut(pack_id).expect("整合包").manifest
    }
    pub(super) fn pack(&self, pack_id: &str) -> Result<&PackState, AppError> {
        self.packs
            .iter()
            .find(|pack| pack.manifest.pack.id.as_str() == pack_id)
            .ok_or_else(|| pack_not_found(pack_id))
    }
    pub(super) fn pack_mut(&mut self, pack_id: &str) -> Result<&mut PackState, AppError> {
        self.packs
            .iter_mut()
            .find(|pack| pack.manifest.pack.id.as_str() == pack_id)
            .ok_or_else(|| pack_not_found(pack_id))
    }
    pub(super) fn bound_save(&self, pack_id: &str) -> Option<SaveName> {
        self.save_data()
            .bindings
            .get(pack_id)
            .and_then(|save| SaveName::parse(save).ok())
    }
    pub(super) fn save_problem(&self, probe: &Probe, bound: Option<&SaveName>) -> Option<SaveProblem> {
        let Some(dir) = &probe.save_dir else { return Some(SaveProblem::NoAccount) };
        let info = &probe.environment.save_discovery;
        if info.accounts.len() > 1 && info.active_steam_id.is_none() {
            return Some(SaveProblem::LoginRequired);
        }
        let name = bound?.as_str();
        let exists = dir.join(name).is_file() || (self.save_data().pending.contains_key(name)
            && dir.join(nightferry_domain::VANILLA_SAVE).is_file());
        (!exists).then_some(SaveProblem::MissingFile)
    }
    /// 先核对清单，再检查仅在本机启动时附加的内置统计模组。
    pub(super) fn summarize(&self, pack: &PackState, probe: &Probe) -> (PackSummary, Vec<DomainIssue>) {
        let bound_save = probe.save_dir.as_ref().and_then(|_| self.bound_save(pack.manifest.pack.id.as_str()));
        let ids = self.library.ids();
        let input = VerifyInput {
            game_installed: probe.environment.game.installed,
            game_version: probe.game_version.as_deref(),
            me3_installed: probe.environment.me3.installed,
            me3_bundled: probe.environment.me3.bundled,
            me3_version: probe.me3_version.as_deref(),
            library: &ids,
            bound_save: bound_save.as_ref(),
            save_problem: self.save_problem(probe, bound_save.as_ref()),
            game_running: self.game_running(probe),
        };
        let (mut readiness, mut issues) = verify_installed(&pack.manifest, &input, self.library.as_ref(), self.packs_dir.as_deref());
        self.local_issues(pack, &mut issues);
        if readiness == nightferry_domain::Readiness::Ready && issues.iter().any(|i| i.severity == Severity::Warning) {
            readiness = nightferry_domain::Readiness::Attention;
        }
        if self.use_builtin_meter(pack) {
            issues.retain(|issue| issue.code != "no-mods");
            if self.meter_resources.is_none() {
                readiness = nightferry_domain::Readiness::Blocked;
                issues.push(DomainIssue {
                    code: "meter-missing", severity: Severity::Blocker, subject: None,
                    message: "内置统计模组不完整，请修复安装或在战绩页关闭内置统计。".into(), hint: None,
                });
            } else if readiness == nightferry_domain::Readiness::Attention && issues.iter().all(|issue| issue.severity == Severity::Note) {
                readiness = nightferry_domain::Readiness::Ready;
            }
        }
        let summary = PackSummary {
            id: pack.manifest.pack.id.as_str().to_owned(),
            name: pack.manifest.pack.name.clone(),
            version: pack.manifest.pack.version.clone(),
            description: pack.manifest.pack.description.clone(),
            mod_count: pack.manifest.mods.len() as u32,
            enabled_count: pack.manifest.enabled_mods().count() as u32,
            missing_count: issues.iter().filter(|issue| issue.code == "mod-missing").count() as u32,
            bound_save: bound_save.as_ref().map(|save| save.as_str().to_owned()),
            readiness: map_readiness(readiness),
            issues: issues.iter().map(map_issue).collect(),
            last_launched_unix_ms: pack.last_launched_unix_ms,
            last_import: self.local_import_label(pack.manifest.pack.id.as_str()),
        };
        (summary, issues)
    }
    fn mod_row(&self, pack_id: &str, index: usize, entry: &ModEntry) -> ModRow {
        let state = if files_missing(entry, pack_id, self.library.as_ref(), self.packs_dir.as_deref()) {
            ModState::Missing
        } else if entry.source == SourceKind::Bundled {
            ModState::Unverified
        } else {
            match entry.blob_id() {
                Ok(Some(id)) if self.library.contains(&id) => ModState::Ready,
                Ok(Some(_)) => ModState::Missing,
                _ => ModState::Unverified,
            }
        };
        ModRow {
            index: index as u32,
            name: entry.name.clone(),
            source: match entry.source {
                SourceKind::Nexus => ModSourceKind::Nexus,
                SourceKind::Bundled => ModSourceKind::Bundled,
            },
            origin: if entry.path.as_deref().is_some_and(|path| path.starts_with("local/")) {
                "本地导入".to_owned()
            } else {
                entry.origin_label()
            },
            kind: match entry.kind {
                DomainModKind::Native => ModKind::Native,
                DomainModKind::Package => ModKind::Package,
            },
            entry: entry.entry.clone(),
            version: entry.version.clone(),
            sha256: entry.sha256.clone(),
            enabled: entry.enabled,
            state,
        }
    }
}

pub(super) fn files_missing(
    entry: &ModEntry,
    pack_id: &str,
    library: &dyn crate::library::Library,
    packs_dir: Option<&Path>,
) -> bool {
    // 内存演示宿主没有实体模组目录。
    let Some(packs_dir) = packs_dir else { return false };
    let root = match entry.source {
        SourceKind::Bundled => packs_dir.join(pack_id).join(entry.path.as_deref().unwrap_or_default()),
        SourceKind::Nexus => match entry.blob_id() {
            Ok(Some(id)) => library.path(&id),
            _ => return false, // 领域层单独报缺少哈希。
        },
    };
    match entry.kind {
        DomainModKind::Native => !root.join(entry.entry.as_deref().unwrap_or_default()).is_file(),
        DomainModKind::Package => !root.is_dir(),
    }
}

/// 首页与安装结果调用同一套检查。库中有下载对象不代表能找到入口 DLL。
pub(super) fn verify_installed(
    manifest: &PackManifest,
    input: &VerifyInput<'_>,
    library: &dyn crate::library::Library,
    packs_dir: Option<&Path>,
) -> (nightferry_domain::Readiness, Vec<DomainIssue>) {
    let (mut readiness, mut issues) = verify_pack(manifest, input);
    let id = manifest.pack.id.as_str();
    for entry in manifest.enabled_mods() {
        if matches!(entry.blob_id(), Ok(Some(ref key)) if entry.source == SourceKind::Nexus && !input.library.contains(key)) {
            continue; // 已有更具体的 mod-missing 提示。
        }
        if files_missing(entry, id, library, packs_dir) {
            let file = entry.entry.as_deref().or(entry.path.as_deref()).unwrap_or(&entry.name);
            issues.push(DomainIssue {
                code: "mod-missing",
                severity: Severity::Blocker,
                subject: Some(entry.name.clone()),
                message: format!("找不到模组文件或目录 {file}"),
                hint: Some("请核对清单中的入口文件和解压目录".into()),
            });
        }
    }
    for cfg in &manifest.config {
        let Some(entry) = manifest.enabled_mods().find(|m| m.name.trim().eq_ignore_ascii_case(cfg.for_mod.trim())) else { continue };
        let (code, message) = if entry.source != SourceKind::Bundled {
            ("config-unsupported", format!("配置 {} 需要写入共享模组库，暂不支持", cfg.file))
        } else if packs_dir.is_some_and(|root| !root.join(id).join(&cfg.file).is_file()) {
            ("config-missing", format!("找不到随包配置 {}",cfg.file))
        } else {
            continue;
        };
        issues.push(DomainIssue {
            code,
            severity: Severity::Blocker,
            subject: Some(entry.name.clone()),
            message,
            hint: None,
        });
    }
    if issues.iter().any(|i| i.severity == Severity::Blocker) {
        readiness = nightferry_domain::Readiness::Blocked;
    }
    (readiness, issues)
}

/// 落盘的整合包：把内存里的清单写回 `packs/<id>/pack.toml`。演示宿主不调用。
pub(super) fn write_pack_manifest(packs_dir: &Path, manifest: &PackManifest) -> Result<(), AppError> {
    let dir = packs_dir.join(manifest.pack.id.as_str());
    let path = dir.join("pack.toml");
    fs::create_dir_all(&dir).map_err(|error| io_error("无法创建整合包目录", error))?;
    let text = manifest
        .to_toml()
        .map_err(|error| app_error("pack-manifest-write", format!("无法生成整合包清单：{error}")))?;
    crate::state::write_atomic(&path, text.as_bytes()).map_err(|error| io_error(&format!("无法写入清单 {}", path.display()), error))
}

fn pack_not_found(pack_id: &str) -> AppError {
    app_error("pack-not-found", format!("没有这个整合包：{pack_id}"))
}
fn mod_not_found(pack_id: &str, index: u32) -> AppError {
    app_error(
        "mod-not-found",
        format!("整合包 {pack_id} 没有第 {} 个 Mod", index + 1),
    )
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::test_support::*;
    use crate::library::{DiskLibrary, Library};
    use nightferry_contract::Readiness;
    use nightferry_domain::BlobId;
    use nightferry_platform::{fixture::FixturePlatform, Platform};

    #[test]
    fn missing_mods_and_unsupported_configs_are_reported() {
        let mut host = host("readiness");
        let snapshot = host.snapshot();
        assert_eq!(snapshot.packs.len(), 3);

        let friends = pack(&snapshot, "with-friends");
        assert_eq!(friends.readiness, Readiness::Blocked);
        assert_eq!(friends.missing_count, 1);
        assert_eq!(friends.issues.len(), 2);
        assert_eq!(friends.issues[1].code, "config-unsupported");
        assert_eq!(friends.issues[0].code, "mod-missing");
        assert_eq!(friends.issues[0].subject.as_deref(), Some("夜雨"));
        assert_eq!(friends.bound_save.as_deref(), Some("NRP8E761E-01.sl2"));

        let solo = pack(&snapshot, "solo-prep");
        assert_eq!(solo.readiness, Readiness::Ready);
        assert!(solo.issues.is_empty());
        assert_eq!((solo.mod_count, solo.enabled_count), (5, 5));

        let practice = pack(&snapshot, "boss-practice");
        assert_eq!(practice.readiness, Readiness::Blocked);
        let codes: Vec<&str> = practice.issues.iter().map(|issue| issue.code.as_str()).collect();
        assert_eq!(codes, ["mod-missing", "mod-unverified"]);
    }
    #[test]
    fn pack_detail_lists_mods_in_load_order_with_states() {
        let host = host("detail");
        let detail = host.pack_detail("with-friends").expect("详情");
        assert_eq!(detail.summary.id, "with-friends");
        let names: Vec<&str> = detail.mods.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names[0], "Seamless Co-op (Nightreign)");
        assert_eq!(names[6], "帧率解锁");
        let indices: Vec<u32> = detail.mods.iter().map(|row| row.index).collect();
        assert_eq!(indices, [0, 1, 2, 3, 4, 5, 6]);

        let first = &detail.mods[0];
        assert_eq!(first.source, ModSourceKind::Nexus);
        assert_eq!(first.kind, ModKind::Native);
        assert_eq!(first.entry.as_deref(), Some("nrsc.dll"));
        assert_eq!(first.state, ModState::Ready);
        assert_eq!(first.origin, "N 网 · Mod 3 · 文件 12345");
        assert_eq!(detail.mods[1].state, ModState::Missing);

        let practice = host.pack_detail("boss-practice").expect("详情");
        let bundled = practice.mods.last().expect("随包 Mod");
        assert_eq!(bundled.source, ModSourceKind::Bundled);
        assert_eq!(bundled.state, ModState::Unverified);
        assert_eq!(bundled.origin, "随包 · mods/practice-patch/");
    }
    #[test]
    fn disabling_missing_mod_clears_only_that_blocker() {
        let mut host = host("toggle");
        let detail = host
            .set_mod_enabled(&SetModEnabledRequest {
                pack_id: "with-friends".to_owned(),
                index: 1,
                enabled: false,
            })
            .expect("停用");
        assert!(!detail.mods[1].enabled);
        assert_eq!(detail.summary.enabled_count, 6);
        assert_eq!(detail.summary.readiness, Readiness::Blocked);
        assert_eq!(detail.summary.issues.len(), 1);
        assert_eq!(detail.summary.issues[0].code, "config-unsupported");

        let snapshot = host.snapshot();
        assert_eq!(pack(&snapshot, "with-friends").missing_count, 0);
    }
    #[test]
    fn moving_a_mod_reorders_and_renumbers() {
        let mut host = host("move");
        let detail = host
            .move_mod(&MoveModRequest {
                pack_id: "with-friends".to_owned(),
                from: 2,
                to: 0,
            })
            .expect("移动");
        let names: Vec<&str> = detail.mods.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names[0], "地面对比度");
        assert_eq!(names[1], "Seamless Co-op (Nightreign)");
        assert_eq!(names[2], "夜雨");
        assert_eq!(detail.mods.len(), 7);
        let indices: Vec<u32> = detail.mods.iter().map(|row| row.index).collect();
        assert_eq!(indices, [0, 1, 2, 3, 4, 5, 6]);
    }
    #[test]
    fn unknown_pack_and_mod_are_errors() {
        let mut host = host("errors");
        let error = host.pack_detail("nope").expect_err("没有这个整合包");
        assert_eq!(error.code, "pack-not-found");

        let error = host
            .set_mod_enabled(&SetModEnabledRequest {
                pack_id: "solo-prep".to_owned(),
                index: 9,
                enabled: false,
            })
            .expect_err("没有这个 Mod");
        assert_eq!(error.code, "mod-not-found");

        let error = host
            .move_mod(&MoveModRequest {
                pack_id: "solo-prep".to_owned(),
                from: 0,
                to: 5,
            })
            .expect_err("没有这个位置");
        assert_eq!(error.code, "mod-not-found");
    }

    const FIRST_HASH: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    const SECOND_HASH: &str = "820c42f295c6749166c6880accd69b6df2b562c799006fc34b49264fdb5d28cd";

    fn manifest_text(id: &str) -> String {
        format!(
            r#"[pack]
id = "{id}"
name = "磁盘示例"
version = "1.0.0"
game_version = "17890123"
me3_version = "0.14.0"

[[mods]]
name = "示例原生"
source = "nexus"
kind = "native"
entry = "demo.dll"
domain = "eldenringnightreign"
mod_id = 1
file_id = 2
version = "1.0"
sha256 = "{first}"

[[mods]]
name = "示例资产"
source = "nexus"
kind = "package"
domain = "eldenringnightreign"
mod_id = 3
file_id = 4
version = "2.0"
sha256 = "{second}"
"#,
            first = FIRST_HASH,
            second = SECOND_HASH,
        )
    }

    fn fixture_with_pack(label: &str, dir_name: &str, toml: &str) -> (std::path::PathBuf, FixturePlatform) {
        let root = temp_root(label);
        let fixture = FixturePlatform::new(root.clone()).expect("夹具");
        let pack_dir = fixture.app_data_dir().expect("数据目录").join("packs").join(dir_name);
        fs::create_dir_all(&pack_dir).expect("整合包目录");
        fs::write(pack_dir.join("pack.toml"), toml).expect("写清单");
        (root, fixture)
    }

    #[test]
    fn open_reads_manifests_and_uses_disk_library() {
        let (root, fixture) = fixture_with_pack("open", "demo", &manifest_text("demo"));
        let data_dir = fixture.app_data_dir().expect("数据目录");
        // 只有第一个对象在磁盘库里：第一个 Mod 就绪，第二个仍然缺。
        let library = DiskLibrary::new(data_dir.join("library"));
        let download = root.join("demo.dll");
        fs::write(&download, b"demo").expect("下载文件");
        library
            .put(&BlobId::parse(FIRST_HASH).expect("哈希"), &download)
            .expect("入库");

        let mut host = Host::open(Box::new(fixture)).expect("打开宿主");
        let snapshot = host.snapshot();
        assert!(!snapshot.sample);
        assert_eq!(snapshot.packs.len(), 1);
        let demo = pack(&snapshot, "demo");
        assert_eq!(demo.name, "磁盘示例");
        assert_eq!((demo.mod_count, demo.enabled_count), (2, 2));
        assert_eq!(demo.missing_count, 1);

        let detail = host.pack_detail("demo").expect("详情");
        assert_eq!(detail.mods[0].state, ModState::Ready);
        assert_eq!(detail.mods[1].state, ModState::Missing);
        assert_eq!(library.path(&BlobId::parse(FIRST_HASH).expect("哈希")), {
            let object = data_dir.join("library").join(BlobId::parse(FIRST_HASH).expect("哈希").relative_path());
            object.join("mod")
        });

        let preview = host.pack_manifest_toml("demo").expect("预览");
        assert!(preview.contains("id = \"demo\""), "{preview}");
        assert!(preview.contains("[[mods]]"), "{preview}");
    }

    #[test]
    fn open_writes_toggle_and_order_back_to_pack_toml() {
        let (_, fixture) = fixture_with_pack("open-write", "demo", &manifest_text("demo"));
        let pack_path = fixture.app_data_dir().expect("数据目录").join("packs").join("demo").join("pack.toml");

        let mut host = Host::open(Box::new(fixture)).expect("打开宿主");
        host.set_mod_enabled(&SetModEnabledRequest {
            pack_id: "demo".to_owned(),
            index: 0,
            enabled: false,
        })
        .expect("停用");
        let written = fs::read_to_string(&pack_path).expect("读回清单");
        let manifest = PackManifest::from_toml(&written).expect("解析写回的清单");
        assert!(!manifest.mods[0].enabled);
        assert!(manifest.mods[1].enabled);

        host.move_mod(&MoveModRequest {
            pack_id: "demo".to_owned(),
            from: 1,
            to: 0,
        })
        .expect("移动");
        let written = fs::read_to_string(&pack_path).expect("再读回清单");
        let manifest = PackManifest::from_toml(&written).expect("解析移动后的清单");
        assert_eq!(manifest.mods[0].name, "示例资产");
        assert_eq!(manifest.mods[1].name, "示例原生");
        assert!(!manifest.mods[1].enabled);
    }

    #[test]
    fn open_rejects_broken_manifest_and_id_mismatch() {
        let (_, fixture) = fixture_with_pack("open-bad", "bad", "这不是 TOML [");
        let error = Host::open(Box::new(fixture)).err().expect("坏清单应当报错");
        assert_eq!(error.code, "pack-manifest-invalid");
        assert!(error.message.contains("pack.toml"), "{}", error.message);

        let (_, fixture) = fixture_with_pack("open-mismatch", "other", &manifest_text("demo"));
        let error = Host::open(Box::new(fixture)).err().expect("目录名不一致应当报错");
        assert_eq!(error.code, "pack-manifest-mismatch");
    }

    #[test]
    fn open_with_no_packs_dir_is_empty() {
        let root = temp_root("open-empty");
        let fixture = FixturePlatform::new(root).expect("夹具");
        let mut host = Host::open(Box::new(fixture)).expect("空数据目录");
        let snapshot = host.snapshot();
        assert!(!snapshot.sample);
        assert!(snapshot.packs.is_empty());
        assert!(snapshot.active_pack_id.is_none());
    }
}


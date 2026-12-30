use super::*;
use nightferry_contract::{BindSaveRequest, MoveModRequest, PackRequest, SetModEnabledRequest};
use nightferry_platform::fixture::FixturePlatform;
use std::io::Write;
use tempfile::tempdir;

fn host(root: &Path) -> Host {
    Host::open(Box::new(FixturePlatform::new(root.into()).unwrap())).unwrap()
}

fn file(dir: &Path, rel: &str, data: &str) -> PathBuf {
    let p = dir.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, data).unwrap();
    p
}

fn zip(dir: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let path = dir.join(name);
    let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    for &(path, content) in files {
        zip.start_file(
            path,
            zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
        )
        .unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    path
}

fn job(h: &mut Host, paths: &[&Path]) -> LocalImportJob {
    h.begin_local_import(ScanLocalModsRequest {
        scan_id: "local-test".into(),
        previous_pack_id: None,
        paths: paths.iter().map(|p| p.to_string_lossy().into_owned()).collect(),
    })
    .unwrap()
}

fn preview(h: &mut Host, paths: &[&Path]) -> Result<LocalPreview> {
    let draft = job(h, paths).scan()?;
    h.finish_local_import(draft)
}

fn request(p: &LocalPreview, id: Option<&str>) -> InstallLocalModsRequest {
    InstallLocalModsRequest {
        scan_id: p.scan_id.clone(),
        pack_id: id.map(str::to_owned),
        name: p.name.clone(),
        indices: (0..p.items.len() as u32).collect(),
        trust_native: true,
        confirm_changes: true,
    }
}

fn mod_path(h: &Host, id: &str, i: usize) -> PathBuf {
    h.packs_dir
        .as_ref()
        .unwrap()
        .join(id)
        .join(h.pack(id).unwrap().manifest.mods[i].path.as_ref().unwrap())
}

#[test]
fn wrapped_zip_and_loose_dll_launch_from_managed_copy() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let mut h = host(dir);
    let archive = zip(
        dir,
        "皮肤 v1.2.zip",
        &[
            ("外观/mod/parts/b.dcx", "asset"),
            ("外观/mod/chr/a.dcx", "costume"),
            ("loader.exe", "ignored"),
            ("外观/mod/parts/NR0000.sl2", "ignored"),
        ],
    );
    let dll = file(dir, "插件.dll", "demo entry");
    let ini = file(dir, "插件.ini", "lang=cn");
    let p = preview(&mut h, &[&archive, &dll, &ini]).unwrap();
    assert!(h.snapshot().packs.is_empty());
    assert_eq!(p.items.len(), 2);
    assert_eq!(p.items[0].name, "外观");
    assert_eq!(p.items[0].files, 2);
    assert_eq!(p.items[1].entry.as_deref(), Some("插件.dll"));
    assert_eq!(p.items[1].files, 2);
    let mut req = request(&p, None);
    req.trust_native = false;
    assert_eq!(h.install_local_mods(&req).unwrap_err().code, "local-trust");
    fs::write(&dll, "changed after preview").unwrap();
    req.trust_native = true;
    let id = h.install_local_mods(&req).unwrap().pack_id;
    let package = mod_path(&h, &id, 0);
    let plugin = mod_path(&h, &id, 1);
    assert!(!package.join("parts/NR0000.sl2").exists());
    assert!(package.join("parts/b.dcx").is_file() && package.join("chr/a.dcx").is_file());
    assert_eq!(fs::read_to_string(plugin.join("插件.dll")).unwrap(), "demo entry");
    assert_eq!(fs::read_to_string(plugin.join("插件.ini")).unwrap(), "lang=cn");
    assert_eq!(fs::read_to_string(dll).unwrap(), "changed after preview");
    assert!(h.pack_detail(&id).unwrap().summary.bound_save.is_none());
    let save = h.save_dir().unwrap();
    let original = fs::read(save.join("NR0000.sl2")).unwrap();
    file(&save, "NRP123456-01.sl2", "copy");
    h.bind_save(&BindSaveRequest {
        pack_id: id.clone(),
        save_file: Some("NRP123456-01.sl2".into()),
    })
    .unwrap();
    let record = h.launch(&PackRequest { pack_id: id.clone() }).unwrap();
    assert_eq!(record.mod_names.len(), 2);
    let profile = fs::read_to_string(dir.join("data/packs").join(id).join("profile.me3")).unwrap();
    assert!(profile.contains("start_online = false"));
    assert!(profile.contains("savefile = 'NRP123456-01.sl2'"));
    assert!(profile.contains(package.to_str().unwrap()));
    assert!(profile.contains(plugin.join("插件.dll").to_str().unwrap()));
    assert_eq!(fs::read(save.join("NR0000.sl2")).unwrap(), original);
    for mut child in h.children.drain(..) {
        child.wait().unwrap();
    }
}

#[test]
fn import_real_seven_zip_with_nested_game_data() {
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter};
    let root = tempdir().unwrap();
    let path = root.path().join("black.7z");
    let mut writer = ArchiveWriter::create(&path).unwrap();
    writer
        .push_archive_entry(
            ArchiveEntry::new_file("mod/regulation.bin"),
            Some("data".as_bytes()),
        )
        .unwrap();
    writer
        .push_archive_entry(
            ArchiveEntry::new_file("mod/parts/b.dcx"),
            Some("asset".as_bytes()),
        )
        .unwrap();
    drop(writer.finish().unwrap());
    let mut h = host(root.path());
    let p = preview(&mut h, &[&path]).unwrap();
    assert_eq!(p.items.len(), 1);
    let id = h.install_local_mods(&request(&p, None)).unwrap().pack_id;
    assert_eq!(
        fs::read(mod_path(&h, &id, 0).join("regulation.bin")).unwrap(),
        b"data"
    );
}

#[test]
fn update_preserves_switch_order_binding_and_original_and_reopens() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let mut h = host(dir);
    let folder = dir.join("清爽界面");
    let dll = file(&folder, "hud.dll", "v1");
    file(&folder, "mod/parts/demo.dcx", "outfit");
    let p = preview(&mut h, &[&folder]).unwrap();
    let id = h.install_local_mods(&request(&p, None)).unwrap().pack_id;
    let old = mod_path(&h, &id, 0);
    h.move_mod(&MoveModRequest {
        pack_id: id.clone(),
        from: 1,
        to: 0,
    })
    .unwrap();
    h.set_mod_enabled(&SetModEnabledRequest {
        pack_id: id.clone(),
        index: 1,
        enabled: false,
    })
    .unwrap();
    file(&h.save_dir().unwrap(), "NRP123456-01.sl2", "copy");
    h.bind_save(&BindSaveRequest {
        pack_id: id.clone(),
        save_file: Some("NRP123456-01.sl2".into()),
    })
    .unwrap();
    fs::write(&dll, "v2").unwrap();
    let p = preview(&mut h, &[&folder]).unwrap();
    assert_eq!(p.targets[0].changes[0].replaces.as_deref(), Some("hud"));
    assert!(p.targets[0].changes[1].identical);
    let mut req = request(&p, Some(&id));
    req.confirm_changes = false;
    assert_eq!(h.install_local_mods(&req).unwrap_err().code, "local-confirm");
    req.confirm_changes = true;
    let done = h.install_local_mods(&req).unwrap();
    assert_eq!((done.updated, done.added, done.skipped), (1, 0, 1));
    assert_eq!(fs::read(old.join("hud.dll")).unwrap(), b"v1");
    let mut h = host(dir);
    let detail = h.pack_detail(&id).unwrap();
    assert_eq!(detail.summary.bound_save.as_deref(), Some("NRP123456-01.sl2"));
    assert_eq!(detail.mods[1].name, "hud");
    assert!(!detail.mods[1].enabled);
    assert_eq!(fs::read(mod_path(&h, &id, 1).join("hud.dll")).unwrap(), b"v2");
    assert!(
        mod_path(&h, &id, 1)
            .parent()
            .unwrap()
            .join("previous.toml")
            .exists()
    );
    assert_eq!(detail.summary.last_import.as_deref(), Some("清爽界面"));
    assert!(!h.pack_manifest_toml(&id).unwrap().contains(dir.to_str().unwrap()));
    let scan = h
        .begin_local_import(ScanLocalModsRequest {
            scan_id: "refresh".into(),
            previous_pack_id: Some(id.clone()),
            paths: Vec::new(),
        })
        .unwrap();
    let repeated = h.finish_local_import(scan.scan().unwrap()).unwrap();
    assert_eq!(
        h.install_local_mods(&request(&repeated, Some(&id)))
            .unwrap_err()
            .code,
        "local-identical"
    );
    let other = h.install_local_mods(&request(&repeated, None)).unwrap().pack_id;
    assert_eq!(host(dir).snapshot().active_pack_id, Some(other));
    h.activate_pack(&id).unwrap();
    assert_eq!(host(dir).snapshot().active_pack_id, Some(id));
}

#[test]
fn rescan_compares_the_installed_bytes_and_can_repair_a_damaged_copy() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let mut h = host(dir);
    let a = zip(dir, "外观.zip", &[("mod/parts/body.dcx", "abcd")]);
    let p = preview(&mut h, &[&a]).unwrap();
    let id = h.install_local_mods(&request(&p, None)).unwrap().pack_id;
    let original = mod_path(&h, &id, 0);
    file(&original, "run.log", "generated");
    assert!(preview(&mut h, &[&a]).unwrap().targets[0].changes[0].identical);
    // 长度和清单均未变，文件实际内容已变。
    file(&original, "parts/body.dcx", "dcba");
    let p = preview(&mut h, &[&a]).unwrap();
    assert!(!p.targets[0].changes[0].identical);
    assert_eq!(p.targets[0].changes[0].replaces.as_deref(), Some("外观"));
    let mut update = request(&p, Some(&id));
    update.confirm_changes = false;
    assert_eq!(h.install_local_mods(&update).unwrap_err().code, "local-confirm");
    update.confirm_changes = true;
    assert_eq!(h.install_local_mods(&update).unwrap().updated, 1);
    assert_eq!(
        fs::read(mod_path(&h, &id, 0).join("parts/body.dcx")).unwrap(),
        b"abcd"
    );
    assert_eq!(fs::read(original.join("parts/body.dcx")).unwrap(), b"dcba");
}

#[test]
fn conflicting_assets_require_acknowledgment_and_unchecked_items_stay_out() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let mut h = host(dir);
    let a = zip(dir, "A.zip", &[("mod/regulation.bin", "1")]);
    let b = zip(dir, "B.zip", &[("mod/regulation.bin", "2")]);
    let p = preview(&mut h, &[&a, &b]).unwrap();
    assert_eq!(p.items[0].overlaps[0].file, "regulation.bin");
    let mut req = request(&p, None);
    req.confirm_changes = false;
    assert_eq!(h.install_local_mods(&req).unwrap_err().code, "local-confirm");
    req.indices = vec![1];
    let id = h.install_local_mods(&req).unwrap().pack_id;
    let path = mod_path(&h, &id, 0);
    assert_eq!(fs::read(path.join("regulation.bin")).unwrap(), b"2");
    assert!(!path.parent().unwrap().join("0").exists());
    let p = preview(&mut h, &[&a]).unwrap();
    assert_eq!(p.targets[0].changes[0].conflicts.len(), 1);
    let mut req = request(&p, Some(&id));
    req.confirm_changes = false;
    assert_eq!(h.install_local_mods(&req).unwrap_err().code, "local-confirm");
    req.confirm_changes = true;
    assert_eq!(h.install_local_mods(&req).unwrap().added, 1);
    assert_eq!(h.pack_detail(&id).unwrap().mods.len(), 2);
    let warnings = |h: &Host| {
        h.pack_detail(&id)
            .unwrap()
            .summary
            .issues
            .iter()
            .filter(|i| i.code == "mod-overlap")
            .count()
    };
    assert_eq!(warnings(&h), 2);
    let mut h = host(dir);
    assert_eq!(warnings(&h), 2);
    h.set_mod_enabled(&SetModEnabledRequest {
        pack_id: id.clone(),
        index: 0,
        enabled: false,
    })
    .unwrap();
    assert_eq!(warnings(&h), 0);
    h.set_mod_enabled(&SetModEnabledRequest {
        pack_id: id.clone(),
        index: 0,
        enabled: true,
    })
    .unwrap();
    assert_eq!(warnings(&h), 2);
}

const MANIFEST: &str = r#"[pack]
id="friends"
name="好友出征"
version="1.0"
game_version="17890123"
me3_version="0.14.0"
[[mods]]
name="工具"
source="bundled"
kind="native"
entry="HUD.dll"
enabled=false
path="mods/hud/"
[[config]]
mod="工具"
file="cfg/config.ini"
target="ui.ini"
[[mods]]
name="外观"
source="bundled"
kind="package"
path="mods/skin"
"#;

#[test]
fn reads_full_manifest_settings_and_pack_upgrade() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let mut h = host(dir);
    let folder = dir.join("包");
    let manifest = file(&folder, "pack.toml", MANIFEST);
    file(&folder, "mods/hud/HUD.dll", "1");
    file(&folder, "mods/skin/parts/a.dcx", "2");
    file(&folder, "cfg/config.ini", "hud=true");
    file(&folder, "profile.me3", "ignored");
    let p = preview(&mut h, &[&folder]).unwrap();
    assert_eq!(p.pack_id.as_deref(), Some("friends"));
    assert_eq!(p.name, "好友出征");
    assert!(!p.items[0].enabled);
    assert_eq!(
        h.install_local_mods(&request(&p, None)).unwrap().pack_id,
        "friends"
    );
    assert_eq!(
        fs::read(mod_path(&h, "friends", 0).join("ui.ini")).unwrap(),
        b"hud=true"
    );
    fs::write(manifest, MANIFEST.replace("1.0\"", "2.0\"")).unwrap();
    file(&folder, "mods/hud/HUD.dll", "new");
    let p = preview(&mut h, &[&folder]).unwrap();
    let mut update = request(&p, Some("friends"));
    update.indices = vec![0];
    h.install_local_mods(&update).unwrap();
    assert_eq!(h.pack_detail("friends").unwrap().summary.version, "2.0");
    assert!(!h.pack_detail("friends").unwrap().mods[0].enabled);
}

#[test]
fn imports_relative_me3_mod_paths_only() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let mut h = host(dir);
    let profile = r#"profileVersion="v1"
start_online=true
savefile="NR0000.sl2"
[[supports]]
game="nightreign"
[[natives]]
path="./mods/abc.dll"
[[packages]]
id="outfit"
path='mods\base'
"#;
    let path = zip(
        dir,
        "m.zip",
        &[
            ("base/profile.me3", profile),
            ("base/mods/abc.dll", "dll"),
            ("base/mods/base/parts/b.dcx", "asset"),
        ],
    );
    let p = preview(&mut h, &[&path]).unwrap();
    assert_eq!(p.items[1].name, "outfit");
    let id = h.install_local_mods(&request(&p, None)).unwrap().pack_id;
    let toml = h.pack_manifest_toml(&id).unwrap();
    assert!(!toml.contains("start_online") && !toml.contains("NR0000"));
    let bad = zip(
        dir,
        "bad.zip",
        &[("profile.me3", &profile.replace("./mods/abc.dll", "../abc.dll"))],
    );
    assert_eq!(preview(&mut h, &[&bad]).unwrap_err().code, "local-profile");
}

#[test]
fn supports_official_me3_singular_package_and_native_tables() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let mut h = host(dir);
    let profile = r#"profileVersion = "v1"
[[supports]]
game = "nightreign"
[[package]]
id = "default-mods"
path = "nightreign-mods"
[[native]]
path = "plugins/map.dll"
enabled = false
"#;
    let path = zip(
        dir,
        "整合包.zip",
        &[
            ("nightreign-default.me3", profile),
            ("nightreign-mods/parts/a.dcx", "asset"),
            ("plugins/map.dll", "sample"),
        ],
    );
    let p = preview(&mut h, &[&path]).unwrap();
    assert_eq!(p.items.len(), 2);
    assert_eq!(p.items[0].entry.as_deref(), Some("map.dll"));
    assert!(!p.items[0].enabled);
    assert_eq!(p.items[1].name, "default-mods");
    let result = h.install_local_mods(&request(&p, None)).unwrap();
    assert_eq!(result.added, 2);
    assert!(mod_path(&h, &result.pack_id, 1).join("parts/a.dcx").is_file());
}

#[test]
fn invalid_and_hostile_inputs_leave_no_packs_or_temp_payloads() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let mut h = host(dir);
    for unsafe_path in [
        "../outside.dll",
        r"..\outside.dll",
        r"C:\a.dll",
        "/outside.dll",
        "mod/CON.dll",
        "abc:dll",
        "foo /entry.dll",
        "x\u{202e}a.dll",
        "mods/trailing./x.dll",
    ] {
        let bad = zip(dir, "bad.zip", &[(unsafe_path, "payload")]);
        assert!(preview(&mut h, &[&bad]).is_err(), "{unsafe_path}");
    }
    let collision = zip(dir, "bad.zip", &[("a.dll", "a"), ("A.DLL", "b")]);
    assert!(preview(&mut h, &[&collision]).is_err());
    for name in [
        "bad.7z",
        "bad.zip",
        "readme.txt",
        "setup.exe",
        "mod.rar",
        "NR0000.sl2",
    ] {
        let path = file(dir, name, "bad");
        assert!(preview(&mut h, &[&path]).is_err());
    }
    let empty = zip(
        dir,
        "empty.zip",
        &[("setup.exe", "ignore"), ("NR0000.sl2", "save")],
    );
    assert_eq!(preview(&mut h, &[&empty]).unwrap_err().code, "local-empty");
    assert!(!dir.join("outside.dll").exists());
    assert_eq!(fs::read_dir(dir.join("data")).unwrap().count(), 0);
    assert!(h.snapshot().packs.is_empty());
}

#[test]
fn cancel_and_stale_drafts_and_invalid_indices_are_rejected() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let mut h = host(dir);
    let path = file(dir, "x.dll", "plugin");
    let stale = job(&mut h, &[&path]).scan().unwrap();
    let current = job(&mut h, &[&path]);
    assert_eq!(h.finish_local_import(stale).unwrap_err().code, "local-cancel");
    h.cancel_local_import("local-test");
    assert!(current.scan().is_err());
    let p = preview(&mut h, &[&path]).unwrap();
    let mut req = request(&p, None);
    req.indices = vec![3];
    assert_eq!(h.install_local_mods(&req).unwrap_err().code, "local-selection");
    h.cancel_local_import("local-test");
    assert_eq!(h.install_local_mods(&req).unwrap_err().code, "local-expired");
    assert_eq!(fs::read_dir(dir.join("data")).unwrap().count(), 0);
}

#[test]
fn protects_current_pack_if_game_is_running_or_disk_manifest_changed() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let mut h = host(dir);
    let path = file(dir, "x.dll", "plugin");
    let p = preview(&mut h, &[&path]).unwrap();
    let id = h.install_local_mods(&request(&p, None)).unwrap().pack_id;
    file(dir, "x.dll", "new");
    let f = FixturePlatform::new(dir.into()).unwrap();
    f.set_game_running(true);
    let mut running = Host::open(Box::new(f)).unwrap();
    let p = preview(&mut running, &[&path]).unwrap();
    assert_eq!(
        running
            .install_local_mods(&request(&p, Some(&id)))
            .unwrap_err()
            .code,
        "game-running"
    );
    let p = preview(&mut h, &[&path]).unwrap();
    let pack = dir.join("data/packs").join(&id).join("pack.toml");
    fs::write(&pack, "changed on disk").unwrap();
    assert_eq!(
        h.install_local_mods(&request(&p, Some(&id))).unwrap_err().code,
        "local-expired"
    );
    assert_eq!(fs::read_to_string(pack).unwrap(), "changed on disk");
    assert_eq!(fs::read(mod_path(&h, &id, 0).join("x.dll")).unwrap(), b"plugin");
}

#[cfg(unix)]
#[test]
fn rejects_links_in_input_and_output_trees() {
    use std::os::unix::fs::symlink;
    let root = tempdir().unwrap();
    let dir = root.path();
    let mut h = host(dir);
    let src = dir.join("mods");
    let dll = file(&src, "a.dll", "mod");
    symlink(&dll, src.join("b.dll")).unwrap();
    assert_eq!(preview(&mut h, &[&src]).unwrap_err().code, "local-path");
    let p = preview(&mut h, &[&dll]).unwrap();
    let elsewhere = dir.join("unrelated");
    fs::create_dir(&elsewhere).unwrap();
    symlink(&elsewhere, dir.join("data/packs")).unwrap();
    assert_eq!(
        h.install_local_mods(&request(&p, None)).unwrap_err().code,
        "local-path"
    );
    assert_eq!(fs::read_dir(elsewhere).unwrap().count(), 0);
}

#[test]
fn direct_dcx_requires_a_game_directory_and_does_not_copy_siblings() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let mut h = host(dir);
    let file1 = file(dir, "自选/parts/skin.dcx", "selected");
    file(dir, "自选/parts/unused.dcx", "ignored");
    let file2 = file(dir, "自选/msg/zhocn/item.msgbnd.dcx", "selected");
    let p = preview(&mut h, &[&file1, &file2]).unwrap();
    assert_eq!(p.items.len(), 1);
    let id = h.install_local_mods(&request(&p, None)).unwrap().pack_id;
    let folder = mod_path(&h, &id, 0);
    assert!(folder.join("parts/skin.dcx").is_file());
    assert!(folder.join("msg/zhocn/item.msgbnd.dcx").is_file());
    assert!(!folder.join("parts/unused.dcx").exists());
    let loose = file(dir, "unknown.dcx", "unknown");
    assert_eq!(preview(&mut h, &[&loose]).unwrap_err().code, "local-location");
}

#[test]
fn plugins_get_independent_configs_and_same_dll_cannot_load_twice() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let mut h = host(dir);
    let src = dir.join("plugins");
    file(&src, "Meter.dll", "a");
    file(&src, "Other.dll", "b");
    file(&src, "common.ini", "config");
    file(&src, "Meter.ini", "meter");
    file(&src, "Other.ini", "other");
    let other = file(dir, "v2/meter.DLL", "v2");
    let p = preview(&mut h, &[&src, &other]).unwrap();
    let mut req = request(&p, None);
    assert_eq!(h.install_local_mods(&req).unwrap_err().code, "local-entry");
    req.indices = vec![0, 1];
    let id = h.install_local_mods(&req).unwrap().pack_id;
    let first = mod_path(&h, &id, 0);
    let second = mod_path(&h, &id, 1);
    assert!(first.join("Meter.ini").is_file() && !first.join("Other.ini").exists());
    assert!(second.join("Other.ini").is_file() && !second.join("Meter.ini").exists());
    fs::write(first.join("common.ini"), "changed").unwrap();
    assert_eq!(fs::read_to_string(second.join("common.ini")).unwrap(), "config");
    assert_eq!(fs::read_to_string(src.join("common.ini")).unwrap(), "config");
}

#[test]
fn does_not_leave_a_half_installed_pack_when_state_cannot_be_saved() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let state = file(dir, "data/state.json", "damaged");
    let mut h = host(dir);
    let src = zip(dir, "local.zip", &[("./x/mod/regulation.bin", "fixture")]);
    let p = preview(&mut h, &[&src]).unwrap();
    assert_eq!(
        h.install_local_mods(&request(&p, None)).unwrap_err().code,
        "state-unreadable"
    );
    assert!(h.snapshot().packs.is_empty());
    assert!(h.state.local_sources.is_empty());
    assert!(h.state.active_pack_id.is_none());
    assert_eq!(fs::read_to_string(state).unwrap(), "damaged");
    assert_eq!(fs::read_dir(dir.join("data/packs")).unwrap().count(), 0);
}

#[test]
fn repeated_sources_are_skipped_and_removed_sources_offer_reselection() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let mut h = host(dir);
    let a = zip(dir, "衣装 v1.0.zip", &[("mod/parts/demo.dcx", "1")]);
    let b = zip(dir, "also.zip", &[("MOD/parts/demo.dcx", "1")]);
    let p = preview(&mut h, &[&a, &b]).unwrap();
    assert_eq!(p.items.len(), 1);
    assert!(!p.warnings.is_empty());
    let id = h.install_local_mods(&request(&p, None)).unwrap().pack_id;
    let new = zip(dir, "衣装 v2.0.zip", &[("mod/parts/demo.dcx", "updated")]);
    let p = preview(&mut h, &[&new]).unwrap();
    assert_eq!(p.targets[0].changes[0].replaces.as_deref(), Some("衣装"));
    let done = h.install_local_mods(&request(&p, Some(&id))).unwrap();
    assert_eq!((done.updated, done.added), (1, 0));
    fs::remove_file(new).unwrap();
    let job = h
        .begin_local_import(ScanLocalModsRequest {
            scan_id: "rescan".into(),
            previous_pack_id: Some(id.clone()),
            paths: vec![],
        })
        .unwrap();
    assert_eq!(job.scan().err().unwrap().code, "local-origin");
    assert_eq!(
        fs::read_to_string(mod_path(&h, &id, 0).join("parts/demo.dcx")).unwrap(),
        "updated"
    );
}

#[cfg(not(target_os = "windows"))]
#[test]
fn mac_preview_uses_isolated_disk_copies_and_keeps_the_demo_flag() {
    let root = tempdir().unwrap();
    let dir = root.path();
    let mut h = Host::import_preview(dir.join("fixture")).unwrap();
    assert!(h.snapshot().sample);
    let plugin = file(dir, "practice.dll", "example");
    let p = preview(&mut h, &[&plugin]).unwrap();
    let id = h.install_local_mods(&request(&p, None)).unwrap().pack_id;
    let mut reopened = Host::import_preview(dir.join("fixture")).unwrap();
    let snapshot = reopened.snapshot();
    assert!(snapshot.sample);
    assert_eq!(snapshot.active_pack_id.as_deref(), Some(id.as_str()));
    assert_eq!(
        fs::read(mod_path(&reopened, &id, 0).join("practice.dll")).unwrap(),
        b"example"
    );
}

use super::*;
use nightferry_domain::{Me3Profile, ProfileNative, ProfilePackage, SaveName};
use std::{ffi::OsStr, fs::FileTimes};
use tempfile::{TempDir, tempdir};

fn sample() -> (TempDir, BundledMe3, Release) {
    let work = tempdir().unwrap();
    let root = work.path().join("夜渡 试用版/me3");
    fs::create_dir_all(root.join("bin")).unwrap();
    let mut files = BTreeMap::new();
    for name in BINARIES {
        fs::write(root.join(name), name).unwrap();
        let hash = Sha256::digest(name.as_bytes());
        files.insert(
            name.to_owned(),
            hash.iter().map(|b| format!("{b:02x}")).collect::<String>(),
        );
    }
    (
        work,
        BundledMe3::new(root),
        Release {
            version: "0.14.0".into(),
            files,
        },
    )
}

fn profile(work: &Path) -> PathBuf {
    let path = work.join("好友出征 01/profile.me3");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text = Me3Profile {
        savefile: Some(SaveName::parse("NRP123456-01.sl2").unwrap()),
        natives: vec![ProfileNative {
            path: "map.dll".into(),
        }],
        packages: vec![ProfilePackage {
            id: "skins".into(),
            path: "outfits".into(),
        }],
    }
    .render();
    fs::write(&path, text).unwrap();
    path
}

fn check_args(command: &Command, runtime: &BundledMe3, profile: &Path) {
    assert_eq!(command.get_program(), runtime.root.join("bin/me3.exe"));
    assert_eq!(command.get_current_dir(), Some(runtime.root.as_path()));
    let args = command.get_args().collect::<Vec<_>>();
    assert_eq!(
        args,
        [OsStr::new("launch"), OsStr::new("-p"), profile.as_os_str()]
    );
}

#[test]
fn pinned_runtime_uses_its_own_directory_and_keeps_the_profile_as_one_argument() {
    let (work, runtime, release) = sample();
    let p = profile(work.path());
    let mut install = runtime.checked(&release, false).unwrap();
    assert_eq!(install.version.as_deref(), Some("0.14.0"));
    let command = runtime
        .command_for(&release, &install, &p, &LaunchOptions::default())
        .unwrap();
    check_args(&command, &runtime, &p);
    assert!(
        runtime
            .command_for(
                &release,
                &install,
                Path::new("profile.me3"),
                &LaunchOptions::default()
            )
            .is_err()
    );
    install.executable = work.path().join("other/me3.exe");
    assert!(
        runtime
            .command_for(&release, &install, &p, &LaunchOptions::default())
            .is_err()
    );
}

#[test]
fn all_three_binaries_are_required_and_a_repaired_install_can_be_rechecked() {
    let (_work, runtime, release) = sample();
    for name in BINARIES {
        let file = runtime.root.join(name);
        assert!(runtime.checked(&release, false).is_ok());
        fs::remove_file(&file).unwrap();
        let error = runtime.checked(&release, false).unwrap_err().to_string();
        assert!(error.contains(name) && error.contains("NIGHTFERRY"));
        fs::write(&file, b"").unwrap();
        assert!(runtime.checked(&release, false).is_err());
        fs::write(&file, "corrupt").unwrap();
        assert!(runtime.checked(&release, false).is_err());
        fs::write(&file, name).unwrap();
        assert!(runtime.checked(&release, false).is_ok());
    }
    assert!(BundledMe3::new(runtime.root.join("absent")).locate().is_err());
    assert!(BundledMe3::new(PathBuf::from("me3")).locate().is_err());
}

#[test]
fn launch_rechecks_content_even_if_file_length_and_timestamp_are_preserved() {
    let (work, runtime, release) = sample();
    let p = profile(work.path());
    for name in BINARIES {
        let file = runtime.root.join(name);
        let install = runtime.checked(&release, false).unwrap();
        let time = file.metadata().unwrap().modified().unwrap();
        fs::write(&file, vec![0; name.len()]).unwrap();
        fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_times(FileTimes::new().set_modified(time))
            .unwrap();
        assert!(
            runtime
                .command_for(&release, &install, &p, &LaunchOptions::default())
                .is_err()
        );
        fs::write(&file, name).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn refuses_links_to_external_files_or_directories() {
    let (work, runtime, release) = sample();
    let exe = runtime.root.join("bin/me3.exe");
    let copy = work.path().join("copy");
    fs::rename(&exe, &copy).unwrap();
    std::os::unix::fs::symlink(&copy, &exe).unwrap();
    assert!(runtime.checked(&release, false).is_err());
    fs::remove_file(&exe).unwrap();
    fs::rename(&copy, &exe).unwrap();
    let bin = runtime.root.join("bin");
    let elsewhere = work.path().join("elsewhere");
    fs::rename(&bin, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &bin).unwrap();
    assert!(runtime.checked(&release, false).is_err());
}

#[test]
#[ignore = "requires resources from desktop/prepare-me3.py"]
fn staged_me3_accepts_a_nightferry_profile_without_launching_the_game() {
    let root = std::env::var_os("NIGHTFERRY_TEST_ME3")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../desktop/shell/me3"));
    let root = std::path::absolute(root).unwrap();
    let work = tempdir().unwrap();
    let p = profile(work.path());
    let runtime = BundledMe3::new(root);
    let install = runtime.locate().unwrap();
    assert_eq!(install.version.as_ref(), Some(&RELEASE.version));
    let command = runtime.command(&install, &p, &LaunchOptions::default()).unwrap();
    check_args(&command, &runtime, &p);
    // Windows CI also checks the actual portable CLI. Never run the prepared launch command.
    #[cfg(windows)]
    {
        use crate::{Platform, WindowsPlatform};
        let platform = WindowsPlatform::with_bundled_me3(runtime.root.clone());
        assert!(platform.uses_bundled_me3());
        assert_eq!(platform.locate_me3().unwrap().unwrap(), install);
        let command = platform
            .me3_command(&install, &p, &LaunchOptions::default())
            .unwrap();
        check_args(&command, &runtime, &p);
        let invoke = |args: &[&OsStr]| {
            let output = Command::new(&install.executable)
                .current_dir(&runtime.root)
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout).unwrap()
        };
        let version = invoke(&[OsStr::new("--version")]);
        assert!(version.contains(&RELEASE.version));
        let output = invoke(&[
            OsStr::new("profile"),
            OsStr::new("show"),
            OsStr::new("--file"),
            p.as_os_str(),
        ]);
        for expected in ["NRP123456-01.sl2", "map.dll", "outfits"] {
            assert!(output.contains(expected), "missing {expected} in {output}");
        }
    }
}

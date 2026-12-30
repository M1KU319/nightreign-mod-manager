//! Official Windows portable release. The CLI resolves its helper EXE and DLL next to itself.
//! Never probe an unverified executable with --version or mix files from different installations.

use crate::{LaunchOptions, Me3Install, PlatformError};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
    sync::{LazyLock, Mutex},
    time::SystemTime,
};

const BINARIES: [&str; 3] = ["bin/me3.exe", "bin/me3-launcher.exe", "bin/me3_mod_host.dll"];
const MAX_BINARY_SIZE: u64 = 64 * 1024 * 1024;

#[derive(Deserialize)]
struct Release {
    version: String,
    files: BTreeMap<String, String>,
}

static RELEASE: LazyLock<Release> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../me3.lock.json")).expect("invalid checked-in me3 release lock")
});

type Stamp = (u64, SystemTime);

#[derive(Debug)]
pub(crate) struct BundledMe3 {
    root: PathBuf,
    verified: Mutex<Option<Vec<Stamp>>>,
}

fn invalid(file: &str) -> PlatformError {
    PlatformError::Other(format!(
        "内置模组加载器的 {file} 缺失或已损坏。请重新安装 NIGHTFERRY。"
    ))
}

fn regular(path: &Path, directory: bool) -> Option<fs::Metadata> {
    let metadata = path.symlink_metadata().ok()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return None;
        }
    }
    if metadata.is_symlink()
        || !(if directory {
            metadata.is_dir()
        } else {
            metadata.is_file()
        })
    {
        return None;
    }
    Some(metadata)
}

fn verify_file(path: &Path, expected: &str) -> bool {
    let Ok(file) = fs::File::open(path) else {
        return false;
    };
    let mut file = file.take(MAX_BINARY_SIZE + 1);
    let mut hash = Sha256::new();
    let mut buf = [0; 64 * 1024];
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hash.update(&buf[..n]),
            Err(_) => return false,
        }
    }
    let digest: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    digest == expected
}

impl BundledMe3 {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self {
            root,
            verified: Mutex::new(None),
        }
    }

    /// Reuse the last successful check when refreshing the UI. Always rehash before launch.
    fn checked(&self, release: &Release, force: bool) -> Result<Me3Install, PlatformError> {
        if !self.root.is_absolute()
            || regular(&self.root, true).is_none()
            || regular(&self.root.join("bin"), true).is_none()
        {
            return Err(invalid("me3/bin"));
        }
        let mut stamps = Vec::with_capacity(BINARIES.len());
        for name in BINARIES {
            let meta = regular(&self.root.join(name), false).ok_or_else(|| invalid(name))?;
            if !(1..=MAX_BINARY_SIZE).contains(&meta.len()) {
                return Err(invalid(name));
            }
            stamps.push((meta.len(), meta.modified().map_err(|_| invalid(name))?));
        }
        let mut cache = self.verified.lock().map_err(|_| invalid("me3/bin"))?;
        if force || cache.as_ref() != Some(&stamps) {
            *cache = None;
            for name in BINARIES {
                let digest = release.files.get(name).ok_or_else(|| invalid(name))?;
                if !verify_file(&self.root.join(name), digest) {
                    return Err(invalid(name));
                }
            }
            *cache = Some(stamps);
        }
        Ok(Me3Install {
            executable: self.root.join(BINARIES[0]),
            version: Some(release.version.clone()),
        })
    }

    pub(crate) fn locate(&self) -> Result<Me3Install, PlatformError> {
        self.checked(&RELEASE, false)
    }

    pub(crate) fn command(
        &self,
        install: &Me3Install,
        profile: &Path,
        options: &LaunchOptions,
    ) -> Result<Command, PlatformError> {
        self.command_for(&RELEASE, install, profile, options)
    }

    fn command_for(
        &self,
        release: &Release,
        install: &Me3Install,
        profile: &Path,
        options: &LaunchOptions,
    ) -> Result<Command, PlatformError> {
        if &self.checked(release, true)? != install {
            return Err(invalid("me3.exe"));
        }
        if !profile.is_absolute() || !profile.is_file() {
            return Err(PlatformError::Other(
                "找不到整合包的启动配置，请重新生成。".into(),
            ));
        }
        // me3 reads me3.toml from the working directory. Keep that outside imported packs.
        let mut command = Command::new(&install.executable);
        command
            .current_dir(&self.root)
            .arg("launch")
            .arg("-p")
            .arg(profile);
        if options.diagnostics {
            command.arg("--diagnostics");
        }
        Ok(command)
    }
}

#[cfg(test)]
mod tests;

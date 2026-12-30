//! Windows 上的真实平台实现。
//!
//! 注册表读取、协议注册、进程枚举和 me3 启动都集中在这里；VDF/ACF 解析与目录扫描
//! 和设备无关，放在 crate::valve 里和夹具共用。

use std::{
    io::ErrorKind,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};

use sysinfo::{ProcessesToUpdate, System};
use winreg::{
    enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
    HKEY, RegKey,
};

use crate::{
    bundled_me3::BundledMe3,
    fixture::parse_version_output,
    valve::{
        find_game_in_libraries, libraries_from_steam_root, read_game_version,
        scan_save_accounts, steam_id64,
    },
    GameInstall, LaunchOptions, Me3Install, Platform, PlatformError, SaveAccount,
    ME3_REGISTRY_KEY,
};

/// 创建子进程时不弹出控制台窗口。
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// 游戏进程名。
const GAME_PROCESS_NAME: &str = "nightreign.exe";
/// me3 可执行文件名。
const ME3_EXECUTABLE: &str = "me3.exe";

/// 指定了内置版本时，即使文件损坏也不改用注册表或 PATH 中的其他程序。
#[derive(Debug, Default)]
pub struct WindowsPlatform {
    me3: Option<BundledMe3>,
}

impl WindowsPlatform {
    /// 构造一个 WindowsPlatform。
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_bundled_me3(directory: PathBuf) -> Self {
        Self { me3: Some(BundledMe3::new(directory)) }
    }
}

impl Platform for WindowsPlatform {
    fn name(&self) -> &'static str {
        "windows"
    }

    fn app_data_dir(&self) -> Result<PathBuf, PlatformError> {
        let local_app_data = std::env::var_os("LOCALAPPDATA").ok_or(PlatformError::NoUserDir)?;
        Ok(PathBuf::from(local_app_data).join("Nightferry"))
    }

    fn locate_game(&self) -> Result<Option<GameInstall>, PlatformError> {
        let Some(steam_root) = steam_root_from_registry()? else {
            tracing::debug!("注册表里没有 Steam 路径");
            return Ok(None);
        };
        let libraries = libraries_from_steam_root(&steam_root)?;
        find_game_in_libraries(&libraries)
    }

    fn game_version(&self, game: &GameInstall) -> Result<Option<String>, PlatformError> {
        read_game_version(&game.appmanifest)
    }

    fn save_root(&self) -> Option<PathBuf> {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .or_else(|| {
                std::env::var_os("USERPROFILE")
                    .map(PathBuf::from)
                    .filter(|dir| dir.is_absolute())
                    .map(|dir| dir.join("AppData").join("Roaming"))
            })
            .map(|dir| dir.join("Nightreign"))
    }

    fn active_steam_id(&self) -> Option<String> {
        let active = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Software\Valve\Steam\ActiveProcess")
            .ok()?;
        steam_id64(active.get_value::<u32, _>("ActiveUser").ok()?)
    }

    fn save_accounts(&self) -> Result<Vec<SaveAccount>, PlatformError> {
        scan_save_accounts(&self.save_root().ok_or(PlatformError::NoUserDir)?)
    }

    fn uses_bundled_me3(&self) -> bool {
        self.me3.is_some()
    }

    fn locate_me3(&self) -> Result<Option<Me3Install>, PlatformError> {
        if let Some(runtime) = &self.me3 {
            return runtime.locate().map(Some);
        }
        let mut executable = None;
        let key_display = format!("HKCU\\{}", ME3_REGISTRY_KEY);
        if let Some(install_dir) =
            read_registry_string(HKEY_CURRENT_USER, ME3_REGISTRY_KEY, &key_display, "Install_Dir")?
        {
            let root = Path::new(install_dir.trim());
            if root.is_absolute() {
                executable = [root.join("bin").join(ME3_EXECUTABLE), root.join(ME3_EXECUTABLE)]
                    .into_iter()
                    .find(|candidate| candidate.is_file());
            }
        }
        let executable = match executable {
            Some(path) => path,
            None => match find_on_path(ME3_EXECUTABLE) {
                Some(path) => path,
                None => return Ok(None),
            },
        };
        let version = probe_me3_version(&executable);
        Ok(Some(Me3Install { executable, version }))
    }

    fn is_game_running(&self) -> Result<bool, PlatformError> {
        let mut system = System::new()
            .map_err(|err| PlatformError::Other(format!("无法初始化进程列表：{err}")))?;
        system.refresh_processes(ProcessesToUpdate::All, true);
        let running = system.processes().values().any(|process| {
            process
                .name()
                .to_string_lossy()
                .eq_ignore_ascii_case(GAME_PROCESS_NAME)
        });
        Ok(running)
    }

    fn me3_command(
        &self,
        me3: &Me3Install,
        profile: &Path,
        options: &LaunchOptions,
    ) -> Result<Command, PlatformError> {
        if let Some(runtime) = &self.me3 {
            return runtime.command(me3, profile, options);
        }
        let mut command = Command::new(&me3.executable);
        command.arg("launch").arg("-p").arg(profile);
        if options.diagnostics {
            command.arg("--diagnostics");
        }
        // 工作目录设为 profile 所在目录；只有相对文件名、没有目录时保持原样。
        if let Some(dir) = profile
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
        {
            command.current_dir(dir);
        }
        Ok(command)
    }

    fn register_url_scheme(&self, scheme: &str) -> Result<(), PlatformError> {
        if scheme.is_empty() || scheme.contains(['\\', '/', '"']) {
            return Err(PlatformError::Other(format!("协议名不合法：{scheme:?}")));
        }
        let exe = std::env::current_exe()
            .map_err(|source| PlatformError::Other(format!("无法取得本程序路径：{source}")))?;
        let base_key = format!("Software\\Classes\\{scheme}");
        let key_display = format!("HKCU\\{base_key}");
        let default_value = format!("URL:{scheme} Protocol");
        let command_value = format!("\"{}\" \"%1\"", exe.display());

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        // create_subkey 已存在时直接打开，set_value 覆盖旧值，所以重复调用是幂等的。
        let (key, _) = hkcu
            .create_subkey(&base_key)
            .map_err(|source| PlatformError::Registry {
                key: key_display.clone(),
                value: String::new(),
                source,
            })?;
        key.set_value("", &default_value)
            .map_err(|source| PlatformError::Registry {
                key: key_display.clone(),
                value: String::new(),
                source,
            })?;
        let empty = "";
        key.set_value("URL Protocol", &empty)
            .map_err(|source| PlatformError::Registry {
                key: key_display.clone(),
                value: "URL Protocol".to_owned(),
                source,
            })?;

        let command_key_path = "shell\\open\\command";
        let (command_key, _) = key
            .create_subkey(command_key_path)
            .map_err(|source| PlatformError::Registry {
                key: key_display.clone(),
                value: command_key_path.to_owned(),
                source,
            })?;
        command_key
            .set_value("", &command_value)
            .map_err(|source| PlatformError::Registry {
                key: format!("{key_display}\\{command_key_path}"),
                value: String::new(),
                source,
            })?;
        Ok(())
    }

    fn open_url(&self, url: &str) -> Result<(), PlatformError> {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(PlatformError::Other(format!(
                "只允许打开 http:// 或 https:// 链接：{url}"
            )));
        }
        if url.chars().any(|ch| ch == '"' || ch.is_control()) {
            return Err(PlatformError::Other(format!(
                "链接包含不允许的字符：{url}"
            )));
        }
        let mut command = Command::new("cmd");
        command.arg("/C").raw_arg(format!("start \"\" \"{url}\""));
        command.creation_flags(CREATE_NO_WINDOW);
        command
            .spawn()
            .map(|_| ())
            .map_err(|source| PlatformError::Spawn {
                program: PathBuf::from("cmd"),
                source,
            })
    }
}

/// 从注册表找 Steam 根目录：先 HKCU 的 SteamPath，再 HKLM 的 InstallPath。
fn steam_root_from_registry() -> Result<Option<PathBuf>, PlatformError> {
    let candidates = [
        (
            HKEY_CURRENT_USER,
            "Software\\Valve\\Steam",
            "HKCU\\Software\\Valve\\Steam",
            "SteamPath",
        ),
        (
            HKEY_LOCAL_MACHINE,
            "SOFTWARE\\WOW6432Node\\Valve\\Steam",
            "HKLM\\SOFTWARE\\WOW6432Node\\Valve\\Steam",
            "InstallPath",
        ),
    ];
    for (hive, key_path, key_display, value_name) in candidates {
        if let Some(value) = read_registry_string(hive, key_path, key_display, value_name)? {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Ok(Some(PathBuf::from(trimmed)));
            }
        }
    }
    Ok(None)
}

/// 读注册表字符串值；键或值不存在时返回 None，其它错误包装成 PlatformError::Registry。
fn read_registry_string(
    hive: HKEY,
    key_path: &str,
    key_display: &str,
    value_name: &str,
) -> Result<Option<String>, PlatformError> {
    let root = RegKey::predef(hive);
    let key = match root.open_subkey(key_path) {
        Ok(key) => key,
        Err(source) if source.kind() == ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(PlatformError::Registry {
                key: key_display.to_owned(),
                value: value_name.to_owned(),
                source,
            });
        }
    };
    match key.get_value::<String, _>(value_name) {
        Ok(value) => Ok(Some(value)),
        Err(source) if source.kind() == ErrorKind::NotFound => Ok(None),
        Err(source) => Err(PlatformError::Registry {
            key: key_display.to_owned(),
            value: value_name.to_owned(),
            source,
        }),
    }
}

/// 在 PATH 里找可执行文件；Windows 的 PATH 用分号分隔，split_paths 负责拆开。
fn find_on_path(executable_name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(executable_name))
        .find(|candidate| candidate.is_file())
}

/// 运行 me3 --version 并解析版本；失败时返回 None。
fn probe_me3_version(executable: &Path) -> Option<String> {
    let output = Command::new(executable)
        .arg("--version")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_version_output(&String::from_utf8_lossy(&output.stdout))
}

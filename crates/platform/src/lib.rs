//! 平台抽象。
//!
//! 需求把五件事收进一个 `Platform` trait：Steam 路径探测、存档目录、协议注册、进程检测、启动 me3。
//! Windows 是目标平台；[`FixturePlatform`] 在临时目录里造出假的 Steam 库、存档目录和 me3，
//! 让同一套流程在 macOS 和 CI 上也能跑通。
//!
//! 这一层只回答"在哪里、怎么调"，不做业务判断，也不管理进程的生命周期。
#![forbid(unsafe_code)]

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use thiserror::Error;

/// 《黑夜君临》的 Steam App ID。
pub const NIGHTREIGN_APP_ID: u32 = 2622380;
/// 可执行文件相对安装目录的路径（与 me3 的定义一致）。
pub const NIGHTREIGN_EXECUTABLE: &str = "Game/nightreign.exe";
/// me3 安装程序写入的注册表键（当前用户）。
pub const ME3_REGISTRY_KEY: &str = r"Software\garyttierney\me3";

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("找不到用户的数据目录（APPDATA 或 LOCALAPPDATA）")]
    NoUserDir,
    #[error("无法读取注册表 {key} 的 {value}：{source}")]
    Registry {
        key: String,
        value: String,
        #[source]
        source: std::io::Error,
    },
    #[error("无法读取 {path}：{source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{path} 的格式不对：{reason}")]
    Format { path: PathBuf, reason: String },
    #[error("无法启动 {program}：{source}")]
    Spawn {
        program: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("当前平台（{0}）不支持这个操作")]
    Unsupported(&'static str),
    #[error("{0}")]
    Other(String),
}

/// 找到的游戏安装。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameInstall {
    /// 安装根目录，例如 `…/steamapps/common/ELDEN RING NIGHTREIGN`。
    pub root: PathBuf,
    /// 可执行文件，`root` 下的 `Game/nightreign.exe`。
    pub executable: PathBuf,
    /// Steam 的 `appmanifest_2622380.acf`，游戏版本从它里面读。
    pub appmanifest: PathBuf,
}

/// 一个 Steam 账号的存档目录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveAccount {
    /// 目录名，即 SteamID64。
    pub steam_id: String,
    pub dir: PathBuf,
    /// 目录里是否有原版存档 `NR0000.sl2`。
    pub has_vanilla_save: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Me3Install {
    pub executable: PathBuf,
    /// `me3 --version` 的结果，例如 `0.14.0`；读不到时为 `None`。
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LaunchOptions {
    /// 给 me3 传 `--diagnostics`。
    pub diagnostics: bool,
}

pub trait Platform: Send + Sync {
    /// 平台名，用于日志和界面展示。
    fn name(&self) -> &'static str;

    /// 本程序自己的数据目录（放备份、库、缓存），不应在 Steam 云同步范围内。
    fn app_data_dir(&self) -> Result<PathBuf, PlatformError>;

    /// 在各个 Steam 库里找游戏；没装或找不到时返回 `Ok(None)`。
    fn locate_game(&self) -> Result<Option<GameInstall>, PlatformError>;

    /// 游戏版本：Steam `appmanifest` 里的 `buildid`。
    ///
    /// 不用游戏内版本号（如 1.03.5）：它与 build id 的对应关系没有公开表，
    /// 而 build id 同一更新在所有机器上相同，读不到时返回 `Ok(None)`。
    fn game_version(&self, game: &GameInstall) -> Result<Option<String>, PlatformError>;

    /// 存档根目录。即使游戏还没创建存档，也能提示用户到哪里查看。
    fn save_root(&self) -> Option<PathBuf> {
        None
    }

    /// Steam 客户端报告的当前账号，未登录或读不到时不猜测上次登录的用户。
    fn active_steam_id(&self) -> Option<String> {
        None
    }

    /// 存档根目录下按 Steam 账号分开的存档目录。
    fn save_accounts(&self) -> Result<Vec<SaveAccount>, PlatformError>;

    /// 安装版只用随包的 me3。开发环境未指定内置目录时可使用系统安装。
    fn uses_bundled_me3(&self) -> bool {
        false
    }

    /// 读取加载器的位置和版本，不启动游戏。
    fn locate_me3(&self) -> Result<Option<Me3Install>, PlatformError>;

    /// 游戏进程是否在运行。
    fn is_game_running(&self) -> Result<bool, PlatformError>;

    /// 组装启动 me3 的命令行：`me3 launch -p <profile>`。
    ///
    /// 只组装，不启动；进程由上层管理。
    fn me3_command(
        &self,
        me3: &Me3Install,
        profile: &Path,
        options: &LaunchOptions,
    ) -> Result<Command, PlatformError>;

    /// 把 `<scheme>://` 注册到本程序（当前用户，不需要管理员权限）。
    fn register_url_scheme(&self, scheme: &str) -> Result<(), PlatformError>;

    /// 用系统默认浏览器打开链接。
    fn open_url(&self, url: &str) -> Result<(), PlatformError>;
}

#[cfg(any(windows, test))]
mod bundled_me3;
mod valve;

pub mod fixture;

#[cfg(target_os = "windows")]
pub mod windows;

pub use fixture::FixturePlatform;

#[cfg(target_os = "windows")]
pub use windows::WindowsPlatform;

//! 夹具平台：在给定根目录里造出假的 Steam 库、存档目录和 me3。
//!
//! 夹具不是直接返回硬编码答案：它在磁盘上写下真实的 VDF/ACF 文件和可执行的假 me3，
//! 然后和 Windows 实现走同一套解析与扫描代码。这样在 macOS 和 CI 上也能检验平台层。

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, MutexGuard,
    },
};

use nightferry_domain::VANILLA_SAVE;

use crate::{
    valve::{
        find_game_in_libraries, libraries_from_steam_root, read_game_version,
        scan_save_accounts,
    },
    GameInstall, LaunchOptions, Me3Install, Platform, PlatformError, SaveAccount,
    NIGHTREIGN_APP_ID, NIGHTREIGN_EXECUTABLE,
};

/// 夹具里假存档账号的 SteamID。
const FIXTURE_STEAM_ID: &str = "76561198000000000";
/// 夹具写进 appmanifest 的 buildid。
pub const FIXTURE_BUILD_ID: &str = "17890123";
/// 假 me3 报告的版本。
pub const FIXTURE_ME3_VERSION: &str = "0.14.0";
/// 游戏在夹具里的安装目录名。
const FIXTURE_INSTALL_DIR: &str = "ELDEN RING NIGHTREIGN";
/// 调用日志的文件名。
const INVOCATION_LOG: &str = "me3-invocations.log";
/// 假 me3 的文件名：Unix 是 me3，Windows 是 me3.cmd。
#[cfg(not(windows))]
const ME3_FILE_NAME: &str = "me3";
#[cfg(windows)]
const ME3_FILE_NAME: &str = "me3.cmd";

/// 在临时目录里造出一套完整的假环境。
#[derive(Debug)]
pub struct FixturePlatform {
    root: PathBuf,
    me3_path: PathBuf,
    game_running: AtomicBool,
    schemes: Mutex<Vec<String>>,
    urls: Mutex<Vec<String>>,
}

impl FixturePlatform {
    /// 在 root 下创建目录树并写入假 Steam 库、假存档、假 me3 和本程序数据目录。
    pub fn new(root: PathBuf) -> Result<Self, PlatformError> {
        let steam_root = root.join("steam");
        let steamapps = steam_root.join("steamapps");
        let install_root = steamapps.join("common").join(FIXTURE_INSTALL_DIR);
        let executable = install_root.join(NIGHTREIGN_EXECUTABLE);
        let log_path = root.join(INVOCATION_LOG);
        let me3_path = root.join("bin").join(ME3_FILE_NAME);

        // 清掉上一次运行留下的调用日志，保证 invocations() 从空开始。
        match std::fs::remove_file(&log_path) {
            Ok(()) => {}
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => {
                return Err(PlatformError::Other(format!(
                    "无法清理 {}：{source}",
                    log_path.display()
                )));
            }
        }

        // 本程序自己的数据目录。
        create_dir(&root.join("data"))?;

        // 假的 Steam 库清单：一条指向 root/steam 的记录，并带一条注释。
        let library_folders = format!(
            "// 由 FixturePlatform 生成的假 Steam 库清单\n\
             \"libraryfolders\"\n\
             {{\n\
             \t\"0\"\n\
             \t{{\n\
             \t\t\"path\"\t\t\"{steam_root}\"\n\
             \t\t\"label\"\t\t\"\"\n\
             \t\t\"apps\"\n\
             \t\t{{\n\
             \t\t\t\"{appid}\"\t\t\"1\"\n\
             \t\t}}\n\
             \t}}\n\
             }}\n",
            steam_root = vdf_escape(&steam_root.to_string_lossy()),
            appid = NIGHTREIGN_APP_ID,
        );
        write_bytes(
            &steamapps.join("libraryfolders.vdf"),
            library_folders.as_bytes(),
        )?;

        // 假的 appmanifest（ACF），带 buildid 和 installdir。
        let app_manifest = format!(
            "// 由 FixturePlatform 生成的假 appmanifest\n\
             \"AppState\"\n\
             {{\n\
             \t\"appid\"\t\t\"{appid}\"\n\
             \t\"Universe\"\t\t\"1\"\n\
             \t\"name\"\t\t\"{install_dir}\"\n\
             \t\"StateFlags\"\t\"4\"\n\
             \t\"installdir\"\t\"{install_dir}\"\n\
             \t\"buildid\"\t\t\"{build_id}\"\n\
             \t\"SizeOnDisk\"\t\"0\"\n\
             }}\n",
            appid = NIGHTREIGN_APP_ID,
            install_dir = FIXTURE_INSTALL_DIR,
            build_id = FIXTURE_BUILD_ID,
        );
        write_bytes(
            &steamapps.join(format!("appmanifest_{NIGHTREIGN_APP_ID}.acf")),
            app_manifest.as_bytes(),
        )?;

        // 空的可执行文件，locate_game 靠它判断是否装好。
        write_bytes(&executable, b"")?;

        // 原版存档。
        let save_path = root
            .join("appdata")
            .join("Nightreign")
            .join(FIXTURE_STEAM_ID)
            .join(VANILLA_SAVE);
        write_bytes(&save_path, b"NR0000-fixture-save\x00\x01\x02\x03")?;

        // 假 me3。
        write_fake_me3(&me3_path, &log_path)?;

        Ok(Self {
            root,
            me3_path,
            game_running: AtomicBool::new(false),
            schemes: Mutex::new(Vec::new()),
            urls: Mutex::new(Vec::new()),
        })
    }

    /// 夹具的根目录。
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 设置游戏进程是否在运行的模拟状态。
    pub fn set_game_running(&self, running: bool) {
        self.game_running.store(running, Ordering::SeqCst);
    }

    /// 读回假 me3 记下的调用记录，每行一次调用（参数以空格连接）。
    pub fn invocations(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.root.join(INVOCATION_LOG)).unwrap_or_default();
        text.lines()
            .map(|line| line.trim_end_matches('\r').to_owned())
            .filter(|line| !line.is_empty())
            .collect()
    }

    /// 已注册过的协议，按首次注册顺序排列。
    pub fn registered_schemes(&self) -> Vec<String> {
        self.lock_schemes().clone()
    }

    /// 已请求打开过的链接，按请求顺序排列。
    pub fn opened_urls(&self) -> Vec<String> {
        self.lock_urls().clone()
    }

    /// 往第一个存档账号目录里写一个文件。
    pub fn write_save(&self, file_name: &str, bytes: &[u8]) -> Result<(), PlatformError> {
        let first = self
            .save_accounts()?
            .into_iter()
            .next()
            .ok_or_else(|| PlatformError::Other("夹具里没有存档账号目录".to_owned()))?;
        write_bytes(&first.dir.join(file_name), bytes)
    }

    fn lock_schemes(&self) -> MutexGuard<'_, Vec<String>> {
        self.schemes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_urls(&self) -> MutexGuard<'_, Vec<String>> {
        self.urls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Platform for FixturePlatform {
    fn name(&self) -> &'static str {
        "fixture"
    }

    fn app_data_dir(&self) -> Result<PathBuf, PlatformError> {
        Ok(self.root.join("data"))
    }

    fn locate_game(&self) -> Result<Option<GameInstall>, PlatformError> {
        let steam_root = self.root.join("steam");
        let libraries = libraries_from_steam_root(&steam_root)?;
        find_game_in_libraries(&libraries)
    }

    fn game_version(&self, game: &GameInstall) -> Result<Option<String>, PlatformError> {
        read_game_version(&game.appmanifest)
    }

    fn save_root(&self) -> Option<PathBuf> {
        Some(self.root.join("appdata").join("Nightreign"))
    }

    fn save_accounts(&self) -> Result<Vec<SaveAccount>, PlatformError> {
        scan_save_accounts(&self.save_root().expect("夹具存档目录"))
    }

    fn locate_me3(&self) -> Result<Option<Me3Install>, PlatformError> {
        if !self.me3_path.is_file() {
            return Ok(None);
        }
        let version = probe_me3_version(&self.me3_path);
        Ok(Some(Me3Install {
            executable: self.me3_path.clone(),
            version,
        }))
    }

    fn is_game_running(&self) -> Result<bool, PlatformError> {
        Ok(self.game_running.load(Ordering::SeqCst))
    }

    fn me3_command(
        &self,
        me3: &Me3Install,
        profile: &Path,
        options: &LaunchOptions,
    ) -> Result<Command, PlatformError> {
        let mut args: Vec<OsString> = vec![
            OsString::from("launch"),
            OsString::from("-p"),
            profile.as_os_str().to_os_string(),
        ];
        if options.diagnostics {
            args.push(OsString::from("--diagnostics"));
        }

        #[cfg(unix)]
        {
            // /bin/sh -c 的 $0 是假 me3 脚本，$@ 是追加的参数。
            let mut command = Command::new("/bin/sh");
            command
                .arg("-c")
                .arg("exec \"$0\" \"$@\"")
                .arg(&me3.executable)
                .args(&args);
            Ok(command)
        }
        #[cfg(windows)]
        {
            let mut command = Command::new("cmd");
            command.arg("/C").arg(&me3.executable).args(&args);
            Ok(command)
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (me3, args);
            Err(PlatformError::Unsupported("fixture 的 me3_command"))
        }
    }

    fn register_url_scheme(&self, scheme: &str) -> Result<(), PlatformError> {
        let mut schemes = self.lock_schemes();
        // 和 Windows 注册表一样，协议名不区分大小写，重复注册不重复记录。
        if !schemes
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(scheme))
        {
            schemes.push(scheme.to_owned());
        }
        Ok(())
    }

    fn open_url(&self, url: &str) -> Result<(), PlatformError> {
        self.lock_urls().push(url.to_owned());
        Ok(())
    }
}

/// 从 me3 --version 输出里取版本号：第一个以数字开头的词。
///
/// 例如 "me3 0.14.0" 得到 Some("0.14.0")；没有这样的词时返回 None。
pub(crate) fn parse_version_output(output: &str) -> Option<String> {
    output
        .split_whitespace()
        .find(|word| word.starts_with(|ch: char| ch.is_ascii_digit()))
        .map(str::to_owned)
}

fn create_dir(path: &Path) -> Result<(), PlatformError> {
    std::fs::create_dir_all(path).map_err(|source| {
        PlatformError::Other(format!("无法创建目录 {}：{source}", path.display()))
    })
}

fn write_bytes(path: &Path, bytes: &[u8]) -> Result<(), PlatformError> {
    if let Some(parent) = path.parent() {
        create_dir(parent)?;
    }
    std::fs::write(path, bytes)
        .map_err(|source| PlatformError::Other(format!("无法写入 {}：{source}", path.display())))
}

fn vdf_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(unix)]
fn sh_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

#[cfg(unix)]
fn write_fake_me3(path: &Path, log_path: &Path) -> Result<(), PlatformError> {
    use std::os::unix::fs::PermissionsExt;

    let script = format!(
        "#!/bin/sh\n\
         # FixturePlatform 生成的假 me3：--version 打印版本，其它调用记入日志后以 0 退出。\n\
         if [ \"$1\" = \"--version\" ]; then\n\
         \tprintf '%s\\n' 'me3 {version}'\n\
         \texit 0\n\
         fi\n\
         printf '%s\\n' \"$*\" >> {log}\n\
         exit 0\n",
        version = FIXTURE_ME3_VERSION,
        log = sh_single_quote(&log_path.to_string_lossy()),
    );
    write_bytes(path, script.as_bytes())?;
    let mut permissions = std::fs::metadata(path)
        .map_err(|source| PlatformError::Other(format!("无法读取 {}：{source}", path.display())))?
        .permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(path, permissions)
        .map_err(|source| PlatformError::Other(format!("无法设置权限 {}：{source}", path.display())))
}

#[cfg(not(unix))]
fn write_fake_me3(path: &Path, log_path: &Path) -> Result<(), PlatformError> {
    let script = format!(
        "@echo off\r\n\
         rem FixturePlatform fake me3\r\n\
         if \"%~1\"==\"--version\" (\r\n\
         \techo me3 {version}\r\n\
         \texit /b 0\r\n\
         )\r\n\
         >>\"{log}\" echo %*\r\n\
         exit /b 0\r\n",
        version = FIXTURE_ME3_VERSION,
        log = log_path.display(),
    );
    write_bytes(path, script.as_bytes())
}

#[cfg(windows)]
fn probe_me3_version(executable: &Path) -> Option<String> {
    let output = Command::new("cmd")
        .arg("/C")
        .arg(executable)
        .arg("--version")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_version_output(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(not(windows))]
fn probe_me3_version(executable: &Path) -> Option<String> {
    let output = Command::new(executable).arg("--version").output().ok()?;
    if !output.status.success() {
        return None;
    }
    parse_version_output(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::atomic::AtomicU64,
        time::{SystemTime, UNIX_EPOCH},
    };

    fn temp_root(label: &str) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("系统时间")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "nightferry-platform-{label}-{}-{sequence}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("创建临时目录");
        dir
    }

    fn write_file(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("创建目录");
        }
        std::fs::write(path, bytes).expect("写文件");
    }

    #[test]
    fn new_creates_expected_fixture_tree() {
        let root = temp_root("tree");
        let platform = FixturePlatform::new(root.clone()).expect("建夹具");
        assert_eq!(platform.name(), "fixture");
        assert_eq!(platform.app_data_dir().expect("数据目录"), root.join("data"));
        assert!(root.join("data").is_dir());
        assert!(root.join("steam/steamapps/libraryfolders.vdf").is_file());
        assert!(root.join("steam/steamapps/appmanifest_2622380.acf").is_file());
        assert!(
            root.join("steam/steamapps/common/ELDEN RING NIGHTREIGN/Game/nightreign.exe")
                .is_file()
        );
        assert!(
            root.join("appdata/Nightreign/76561198000000000/NR0000.sl2")
                .is_file()
        );
        assert!(root.join("bin").join(ME3_FILE_NAME).is_file());
    }

    #[test]
    fn locate_game_reads_vdf_and_acf_from_disk() {
        let root = temp_root("locate");
        let platform = FixturePlatform::new(root.clone()).expect("建夹具");
        let game = platform.locate_game().expect("定位").expect("已安装");
        let install_root = root.join("steam/steamapps/common/ELDEN RING NIGHTREIGN");
        assert_eq!(game.root, install_root);
        assert_eq!(game.executable, install_root.join("Game/nightreign.exe"));
        assert_eq!(
            game.appmanifest,
            root.join("steam/steamapps/appmanifest_2622380.acf")
        );
        assert_eq!(
            platform.game_version(&game).expect("版本"),
            Some(FIXTURE_BUILD_ID.to_owned())
        );
    }

    #[test]
    fn locate_game_follows_libraryfolders_vdf() {
        let root = temp_root("library");
        let platform = FixturePlatform::new(root.clone()).expect("建夹具");

        // 把安装搬到第二个库，并改写 libraryfolders.vdf 与 appmanifest。
        let library2 = root.join("steam-library-2");
        let steamapps2 = library2.join("steamapps");
        let moved_root = steamapps2.join("common/ELDEN RING NIGHTREIGN");
        write_file(&moved_root.join("Game/nightreign.exe"), b"");
        write_file(
            &steamapps2.join("appmanifest_2622380.acf"),
            b"\"AppState\"\n{\n\t\"installdir\"\t\"ELDEN RING NIGHTREIGN\"\n\t\"buildid\"\t\t\"98765432\"\n}\n",
        );
        std::fs::remove_dir_all(root.join("steam/steamapps/common/ELDEN RING NIGHTREIGN"))
            .expect("删除原安装目录");
        std::fs::remove_file(root.join("steam/steamapps/appmanifest_2622380.acf"))
            .expect("删除原 appmanifest");
        let library2_text = library2.to_string_lossy();
        write_file(
            &root.join("steam/steamapps/libraryfolders.vdf"),
            format!(
                "// 指向第二个库\n\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\"{}\"\n\t}}\n}}\n",
                vdf_escape(&library2_text)
            )
            .as_bytes(),
        );

        let moved = platform
            .locate_game()
            .expect("定位")
            .expect("第二个库里的安装");
        assert_eq!(moved.root, moved_root);
        assert_eq!(
            platform.game_version(&moved).expect("版本"),
            Some("98765432".to_owned())
        );
    }

    #[test]
    fn locate_game_requires_executable_and_valid_vdf() {
        let root = temp_root("no-exe");
        let platform = FixturePlatform::new(root.clone()).expect("建夹具");
        let game = platform.locate_game().expect("定位").expect("已安装");
        std::fs::remove_file(&game.executable).expect("删除 exe");
        assert_eq!(platform.locate_game().expect("定位"), None);

        write_file(
            &root.join("steam/steamapps/libraryfolders.vdf"),
            b"\"libraryfolders\" { \"0\" ",
        );
        assert!(matches!(
            platform.locate_game(),
            Err(PlatformError::Format { .. })
        ));
    }

    #[test]
    fn game_version_reads_buildid_from_appmanifest() {
        let root = temp_root("version");
        let platform = FixturePlatform::new(root.clone()).expect("建夹具");
        let game = platform.locate_game().expect("定位").expect("已安装");

        // 改写 appmanifest 里的 buildid，确认版本真的从文件读出来。
        write_file(
            &game.appmanifest,
            b"\"AppState\"\n{\n\t\"installdir\"\t\"ELDEN RING NIGHTREIGN\"\n\t\"buildid\"\t\t\"99887766\"\n}\n",
        );
        assert_eq!(
            platform.game_version(&game).expect("版本"),
            Some("99887766".to_owned())
        );

        // appmanifest 不存在时版本是 None，而不是报错。
        std::fs::remove_file(&game.appmanifest).expect("删除 appmanifest");
        assert_eq!(platform.game_version(&game).expect("版本"), None);
    }

    #[test]
    fn save_accounts_only_scans_steam_id_directories() {
        let root = temp_root("saves");
        let platform = FixturePlatform::new(root.clone()).expect("建夹具");
        let saves_root = root.join("appdata/Nightreign");

        assert_eq!(platform.save_root().as_ref(), Some(&saves_root));
        write_file(&saves_root.join("NotAUser/NR0000.sl2"), b"x");
        write_file(&saves_root.join("20261224/NR0000.sl2"), b"x");
        write_file(&saves_root.join("00000000000000000/NR0000.sl2"), b"x");
        write_file(&saves_root.join("76561198000000002"), b"x");
        #[cfg(unix)]
        std::os::unix::fs::symlink(saves_root.join(FIXTURE_STEAM_ID), saves_root.join("76561198000000003"))
            .expect("模拟指向另一个账号的链接");
        let accounts = platform.save_accounts().expect("扫描");
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].steam_id, FIXTURE_STEAM_ID);
        assert_eq!(accounts[0].dir, saves_root.join(FIXTURE_STEAM_ID));
        assert!(accounts[0].has_vanilla_save);

        // 新建一个没有原版存档的数字账号目录。
        std::fs::create_dir_all(saves_root.join("76561198000000001")).expect("建目录");
        let accounts = platform.save_accounts().expect("扫描");
        let ids: Vec<&str> = accounts.iter().map(|a| a.steam_id.as_str()).collect();
        assert_eq!(ids, [FIXTURE_STEAM_ID, "76561198000000001"]);
        assert!(accounts[0].has_vanilla_save);
        assert!(!accounts[1].has_vanilla_save);

        // write_save 写入第一个账号目录。
        platform
            .write_save("NRP4B238E-01.sl2", b"modded-save")
            .expect("写存档");
        assert_eq!(
            std::fs::read(saves_root.join(FIXTURE_STEAM_ID).join("NRP4B238E-01.sl2"))
                .expect("读存档"),
            b"modded-save"
        );
    }

    #[test]
    fn me3_command_runs_fake_me3_and_logs_invocations() {
        let root = temp_root("me3");
        let platform = FixturePlatform::new(root.clone()).expect("建夹具");
        let me3 = platform.locate_me3().expect("定位 me3").expect("夹具带 me3");
        assert_eq!(me3.executable, root.join("bin").join(ME3_FILE_NAME));
        assert_eq!(me3.version.as_deref(), Some("0.14.0"));
        assert!(platform.invocations().is_empty());

        let profile = root.join("packs/demo/profile.me3");
        std::fs::create_dir_all(profile.parent().expect("父目录")).expect("建目录");
        std::fs::write(&profile, "[profile]\n").expect("写 profile");

        let output = platform
            .me3_command(&me3, &profile, &LaunchOptions { diagnostics: true })
            .expect("组装命令")
            .output()
            .expect("启动假 me3");
        assert!(output.status.success(), "假 me3 应以 0 退出");
        let first = format!("launch -p {} --diagnostics", profile.display());
        assert_eq!(platform.invocations(), vec![first.clone()]);

        let output = platform
            .me3_command(&me3, &profile, &LaunchOptions::default())
            .expect("组装命令")
            .output()
            .expect("启动假 me3");
        assert!(output.status.success(), "假 me3 应以 0 退出");
        let second = format!("launch -p {}", profile.display());
        assert_eq!(platform.invocations(), vec![first, second]);
    }

    #[test]
    fn url_scheme_registration_is_idempotent_and_urls_are_recorded() {
        let root = temp_root("urls");
        let platform = FixturePlatform::new(root).expect("建夹具");

        platform.register_url_scheme("nightferry").expect("首次注册");
        platform.register_url_scheme("nightferry").expect("重复注册");
        assert_eq!(platform.registered_schemes(), vec!["nightferry"]);

        platform.register_url_scheme("nxm").expect("第二个协议");
        assert_eq!(platform.registered_schemes(), vec!["nightferry", "nxm"]);

        platform.open_url("https://example.com/a").expect("打开链接");
        platform.open_url("http://example.com/b").expect("打开链接");
        assert_eq!(
            platform.opened_urls(),
            vec!["https://example.com/a", "http://example.com/b"]
        );
    }

    #[test]
    fn is_game_running_follows_internal_flag() {
        let platform = FixturePlatform::new(temp_root("running")).expect("建夹具");
        assert!(!platform.is_game_running().expect("查询"));
        platform.set_game_running(true);
        assert!(platform.is_game_running().expect("查询"));
        platform.set_game_running(false);
        assert!(!platform.is_game_running().expect("查询"));
    }

    #[test]
    fn version_output_parser_takes_first_word_starting_with_digit() {
        assert_eq!(parse_version_output("me3 0.14.0\n").as_deref(), Some("0.14.0"));
        // 没有以数字开头的词时返回 None
        assert_eq!(parse_version_output("me3 v0.14.0").as_deref(), None);
        assert_eq!(
            parse_version_output("me3 version 1.2.3 extra").as_deref(),
            Some("1.2.3")
        );
        assert_eq!(parse_version_output(""), None);
    }
}

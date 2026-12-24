//! Valve 文本键值格式（VDF / ACF）的解析器，以及 Steam 目录扫描的共用逻辑。
//!
//! Steam 的 libraryfolders.vdf、appmanifest_*.acf 都是 Valve KeyValues 文本：
//! "key" "value" 或者 "key" { ... }，支持 // 行注释。parse 把它解析成 VdfObject 树；
//! parse_library_folders、parse_app_manifest 在它之上取出 Steam 需要的字段。
//! 夹具和 Windows 实现共用这一套代码，所以夹具真的在检验解析逻辑。

use std::{
    fmt,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use nightferry_domain::VANILLA_SAVE;

use crate::{
    GameInstall, PlatformError, SaveAccount, NIGHTREIGN_APP_ID, NIGHTREIGN_EXECUTABLE,
};

/// 一个 VDF/ACF 对象：有序的键值列表。
///
/// 保留原始顺序，重复键以后写入的为准（VdfObject::get 反向查找）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VdfObject {
    entries: Vec<(String, VdfValue)>,
}

/// 一个键对应的值：字符串或嵌套对象。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VdfValue {
    String(String),
    Object(VdfObject),
}

impl VdfObject {
    /// 按键取节点，键不区分 ASCII 大小写，重复键取最后一个。
    pub fn get(&self, key: &str) -> Option<&VdfValue> {
        self.entries
            .iter()
            .rev()
            .find(|(name, _)| name.eq_ignore_ascii_case(key))
            .map(|(_, value)| value)
    }

    /// 按键取字符串值；键不存在或对应的是对象时返回 None。
    pub fn get_str(&self, key: &str) -> Option<&str> {
        match self.get(key) {
            Some(VdfValue::String(value)) => Some(value.as_str()),
            _ => None,
        }
    }

    /// 按键取嵌套对象；键不存在或对应的是字符串时返回 None。
    pub fn get_object(&self, key: &str) -> Option<&VdfObject> {
        match self.get(key) {
            Some(VdfValue::Object(object)) => Some(object),
            _ => None,
        }
    }

    /// 按原始顺序遍历所有键值。
    pub fn entries(&self) -> &[(String, VdfValue)] {
        &self.entries
    }

}

/// 解析失败的位置与原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// 从 1 开始的行号。
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "第 {} 行：{}", self.line, self.message)
    }
}

impl std::error::Error for ParseError {}

/// 解析一份 VDF/ACF 文本；顶层是隐式对象。
pub fn parse(input: &str) -> Result<VdfObject, ParseError> {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    Parser::new(input).parse_object(false)
}

/// 解析 libraryfolders.vdf，返回所有库根目录（不含 Steam 根目录本身）。
///
/// 同时支持新旧两种布局：
///
/// - 新格式："0" { "path" "D:\\SteamLibrary" ... }
/// - 旧格式："1" "D:\\SteamLibrary"
///
/// 缺少 libraryfolders 对象时返回空列表；缺 path 的条目被跳过。
pub fn parse_library_folders(text: &str) -> Result<Vec<PathBuf>, ParseError> {
    let root = parse(text)?;
    let Some(folders) = root.get_object("libraryfolders") else {
        return Ok(Vec::new());
    };
    let mut paths = Vec::new();
    for (key, value) in folders.entries() {
        let path = match value {
            VdfValue::Object(object) => object.get_str("path"),
            VdfValue::String(path) if key.parse::<u32>().is_ok() => Some(path.as_str()),
            VdfValue::String(_) => None,
        };
        if let Some(path) = path {
            let path = PathBuf::from(path);
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    Ok(paths)
}

/// 从 appmanifest_*.acf 里取出的字段；缺字段时为 None。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppManifest {
    pub appid: Option<String>,
    pub name: Option<String>,
    pub installdir: Option<String>,
    pub buildid: Option<String>,
}

/// 解析一份 appmanifest_*.acf。
///
/// 没有 AppState 对象时视为所有字段都缺失，而不是语法错误。
pub fn parse_app_manifest(text: &str) -> Result<AppManifest, ParseError> {
    let root = parse(text)?;
    let Some(state) = root.get_object("AppState") else {
        return Ok(AppManifest::default());
    };
    Ok(AppManifest {
        appid: state.get_str("appid").map(str::to_owned),
        name: state.get_str("name").map(str::to_owned),
        installdir: state.get_str("installdir").map(str::to_owned),
        buildid: state.get_str("buildid").map(str::to_owned),
    })
}

/// 从磁盘读取并解析 libraryfolders.vdf。
pub fn read_library_folders(path: &Path) -> Result<Vec<PathBuf>, PlatformError> {
    let text = read_text(path)?;
    parse_library_folders(&text).map_err(|err| PlatformError::Format {
        path: path.to_path_buf(),
        reason: err.to_string(),
    })
}

/// 从磁盘读取并解析 appmanifest_*.acf。
pub fn read_app_manifest(path: &Path) -> Result<AppManifest, PlatformError> {
    let text = read_text(path)?;
    parse_app_manifest(&text).map_err(|err| PlatformError::Format {
        path: path.to_path_buf(),
        reason: err.to_string(),
    })
}

/// 读取 appmanifest 里的 buildid；文件不存在或缺少字段时返回 Ok(None)。
pub fn read_game_version(appmanifest: &Path) -> Result<Option<String>, PlatformError> {
    match read_app_manifest(appmanifest) {
        Ok(manifest) => Ok(manifest.buildid),
        Err(PlatformError::Read { source, .. }) if source.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn read_text(path: &Path) -> Result<String, PlatformError> {
    std::fs::read_to_string(path).map_err(|source| PlatformError::Read {
        path: path.to_path_buf(),
        source,
    })
}

/// 从 Steam 根目录得到所有要检查的库：根目录自己加上 libraryfolders.vdf 里列出的目录。
///
/// libraryfolders.vdf 不存在时只检查 Steam 根目录；文件存在但格式坏掉时返回错误。
pub fn libraries_from_steam_root(steam_root: &Path) -> Result<Vec<PathBuf>, PlatformError> {
    let mut libraries = vec![steam_root.to_path_buf()];
    let folders_file = steam_root.join("steamapps").join("libraryfolders.vdf");
    match read_library_folders(&folders_file) {
        Ok(paths) => {
            for path in paths {
                if !libraries.contains(&path) {
                    libraries.push(path);
                }
            }
        }
        Err(PlatformError::Read { source, .. }) if source.kind() == ErrorKind::NotFound => {
            tracing::debug!(
                path = %folders_file.display(),
                "没有 libraryfolders.vdf，只检查 Steam 根目录"
            );
        }
        Err(err) => return Err(err),
    }
    Ok(libraries)
}

/// 在所有库里找《黑夜君临》的安装：读 appmanifest_2622380.acf 的 installdir，
/// 并确认 steamapps/common/<installdir>/Game/nightreign.exe 存在。
pub fn find_game_in_libraries(
    libraries: &[PathBuf],
) -> Result<Option<GameInstall>, PlatformError> {
    for library in libraries {
        let steamapps = library.join("steamapps");
        let appmanifest = steamapps.join(format!("appmanifest_{NIGHTREIGN_APP_ID}.acf"));
        let manifest = match read_app_manifest(&appmanifest) {
            Ok(manifest) => manifest,
            Err(PlatformError::Read { source, .. }) if source.kind() == ErrorKind::NotFound => {
                continue;
            }
            Err(err) => return Err(err),
        };
        let Some(installdir) = manifest.installdir.as_deref() else {
            tracing::warn!(path = %appmanifest.display(), "appmanifest 缺少 installdir");
            continue;
        };
        let root = steamapps.join("common").join(installdir);
        let executable = root.join(NIGHTREIGN_EXECUTABLE);
        if executable.is_file() {
            return Ok(Some(GameInstall {
                root,
                executable,
                appmanifest,
            }));
        }
        tracing::debug!(path = %executable.display(), "appmanifest 指向的可执行文件不存在");
    }
    Ok(None)
}

/// 公开 Steam 网络的个人账号（桌面实例）。低 32 位是 ActiveUser 中的账号 ID。
const STEAM_ID_BASE: u64 = 76_561_197_960_265_728;

#[cfg(any(windows, test))]
pub fn steam_id64(account_id: u32) -> Option<String> {
    (account_id != 0).then(|| (STEAM_ID_BASE + u64::from(account_id)).to_string())
}

fn is_steam_id64(name: &str) -> bool {
    name.len() == 17
        && name.parse::<u64>().is_ok_and(|id| {
            (STEAM_ID_BASE + 1..=STEAM_ID_BASE + u64::from(u32::MAX)).contains(&id)
        })
}

/// 扫描存档根目录（Nightreign），仅列出个人 SteamID64 目录并按 SteamID 排序。
///
/// 根目录不存在时返回空列表；has_vanilla_save 表示目录里是否有 NR0000.sl2。
pub fn scan_save_accounts(saves_root: &Path) -> Result<Vec<SaveAccount>, PlatformError> {
    let entries = match std::fs::read_dir(saves_root) {
        Ok(entries) => entries,
        Err(source) if source.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(PlatformError::Read {
                path: saves_root.to_path_buf(),
                source,
            });
        }
    };
    let mut accounts = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| PlatformError::Read {
            path: saves_root.to_path_buf(),
            source,
        })?;
        let file_type = entry.file_type().map_err(|source| PlatformError::Read {
            path: entry.path(),
            source,
        })?;
        if !file_type.is_dir() {
            continue;
        }
        let Ok(steam_id) = entry.file_name().into_string() else {
            continue;
        };
        if !is_steam_id64(&steam_id) {
            continue;
        }
        // 目录联接也可能指向其他账号，不能作为本账号的存档位置。
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
            let metadata = entry.metadata().map_err(|source| PlatformError::Read {
                path: entry.path(),
                source,
            })?;
            if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                continue;
            }
        }
        let dir = entry.path();
        let has_vanilla_save = dir.join(VANILLA_SAVE).is_file();
        accounts.push(SaveAccount {
            steam_id,
            dir,
            has_vanilla_save,
        });
    }
    accounts.sort_by(|left, right| left.steam_id.cmp(&right.steam_id));
    Ok(accounts)
}

struct Parser<'a> {
    input: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            input,
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn line_at(&self, pos: usize) -> usize {
        1 + self.bytes[..pos]
            .iter()
            .filter(|&&byte| byte == b'\n')
            .count()
    }

    fn error(&self, pos: usize, message: impl Into<String>) -> ParseError {
        ParseError {
            line: self.line_at(pos),
            message: message.into(),
        }
    }

    fn skip_trivia(&mut self) {
        loop {
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
            if self.bytes.get(self.pos) == Some(&b'/')
                && self.bytes.get(self.pos + 1) == Some(&b'/')
            {
                self.pos += 2;
                while self.pos < self.bytes.len() && self.bytes[self.pos] != b'\n' {
                    self.pos += 1;
                }
                continue;
            }
            break;
        }
    }

    fn parse_object(&mut self, nested: bool) -> Result<VdfObject, ParseError> {
        let mut object = VdfObject::default();
        loop {
            self.skip_trivia();
            if self.pos >= self.bytes.len() {
                if nested {
                    return Err(self.error(self.pos, "对象缺少结束的 }"));
                }
                return Ok(object);
            }
            if self.bytes[self.pos] == b'}' {
                if !nested {
                    return Err(self.error(self.pos, "多余的 }"));
                }
                self.pos += 1;
                return Ok(object);
            }

            let key_pos = self.pos;
            let key = self.parse_token("键")?;
            self.skip_trivia();
            if self.pos >= self.bytes.len() {
                return Err(self.error(key_pos, format!("键 {key:?} 缺少值")));
            }
            match self.bytes[self.pos] {
                b'{' => {
                    self.pos += 1;
                    let child = self.parse_object(true)?;
                    object.entries.push((key, VdfValue::Object(child)));
                }
                b'}' => return Err(self.error(key_pos, format!("键 {key:?} 缺少值"))),
                _ => {
                    let value = self.parse_token("值")?;
                    object.entries.push((key, VdfValue::String(value)));
                }
            }
        }
    }

    fn parse_token(&mut self, what: &str) -> Result<String, ParseError> {
        if self.bytes.get(self.pos) == Some(&b'"') {
            self.parse_quoted()
        } else {
            self.parse_bare(what)
        }
    }

    fn parse_quoted(&mut self) -> Result<String, ParseError> {
        let start = self.pos;
        self.pos += 1;
        let mut out = String::new();
        while let Some(&byte) = self.bytes.get(self.pos) {
            match byte {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => match self.bytes.get(self.pos + 1).copied() {
                    // 只展开 \\ 与 \"，其它反斜杠原样保留，避免破坏没有转义的 Windows 路径。
                    Some(next @ (b'\\' | b'"')) => {
                        out.push(next as char);
                        self.pos += 2;
                    }
                    _ => {
                        out.push('\\');
                        self.pos += 1;
                    }
                },
                _ => {
                    let Some(ch) = self.input[self.pos..].chars().next() else {
                        break;
                    };
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
        Err(self.error(start, "字符串没有结束引号"))
    }

    fn parse_bare(&mut self, what: &str) -> Result<String, ParseError> {
        let start = self.pos;
        while let Some(&byte) = self.bytes.get(self.pos) {
            if byte.is_ascii_whitespace() || matches!(byte, b'{' | b'}' | b'"') {
                break;
            }
            if byte == b'/' && self.bytes.get(self.pos + 1) == Some(&b'/') {
                break;
            }
            self.pos += 1;
        }
        if self.pos == start {
            return Err(self.error(start, format!("无法解析{what}")));
        }
        Ok(self.input[start..self.pos].to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_account_id_converts_without_losing_precision() {
        assert_eq!(steam_id64(0), None);
        assert_eq!(steam_id64(1).as_deref(), Some("76561197960265729"));
        assert_eq!(steam_id64(u32::MAX).as_deref(), Some("76561202255233023"));
        assert!(is_steam_id64("76561198000000001"));
        assert!(!is_steam_id64("76561197960265728"));
        assert!(!is_steam_id64("76561202255233024"));
        assert!(!is_steam_id64("076561198000000001"));
    }

    #[test]
    fn parses_comments_nested_objects_and_escapes() {
        let text = r#"
            // 顶层注释
            "libraryfolders" // 行尾注释
            {
                "0"
                {
                    "path" "C:\\Program Files (x86)\\Steam"
                    "label" ""
                    "apps"
                    {
                        "2622380" "12345"
                    }
                }
                "1"
                {
                    "path" "D:\\Steam Library"
                }
            }
            "quoted" "带 \"引号\" 的值"
            bare_key bare_value
        "#;
        let root = parse(text).expect("解析");
        let folders = root.get_object("libraryfolders").expect("libraryfolders");
        let first = folders.get_object("0").expect("0");
        assert_eq!(first.get_str("path"), Some(r"C:\Program Files (x86)\Steam"));
        assert_eq!(first.get_str("label"), Some(""));
        assert_eq!(
            first
                .get_object("apps")
                .and_then(|apps| apps.get_str("2622380")),
            Some("12345")
        );
        assert_eq!(root.get_str("quoted"), Some("带 \"引号\" 的值"));
        assert_eq!(root.get_str("bare_key"), Some("bare_value"));
        // 键名不区分 ASCII 大小写
        assert!(root.get_object("LibraryFolders").is_some());
        // 字符串节点取对象、对象节点取字符串都是 None
        assert!(root.get_object("quoted").is_none());
        assert!(folders.get_str("0").is_none());
    }

    #[test]
    fn tolerates_bom_and_unescaped_backslashes() {
        let text = "\u{feff}\"AppState\"\n{\n\t\"installdir\" \"C:\\Games\\Nightreign\"\n}\n";
        let parsed = parse(text).expect("解析");
        let state = parsed.get_object("AppState").expect("AppState");
        assert_eq!(state.get_str("installdir"), Some(r"C:\Games\Nightreign"));
    }

    #[test]
    fn missing_fields_are_none_not_errors() {
        let manifest = parse_app_manifest(
            r#"
            "AppState"
            {
                "appid" "2622380"
                "name" "ELDEN RING NIGHTREIGN"
            }
        "#,
        )
        .expect("解析");
        assert_eq!(manifest.appid.as_deref(), Some("2622380"));
        assert_eq!(manifest.name.as_deref(), Some("ELDEN RING NIGHTREIGN"));
        assert_eq!(manifest.installdir, None);
        assert_eq!(manifest.buildid, None);

        // 没有 AppState 对象只是缺字段，不是语法错误
        let manifest = parse_app_manifest(r#""other" "value""#).expect("解析");
        assert_eq!(manifest, AppManifest::default());

        let root = parse(r#""a" { "b" "c" }"#).expect("解析");
        assert_eq!(root.get_str("missing"), None);
        assert_eq!(
            root.get_object("a")
                .and_then(|object| object.get_object("missing")),
            None
        );
    }

    #[test]
    fn reports_malformed_input() {
        let unterminated_nested = r#""a" { "b" "c""#;
        let missing_value = r#""a""#;
        let stray_brace = r#""a" }"#;
        let unterminated_string = r#""a" "没有结束"#;
        let empty_token = r#"{ "a" "b" }"#;
        for bad in [
            unterminated_nested,
            missing_value,
            stray_brace,
            unterminated_string,
            empty_token,
        ] {
            assert!(parse(bad).is_err(), "{bad:?} 应当解析失败");
        }
        let err = parse("\n\n\"a\"\n").expect_err("缺值");
        assert_eq!(err.line, 3);
    }

    #[test]
    fn parses_old_and_new_library_folder_layouts() {
        let new_layout = r#"
            "libraryfolders"
            {
                "0" { "path" "C:\\Steam" }
                "1" { "path" "D:\\SteamLibrary" }
                "2" { "label" "没有 path 的条目" }
            }
        "#;
        assert_eq!(
            parse_library_folders(new_layout).expect("解析"),
            vec![
                PathBuf::from(r"C:\Steam"),
                PathBuf::from(r"D:\SteamLibrary")
            ]
        );

        let old_layout = r#"
            "LibraryFolders"
            {
                "TimeNextStatsReport" "123"
                "ContentStatsID" "-456"
                "1" "E:\\Games\\Steam"
            }
        "#;
        assert_eq!(
            parse_library_folders(old_layout).expect("解析"),
            vec![PathBuf::from(r"E:\Games\Steam")]
        );

        assert!(
            parse_library_folders(r#""other" "value""#)
                .expect("解析")
                .is_empty()
        );
    }

    #[test]
    fn last_duplicate_key_wins() {
        let root = parse(
            r#"
            "a" "first"
            "a" "second"
        "#,
        )
        .expect("解析");
        assert_eq!(root.get_str("a"), Some("second"));
    }
}

//! 整合包清单 `pack.toml`。
//!
//! 字段沿用需求初稿的写法，来源字段保持扁平；在此之上补了三处：
//!
//! - `[pack] schema`：清单格式版本，当前为 1。
//! - 每个 Mod 的 `kind`：me3 需要知道它是 DLL（`natives`）还是资产目录（`packages`）。
//! - `entry`：`kind = "native"` 时，Mod 目录里要加载的那个 DLL 文件名。

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{ids::PackId, library::BlobId};

/// 当前清单格式版本。
pub const MANIFEST_SCHEMA: u32 = 1;

/// 清单支持的游戏。取值与 me3 schema 的 game id 一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GameId {
    #[default]
    #[serde(rename = "nightreign")]
    Nightreign,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    /// 来自 N 网：只记来源，不带文件。
    Nexus,
    /// 随整合包附带：自研或获授权的 Mod。
    Bundled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModKind {
    /// 一个 DLL，me3 里对应 `[[natives]]`。
    Native,
    /// 一整个资产目录，me3 里对应 `[[packages]]`。
    Package,
}

/// 校验后的来源。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModSource {
    Nexus { domain: String, mod_id: u64, file_id: u64 },
    Bundled { path: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackMeta {
    /// 清单格式版本。
    #[serde(default = "current_schema")]
    pub schema: u32,
    pub id: PackId,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub game: GameId,
    pub game_version: String,
    pub me3_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
}

fn current_schema() -> u32 {
    MANIFEST_SCHEMA
}

fn yes() -> bool {
    true
}

/// 清单里的一条 Mod。数组顺序就是加载顺序。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModEntry {
    pub name: String,
    pub source: SourceKind,
    pub kind: ModKind,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// 下载文件的 sha256，由分享方下载后自己计算（N 网 API 不提供）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    // ---- source = "nexus" 时必填 ----
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mod_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_id: Option<u64>,
    // ---- source = "bundled" 时必填 ----
    /// 相对整合包根目录的路径，用正斜杠。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// `kind = "native"` 时要加载的 DLL 文件名，相对 Mod 根目录。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
}

/// 一个随包的配置文件。
///
/// Mod 文件在共享库里，而配置是包级的（例如联机人数）。启动前由上层把 file
/// 放进该 Mod 自己的运行目录，只影响这个整合包。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigEntry {
    /// 配置文件在整合包里的位置，相对整合包根目录。
    pub file: String,
    /// 放到哪个 Mod 旁边：取 Mod 的 name 字段。
    #[serde(rename = "mod")]
    pub for_mod: String,
    /// 放进 Mod 目录后的相对路径，只是一个文件名。
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackManifest {
    pub pack: PackMeta,
    #[serde(default)]
    pub mods: Vec<ModEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub config: Vec<ConfigEntry>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ManifestError {
    #[error("清单不是合法的 TOML，或者字段类型不对：{0}")]
    Parse(String),
    #[error("清单格式版本 {0} 不受支持（当前支持 {MANIFEST_SCHEMA}）")]
    Schema(u32),
    #[error("整合包标识不合法：{0}")]
    PackId(#[from] crate::ids::PackIdError),
    #[error("[pack] {0} 不能为空")]
    EmptyField(&'static str),
    #[error("[pack] {field} 过长（最多 {max} 个字符）")]
    TooLong { field: &'static str, max: usize },
    #[error("[pack] {0} 不能包含空白字符")]
    Whitespace(&'static str),
    #[error("Mod {name:?}：{problem}")]
    Mod { name: String, problem: String },
    #[error("Mod 名重复：{0:?}")]
    DuplicateName(String),
    #[error("同一个 Mod 被列了两次：{0}")]
    DuplicateSource(String),
    #[error("配置 {file:?}：{problem}")]
    Config { file: String, problem: String },
}

impl ModEntry {
    /// 按 `source` 的取值取出并校验来源字段。
    pub fn source(&self) -> Result<ModSource, ManifestError> {
        let problem = |problem: &str| ManifestError::Mod {
            name: self.name.clone(),
            problem: problem.to_owned(),
        };
        match self.source {
            SourceKind::Nexus => {
                if self.path.is_some() {
                    return Err(problem("来源是 nexus 时不应有 path"));
                }
                let domain = self.domain.clone().filter(|d| !d.trim().is_empty());
                let domain = domain.ok_or_else(|| problem("来源是 nexus 时必须写 domain"))?;
                let mod_id = self.mod_id.ok_or_else(|| problem("来源是 nexus 时必须写 mod_id"))?;
                let file_id = self.file_id.ok_or_else(|| problem("来源是 nexus 时必须写 file_id"))?;
                if mod_id == 0 || file_id == 0 {
                    return Err(problem("mod_id 和 file_id 必须大于 0"));
                }
                Ok(ModSource::Nexus { domain, mod_id, file_id })
            }
            SourceKind::Bundled => {
                if self.domain.is_some() || self.mod_id.is_some() || self.file_id.is_some() {
                    return Err(problem("来源是 bundled 时不应有 domain、mod_id、file_id"));
                }
                let path = self.path.clone().ok_or_else(|| problem("来源是 bundled 时必须写 path"))?;
                if !is_safe_relative_path(&path) {
                    return Err(problem("path 必须是相对整合包根目录的路径，用正斜杠，不能包含 .. 或盘符"));
                }
                Ok(ModSource::Bundled { path })
            }
        }
    }

    /// 声明的哈希，格式合法时返回。
    pub fn blob_id(&self) -> Result<Option<BlobId>, ManifestError> {
        match &self.sha256 {
            None => Ok(None),
            Some(value) => BlobId::parse(value).map(Some).map_err(|_| ManifestError::Mod {
                name: self.name.clone(),
                problem: format!("sha256 不是 64 位十六进制：{value:?}"),
            }),
        }
    }

    /// 给用户看的来源说明。
    pub fn origin_label(&self) -> String {
        match self.source() {
            Ok(ModSource::Nexus { mod_id, file_id, .. }) => format!("N 网 · Mod {mod_id} · 文件 {file_id}"),
            Ok(ModSource::Bundled { path }) => format!("随包 · {path}"),
            Err(_) => "来源有误".to_owned(),
        }
    }

    /// 在 me3 配置里使用的稳定条目名。
    pub fn profile_id(&self) -> String {
        match self.source() {
            Ok(ModSource::Nexus { mod_id, file_id, .. }) => format!("nexus-{mod_id}-{file_id}"),
            Ok(ModSource::Bundled { path }) => {
                let slug: String = path
                    .trim_matches('/')
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
                    .collect();
                format!("bundled-{slug}")
            }
            Err(_) => "invalid".to_owned(),
        }
    }
}

impl PackManifest {
    /// 解析并校验一份清单。
    pub fn from_toml(text: &str) -> Result<Self, ManifestError> {
        let manifest: Self = toml::from_str(text).map_err(|e| ManifestError::Parse(e.to_string()))?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// 序列化为 TOML。字段顺序固定，便于比对。
    pub fn to_toml(&self) -> Result<String, ManifestError> {
        toml::to_string_pretty(self).map_err(|e| ManifestError::Parse(e.to_string()))
    }

    pub fn validate(&self) -> Result<(), ManifestError> {
        let pack = &self.pack;
        if pack.schema != MANIFEST_SCHEMA {
            return Err(ManifestError::Schema(pack.schema));
        }
        if pack.name.trim().is_empty() {
            return Err(ManifestError::EmptyField("name"));
        }
        if pack.name.chars().count() > 80 {
            return Err(ManifestError::TooLong { field: "name", max: 80 });
        }
        for (field, value) in [
            ("version", &pack.version),
            ("game_version", &pack.game_version),
            ("me3_version", &pack.me3_version),
        ] {
            if value.trim().is_empty() {
                return Err(ManifestError::EmptyField(field));
            }
            if value.chars().any(char::is_whitespace) {
                return Err(ManifestError::Whitespace(field));
            }
        }

        let mut names = BTreeSet::new();
        let mut sources = BTreeSet::new();
        for entry in &self.mods {
            if entry.name.trim().is_empty() {
                return Err(ManifestError::Mod { name: entry.name.clone(), problem: "名称不能为空".into() });
            }
            if entry.name.chars().count() > 80 {
                return Err(ManifestError::Mod { name: entry.name.clone(), problem: "名称过长（最多 80 个字符）".into() });
            }
            let key = entry.name.trim().to_lowercase();
            if !names.insert(key) {
                return Err(ManifestError::DuplicateName(entry.name.clone()));
            }
            let source = entry.source()?;
            let source_key = match &source {
                ModSource::Nexus { domain, mod_id, file_id } => format!("nexus:{domain}:{mod_id}:{file_id}"),
                ModSource::Bundled { path } => format!("bundled:{path}"),
            };
            if !sources.insert(source_key) {
                return Err(ManifestError::DuplicateSource(entry.origin_label()));
            }
            entry.blob_id()?;

            match (&entry.kind, &entry.entry) {
                (ModKind::Native, None) => {
                    return Err(ManifestError::Mod {
                        name: entry.name.clone(),
                        problem: "kind 是 native 时必须写 entry（要加载的 DLL 文件名）".into(),
                    });
                }
                (ModKind::Package, Some(_)) => {
                    return Err(ManifestError::Mod {
                        name: entry.name.clone(),
                        problem: "kind 是 package 时不应有 entry".into(),
                    });
                }
                (ModKind::Native, Some(dll)) => {
                    if dll.is_empty() || dll.contains(['/', '\\']) || dll == "." || dll == ".." {
                        return Err(ManifestError::Mod {
                            name: entry.name.clone(),
                            problem: format!("entry 必须是 DLL 文件名，不能带路径：{dll:?}"),
                        });
                    }
                }
                (ModKind::Package, None) => {}
            }
        }

        let mut targets = BTreeSet::new();
        for entry in &self.config {
            let problem = |problem: String| ManifestError::Config { file: entry.file.clone(), problem };
            if !is_safe_relative_path(&entry.file) {
                return Err(problem("file 必须是相对整合包根目录的路径，用正斜杠，不能包含 .. 或盘符".into()));
            }
            if !names.contains(&entry.for_mod.trim().to_lowercase()) {
                return Err(problem(format!("mod 指向的 {:?} 不在清单里", entry.for_mod)));
            }
            if entry.target.is_empty()
                || entry.target.contains(['/', '\\'])
                || entry.target == "."
                || entry.target == ".."
            {
                return Err(problem(format!("target 只能是 Mod 目录里的一个文件名：{:?}", entry.target)));
            }
            if !targets.insert(format!("{}/{}", entry.for_mod.trim().to_lowercase(), entry.target)) {
                return Err(problem("同一个 Mod 的同一个 target 被配置了两次".into()));
            }
        }
        Ok(())
    }

    /// 启用的 Mod，按加载顺序。
    pub fn enabled_mods(&self) -> impl Iterator<Item = &ModEntry> {
        self.mods.iter().filter(|m| m.enabled)
    }
}

/// 相对路径必须落在整合包文件夹内：非空、不以 `/` 或盘符开头、没有 `..` 段、用正斜杠。
fn is_safe_relative_path(path: &str) -> bool {
    if path.is_empty() || path.starts_with('/') || path.contains('\\') || path.contains(':') {
        return false;
    }
    !path.split('/').any(|segment| segment == "..")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 需求初稿里的清单，补上初稿没有的 kind 与 entry。
    const DRAFT: &str = r#"
[pack]
id = "my-pack"
name = "我的整合包"
version = "1.0.0"
game = "nightreign"
game_version = "1.03.5"
me3_version = "0.13.0"

[[mods]]
name = "Seamless Co-op (Nightreign)"
source = "nexus"
kind = "native"
entry = "nrsc.dll"
domain = "eldenringnightreign"
mod_id = 3
file_id = 12345
version = "1.13"
sha256 = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"

[[mods]]
name = "我的自制补丁"
source = "bundled"
kind = "package"
path = "mods/my-patch/"
"#;

    #[test]
    fn parses_the_requirements_draft() {
        let manifest = PackManifest::from_toml(DRAFT).expect("初稿应当能解析");
        assert_eq!(manifest.pack.schema, MANIFEST_SCHEMA);
        assert_eq!(manifest.pack.id.as_str(), "my-pack");
        assert_eq!(manifest.mods.len(), 2);
        assert!(manifest.mods[0].enabled, "未写 enabled 时默认启用");
        assert_eq!(
            manifest.mods[0].source().expect("来源"),
            ModSource::Nexus { domain: "eldenringnightreign".into(), mod_id: 3, file_id: 12345 }
        );
        assert_eq!(manifest.mods[0].blob_id().expect("哈希").map(|b| b.as_str().len()), Some(64));
        assert_eq!(manifest.mods[1].source().expect("来源"), ModSource::Bundled { path: "mods/my-patch/".into() });
        assert_eq!(manifest.mods[1].blob_id().expect("哈希"), None);
    }

    #[test]
    fn toml_round_trips() {
        let manifest = PackManifest::from_toml(DRAFT).expect("解析");
        let text = manifest.to_toml().expect("序列化");
        let again = PackManifest::from_toml(&text).expect("再解析");
        assert_eq!(manifest, again);
    }

    #[test]
    fn rejects_unknown_fields() {
        let text = DRAFT.replace("version = \"1.0.0\"", "version = \"1.0.0\"\nverison = \"x\"");
        let error = PackManifest::from_toml(&text).expect_err("拼错的字段应当报错");
        assert!(matches!(error, ManifestError::Parse(_)), "{error}");
    }

    #[test]
    fn rejects_unsafe_bundled_paths() {
        for path in ["../outside", "/abs", "C:/mods", "mods/../../x"] {
            let text = DRAFT.replace("mods/my-patch/", path);
            let error = PackManifest::from_toml(&text).expect_err("越界路径应当报错");
            assert!(matches!(error, ManifestError::Mod { .. }), "{path}: {error}");
        }
        // 反斜杠路径要写成 TOML 的单引号字面量；写成双引号会在解析阶段就因非法转义被拒绝。
        let backslash = DRAFT.replace("path = \"mods/my-patch/\"", "path = 'mods\\my-patch'");
        let error = PackManifest::from_toml(&backslash).expect_err("反斜杠路径应当报错");
        assert!(matches!(error, ManifestError::Mod { .. }), "{error}");
    }

    #[test]
    fn native_requires_entry_and_package_forbids_it() {
        let missing = DRAFT.replace("entry = \"nrsc.dll\"\n", "");
        assert!(matches!(PackManifest::from_toml(&missing), Err(ManifestError::Mod { .. })));
        let stray = DRAFT.replace("path = \"mods/my-patch/\"", "path = \"mods/my-patch/\"\nentry = \"x.dll\"");
        assert!(matches!(PackManifest::from_toml(&stray), Err(ManifestError::Mod { .. })));
        let nested = DRAFT.replace("entry = \"nrsc.dll\"", "entry = \"bin/nrsc.dll\"");
        assert!(matches!(PackManifest::from_toml(&nested), Err(ManifestError::Mod { .. })));
    }

    #[test]
    fn rejects_duplicates() {
        let same_name = format!("{DRAFT}\n[[mods]]\nname = \"seamless co-op (nightreign)\"\nsource = \"bundled\"\nkind = \"package\"\npath = \"mods/other/\"\n");
        assert!(matches!(PackManifest::from_toml(&same_name), Err(ManifestError::DuplicateName(_))));
        let same_source = format!("{DRAFT}\n[[mods]]\nname = \"另一个名字\"\nsource = \"nexus\"\nkind = \"native\"\nentry = \"nrsc.dll\"\ndomain = \"eldenringnightreign\"\nmod_id = 3\nfile_id = 12345\n");
        assert!(matches!(PackManifest::from_toml(&same_source), Err(ManifestError::DuplicateSource(_))));
    }

    #[test]
    fn rejects_bad_hashes_and_schema() {
        let bad_hash = DRAFT.replace("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855", "not-a-hash");
        assert!(matches!(PackManifest::from_toml(&bad_hash), Err(ManifestError::Mod { .. })));
        let future = DRAFT.replace("version = \"1.0.0\"", "schema = 2\nversion = \"1.0.0\"");
        assert_eq!(PackManifest::from_toml(&future), Err(ManifestError::Schema(2)));
    }

    #[test]
    fn config_entries_are_checked() {
        let with_config = format!(
            "{DRAFT}\n[[config]]\nfile = \"config/nrsc_settings.ini\"\nmod = \"Seamless Co-op (Nightreign)\"\ntarget = \"nrsc_settings.ini\"\n"
        );
        let manifest = PackManifest::from_toml(&with_config).expect("带配置的清单应当能解析");
        assert_eq!(manifest.config.len(), 1);
        assert_eq!(manifest.config[0].for_mod, "Seamless Co-op (Nightreign)");
        assert_eq!(manifest.to_toml().expect("序列化").matches("[[config]]").count(), 1);

        let unknown_mod = with_config.replace("Seamless Co-op (Nightreign)\"\ntarget", "查无此 Mod\"\ntarget");
        assert!(matches!(PackManifest::from_toml(&unknown_mod), Err(ManifestError::Config { .. })));
        let nested_target = with_config.replace("target = \"nrsc_settings.ini\"", "target = \"sub/nrsc_settings.ini\"");
        assert!(matches!(PackManifest::from_toml(&nested_target), Err(ManifestError::Config { .. })));
        let escaping_file = with_config.replace("config/nrsc_settings.ini", "../outside.ini");
        assert!(matches!(PackManifest::from_toml(&escaping_file), Err(ManifestError::Config { .. })));
    }

    #[test]
    fn labels_are_readable() {
        let manifest = PackManifest::from_toml(DRAFT).expect("解析");
        assert_eq!(manifest.mods[0].origin_label(), "N 网 · Mod 3 · 文件 12345");
        assert_eq!(manifest.mods[1].origin_label(), "随包 · mods/my-patch/");
        assert_eq!(manifest.mods[0].profile_id(), "nexus-3-12345");
        assert_eq!(manifest.mods[1].profile_id(), "bundled-mods-my-patch");
    }
}

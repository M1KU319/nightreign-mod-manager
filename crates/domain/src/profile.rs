//! 生成给 me3 的 `.me3` 配置。
//!
//! me3 的 profile v1 是一份 TOML：`profileVersion`、`supports` 必填，
//! `savefile` 指定替代存档的文件名，`start_online` 控制是否连官方匹配服务器。
//! 这里只负责把已经解析好路径的 Mod 写成配置文本，不做任何 I/O。

use crate::{manifest::ModKind, save::SaveName};

/// 生成的配置永远不连官方服务器：带 Mod 上官方服有封号风险。
pub const START_ONLINE: bool = false;

const GAME: &str = "nightreign";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileNative {
    /// DLL 的完整路径。
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfilePackage {
    /// 资产目录的稳定条目名。
    pub id: String,
    /// 资产目录的完整路径。
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Me3Profile {
    /// 替代存档的文件名；`None` 表示不重定向（那样带 Mod 会写进原版存档）。
    pub savefile: Option<SaveName>,
    pub natives: Vec<ProfileNative>,
    pub packages: Vec<ProfilePackage>,
}

/// 一条已经解析好路径的 Mod。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedMod {
    pub id: String,
    pub kind: ModKind,
    /// DLL 文件或资产目录的完整路径。
    pub path: String,
    pub enabled: bool,
}

impl Me3Profile {
    /// 按给定顺序生成配置；未启用的 Mod 不写进配置。
    pub fn from_resolved(savefile: Option<SaveName>, mods: &[ResolvedMod]) -> Self {
        let mut profile = Me3Profile { savefile, ..Self::default() };
        for item in mods.iter().filter(|m| m.enabled) {
            match item.kind {
                ModKind::Native => profile.natives.push(ProfileNative { path: item.path.clone() }),
                ModKind::Package => {
                    profile.packages.push(ProfilePackage { id: item.id.clone(), path: item.path.clone() });
                }
            }
        }
        profile
    }

    /// 写成 TOML 文本。
    ///
    /// 路径优先用 TOML 的单引号字面量（me3 文档推荐，避免转义反斜杠）；
    /// 路径里真有单引号或控制字符时退回双引号并转义，保证输出一定能被解析。
    pub fn render(&self) -> String {
        let mut out = String::new();
        out.push_str("# 由夜渡生成，请勿手改。重新生成会覆盖本文件。\n");
        out.push_str("profileVersion = \"v1\"\n");
        if let Some(savefile) = &self.savefile {
            out.push_str(&format!("savefile = {}\n", literal(savefile.as_str())));
        }
        out.push_str(&format!("start_online = {START_ONLINE}\n"));
        out.push_str(&format!("\n[[supports]]\ngame = \"{GAME}\"\n"));
        for native in &self.natives {
            out.push_str(&format!("\n[[natives]]\npath = {}\n", literal(&native.path)));
        }
        for package in &self.packages {
            out.push_str(&format!(
                "\n[[packages]]\nid = {}\npath = {}\n",
                literal(&package.id),
                literal(&package.path)
            ));
        }
        out
    }
}

fn literal(value: &str) -> String {
    if !value.contains('\'') && !value.chars().any(char::is_control) {
        return format!("'{value}'");
    }
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Me3Profile {
        Me3Profile::from_resolved(
            Some(SaveName::parse("NRP3F2A01-01.sl2").expect("合法存档名")),
            &[
                ResolvedMod {
                    id: "nexus-3-12345".into(),
                    kind: ModKind::Native,
                    path: r"C:\Users\m1ku\AppData\Local\Nightferry\library\sha256\ab\cd\nrsc.dll".into(),
                    enabled: true,
                },
                ResolvedMod {
                    id: "bundled-mods-my-patch".into(),
                    kind: ModKind::Package,
                    path: r"D:\packs\my-pack\mods\my-patch".into(),
                    enabled: true,
                },
                ResolvedMod {
                    id: "nexus-9-9".into(),
                    kind: ModKind::Package,
                    path: r"D:\library\disabled".into(),
                    enabled: false,
                },
            ],
        )
    }

    #[test]
    fn renders_a_profile_me3_can_read() {
        let text = sample().render();
        let value: toml::Value = toml::from_str(&text).expect("生成的配置应当是合法 TOML");
        assert_eq!(value["profileVersion"].as_str(), Some("v1"));
        assert_eq!(value["savefile"].as_str(), Some("NRP3F2A01-01.sl2"));
        assert_eq!(value["start_online"].as_bool(), Some(false));
        assert_eq!(value["supports"][0]["game"].as_str(), Some("nightreign"));
        assert_eq!(value["natives"].as_array().map(Vec::len), Some(1));
        assert_eq!(
            value["natives"][0]["path"].as_str(),
            Some(r"C:\Users\m1ku\AppData\Local\Nightferry\library\sha256\ab\cd\nrsc.dll")
        );
        assert_eq!(value["packages"].as_array().map(Vec::len), Some(1), "未启用的 Mod 不写入");
        assert_eq!(value["packages"][0]["id"].as_str(), Some("bundled-mods-my-patch"));
    }

    #[test]
    fn never_enables_online() {
        assert!(!START_ONLINE);
        for savefile in [None, Some(SaveName::vanilla())] {
            let text = Me3Profile::from_resolved(savefile, &[]).render();
            assert!(text.contains("start_online = false"));
            assert!(!text.contains("start_online = true"));
        }
    }

    #[test]
    fn omits_savefile_when_unbound() {
        let text = Me3Profile::from_resolved(None, &[]).render();
        assert!(!text.contains("savefile"));
    }

    #[test]
    fn falls_back_to_escaped_strings_when_needed() {
        let profile = Me3Profile::from_resolved(
            None,
            &[ResolvedMod { id: "odd".into(), kind: ModKind::Native, path: "/tmp/it's here/x.dll".into(), enabled: true }],
        );
        let text = profile.render();
        let value: toml::Value = toml::from_str(&text).expect("合法 TOML");
        assert_eq!(value["natives"][0]["path"].as_str(), Some("/tmp/it's here/x.dll"));
    }
}

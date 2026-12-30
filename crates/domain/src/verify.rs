//! 出发前的一致性校验。
//!
//! 任何一条 Blocker 都意味着不能出发；只有 Warning 时可以出发，但界面要把话说清楚。

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{library::BlobId, manifest::{PackManifest, SourceKind}, save::SaveName};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Blocker,
    Warning,
    Note,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Readiness {
    Ready,
    Attention,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    /// 稳定的机器可读代码。
    pub code: &'static str,
    pub severity: Severity,
    pub subject: Option<String>,
    pub message: String,
    pub hint: Option<String>,
}

/// me3 只能指定文件名，不能代替 Steam 切换账号或补回丢失的独立存档。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveProblem {
    NoAccount,
    LoginRequired,
    MissingFile,
}

/// 校验需要的外部事实。
#[derive(Debug, Clone, Copy)]
pub struct VerifyInput<'a> {
    pub game_installed: bool,
    pub game_version: Option<&'a str>,
    pub me3_installed: bool,
    pub me3_bundled: bool,
    pub me3_version: Option<&'a str>,
    /// 本地库里已有的内容。
    pub library: &'a BTreeSet<BlobId>,
    /// 整合包绑定的存档。
    pub bound_save: Option<&'a SaveName>,
    pub save_problem: Option<SaveProblem>,
    pub game_running: bool,
}

fn issue(code: &'static str, severity: Severity, subject: Option<String>, message: String, hint: &str) -> Issue {
    Issue { code, severity, subject, message, hint: Some(hint.to_owned()) }
}

/// 校验一份清单能否在当前环境出发。
pub fn verify_pack(manifest: &PackManifest, input: &VerifyInput<'_>) -> (Readiness, Vec<Issue>) {
    let mut issues = Vec::new();
    let want = &manifest.pack;

    if !input.game_installed {
        issues.push(issue(
            "game-missing",
            Severity::Blocker,
            None,
            "没有找到《黑夜君临》的安装目录".into(),
            "在 Steam 里安装游戏后再试",
        ));
    } else {
        match input.game_version {
            Some(found) if found == want.game_version => {}
            Some(found) => issues.push(issue(
                "game-version-mismatch",
                Severity::Blocker,
                None,
                format!("游戏版本是 {found}，清单要求 {}", want.game_version),
                "更新游戏，或让分享方按当前版本重新导出",
            )),
            None => issues.push(issue(
                "game-version-unknown",
                Severity::Warning,
                None,
                "读不到游戏版本，无法与清单核对".into(),
                "仍可出发；游戏更新后建议重新校验",
            )),
        }
    }

    if input.me3_bundled && (!input.me3_installed || input.me3_version.is_none()) {
        issues.push(issue(
            "me3-bundle-invalid",
            Severity::Blocker,
            None,
            "内置模组加载器缺失或已损坏，请重新安装 NIGHTFERRY。".into(),
            "使用完整安装包修复内置 me3，无需另装加载器。",
        ));
    } else if !input.me3_installed {
        issues.push(issue(
            "me3-missing",
            Severity::Blocker,
            None,
            "没有找到 me3".into(),
            "安装 me3 后再试",
        ));
    } else {
        match input.me3_version {
            Some(found) if found == want.me3_version => {}
            Some(found) => issues.push(issue(
                "me3-version-mismatch",
                Severity::Blocker,
                None,
                format!("me3 版本是 {found}，清单要求 {}", want.me3_version),
                if input.me3_bundled {
                    "请使用与内置 me3 版本匹配的整合包，或更新 NIGHTFERRY。"
                } else {
                    "更新 me3，或让分享方按当前版本重新导出"
                },
            )),
            None => issues.push(issue(
                "me3-version-unknown",
                Severity::Warning,
                None,
                "读不到 me3 版本，无法与清单核对".into(),
                "仍可出发；me3 更新后建议重新校验",
            )),
        }
    }

    match (input.save_problem, input.bound_save) {
        (Some(SaveProblem::NoAccount), _) => issues.push(issue(
            "save-account-missing", Severity::Blocker, None,
            "尚未确认 Steam 存档位置".into(), "到「存档」重新扫描并确认账号",
        )),
        (Some(SaveProblem::LoginRequired), _) => issues.push(issue(
            "save-login-required", Severity::Blocker, None,
            "此电脑有多个存档账号，无法确认 Steam 当前用户".into(), "登录对应的 Steam 账号并重新扫描后再出发",
        )),
        (Some(SaveProblem::MissingFile), _) => issues.push(issue(
            "save-missing", Severity::Blocker, None,
            "当前账号下找不到绑定的存档或创建它所需的底本".into(), "请检查存档位置并重新绑定",
        )),
        (None, None) => issues.push(issue(
            "save-unbound",
            Severity::Blocker,
            None,
            "整合包没有绑定存档".into(),
            "带 Mod 进入游戏会写进原版存档；先为它新建一个存档",
        )),
        (None, Some(save)) if save.is_vanilla() => issues.push(issue(
            "save-vanilla",
            Severity::Blocker,
            Some(save.as_str().to_owned()),
            "整合包绑定的是原版存档".into(),
            "原版存档只读；请改绑一个 Mod 存档",
        )),
        (None, Some(_)) => {}
    }

    if input.game_running {
        issues.push(issue(
            "game-running",
            Severity::Blocker,
            None,
            "游戏正在运行".into(),
            "退出游戏后再出发",
        ));
    }

    let enabled: Vec<_> = manifest.enabled_mods().collect();
    if enabled.is_empty() {
        issues.push(issue(
            "no-mods",
            Severity::Warning,
            None,
            "没有启用任何 Mod".into(),
            "这次出击等同于原版",
        ));
    }
    for entry in enabled {
        // 随包资源不在按下载文件哈希寻址的库中，目录和入口由宿主检查。
        if entry.source == SourceKind::Bundled {
            issues.push(issue(
                "mod-unverified",
                Severity::Warning,
                Some(entry.name.clone()),
                "随包目录只检查文件是否存在，未验证目录内容".into(),
                "请向分享方核对来源和版本",
            ));
            continue;
        }
        match entry.blob_id() {
            Ok(Some(id)) if input.library.contains(&id) => {}
            Ok(Some(id)) => issues.push(issue(
                "mod-missing",
                Severity::Blocker,
                Some(entry.name.clone()),
                format!("本地库里没有这个 Mod（哈希 {}…）", &id.as_str()[..12]),
                "到“分享与安装”里补齐",
            )),
            Ok(None) => issues.push(issue(
                "mod-unverified",
                Severity::Blocker,
                Some(entry.name.clone()),
                "清单缺少 SHA-256，无法定位库里的模组文件".into(),
                "请补齐清单或停用此模组",
            )),
            Err(_) => issues.push(issue(
                "mod-invalid",
                Severity::Blocker,
                Some(entry.name.clone()),
                "清单里的来源或哈希有误".into(),
                "重新导出这份整合包",
            )),
        }
    }

    let readiness = if issues.iter().any(|i| i.severity == Severity::Blocker) {
        Readiness::Blocked
    } else if issues.iter().any(|i| i.severity == Severity::Warning) {
        Readiness::Attention
    } else {
        Readiness::Ready
    };
    (readiness, issues)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASHED: &str = r#"
[pack]
id = "my-pack"
name = "我的整合包"
version = "1.0.0"
game_version = "1.03.5"
me3_version = "0.14.0"

[[mods]]
name = "就绪的"
source = "nexus"
kind = "native"
entry = "a.dll"
domain = "eldenringnightreign"
mod_id = 1
file_id = 11
sha256 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
"#;

    const UNVERIFIED: &str = r#"
[pack]
id = "my-pack"
name = "我的整合包"
version = "1.0.0"
game_version = "1.03.5"
me3_version = "0.14.0"

[[mods]]
name = "没有哈希的"
source = "nexus"
kind = "package"
domain = "eldenringnightreign"
mod_id = 2
file_id = 22
"#;

    fn manifest() -> PackManifest {
        PackManifest::from_toml(HASHED).expect("解析")
    }

    fn unverified_manifest() -> PackManifest {
        PackManifest::from_toml(UNVERIFIED).expect("解析")
    }

    fn ready_input<'a>(library: &'a BTreeSet<BlobId>, save: &'a SaveName) -> VerifyInput<'a> {
        VerifyInput {
            game_installed: true,
            game_version: Some("1.03.5"),
            me3_installed: true,
            me3_bundled: false,
            me3_version: Some("0.14.0"),
            library,
            bound_save: Some(save),
            save_problem: None,
            game_running: false,
        }
    }

    fn full_library() -> BTreeSet<BlobId> {
        BTreeSet::from([BlobId::parse("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").expect("哈希")])
    }

    fn modded_save() -> SaveName {
        SaveName::parse("NRP4B238E-01.sl2").expect("存档名")
    }

    fn codes(issues: &[Issue]) -> Vec<&'static str> {
        issues.iter().map(|i| i.code).collect()
    }

    #[test]
    fn ready_when_everything_matches() {
        let library = full_library();
        let save = modded_save();
        let (readiness, issues) = verify_pack(&manifest(), &ready_input(&library, &save));
        assert_eq!(readiness, Readiness::Ready, "{issues:?}");
        assert!(issues.is_empty());
    }

    #[test]
    fn nexus_mod_without_a_lookup_hash_cannot_start() {
        let library = full_library();
        let save = modded_save();
        let (readiness, issues) = verify_pack(&unverified_manifest(), &ready_input(&library, &save));
        assert_eq!(readiness, Readiness::Blocked);
        assert_eq!(codes(&issues), ["mod-unverified"]);
        assert_eq!(issues[0].subject.as_deref(), Some("没有哈希的"));
    }

    #[test]
    fn missing_mod_blocks() {
        let library = BTreeSet::new();
        let save = modded_save();
        let (readiness, issues) = verify_pack(&manifest(), &ready_input(&library, &save));
        assert_eq!(readiness, Readiness::Blocked);
        assert_eq!(codes(&issues), ["mod-missing"]);
        assert_eq!(issues[0].subject.as_deref(), Some("就绪的"));
    }

    #[test]
    fn unbound_or_vanilla_save_blocks() {
        let library = full_library();
        let save = modded_save();
        let mut input = ready_input(&library, &save);

        input.bound_save = None;
        let (readiness, issues) = verify_pack(&manifest(), &input);
        assert_eq!(readiness, Readiness::Blocked);
        assert_eq!(codes(&issues), ["save-unbound"]);

        let vanilla = SaveName::vanilla();
        input.bound_save = Some(&vanilla);
        let (readiness, issues) = verify_pack(&manifest(), &input);
        assert_eq!(readiness, Readiness::Blocked);
        assert_eq!(codes(&issues), ["save-vanilla"]);
    }

    #[test]
    fn version_mismatch_and_missing_tools_block() {
        let library = full_library();
        let save = modded_save();
        let mut input = ready_input(&library, &save);

        input.game_version = Some("1.04.0");
        input.me3_version = Some("0.13.0");
        let (readiness, issues) = verify_pack(&manifest(), &input);
        assert_eq!(readiness, Readiness::Blocked);
        assert_eq!(codes(&issues), ["game-version-mismatch", "me3-version-mismatch"]);

        input.game_installed = false;
        input.me3_installed = false;
        let (_, issues) = verify_pack(&manifest(), &input);
        assert_eq!(codes(&issues), ["game-missing", "me3-missing"]);
    }

    #[test]
    fn bundled_loader_requires_an_intact_matching_release() {
        let library = full_library();
        let save = modded_save();
        let mut input = ready_input(&library, &save);
        input.me3_bundled = true;
        assert_eq!(verify_pack(&manifest(), &input).0, Readiness::Ready);
        input.me3_version = Some("0.13.0");
        let (readiness, issues) = verify_pack(&manifest(), &input);
        assert_eq!(readiness, Readiness::Blocked);
        assert_eq!(codes(&issues), ["me3-version-mismatch"]);
        assert!(issues[0].hint.as_deref().unwrap().contains("NIGHTFERRY"));
        input.me3_version = None;
        for installed in [true, false] {
            input.me3_installed = installed;
            let (readiness, issues) = verify_pack(&manifest(), &input);
            assert_eq!(readiness, Readiness::Blocked);
            assert_eq!(codes(&issues), ["me3-bundle-invalid"]);
            assert!(issues[0].message.contains("重新安装 NIGHTFERRY"));
        }
    }

    #[test]
    fn unknown_versions_warn_and_running_game_blocks() {
        let library = full_library();
        let save = modded_save();
        let mut input = ready_input(&library, &save);
        input.game_version = None;
        input.me3_version = None;
        let (readiness, issues) = verify_pack(&manifest(), &input);
        assert_eq!(readiness, Readiness::Attention);
        assert_eq!(codes(&issues), ["game-version-unknown", "me3-version-unknown"]);

        input.game_running = true;
        let (readiness, issues) = verify_pack(&manifest(), &input);
        assert_eq!(readiness, Readiness::Blocked);
        assert!(codes(&issues).contains(&"game-running"));
    }

    #[test]
    fn disabled_mods_are_not_checked() {
        let library = BTreeSet::new();
        let save = modded_save();
        let mut m = manifest();
        m.mods[0].enabled = false;
        let (readiness, issues) = verify_pack(&m, &ready_input(&library, &save));
        assert_eq!(readiness, Readiness::Attention, "{issues:?}");
        assert_eq!(codes(&issues), ["no-mods"]);
    }
}

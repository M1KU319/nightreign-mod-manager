//! 安装计划。
//!
//! 粘贴分享码之后，程序先算出一份计划：哪些本地已有、哪些要下载、哪些拿不到。
//! 计划本身不改动任何东西，用户确认之后才执行。

use std::collections::BTreeSet;

use crate::{
    library::BlobId,
    manifest::{PackManifest, SourceKind},
};

/// 这次安装能用到什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallMode {
    /// 有 N 网 Premium：经 API 取下载链接，全自动。
    Premium,
    /// 免费账号：逐个打开文件页，由 `nxm://` 接管下载。
    Free,
    /// 没有 API key：缺的 Mod 由用户自己下载后导入，按哈希核对；没法核对 `file_id` 是否仍然有效。
    Offline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanAction {
    /// 本地库里已有，哈希一致。
    Present,
    /// 自动下载并校验。
    Download,
    /// 需要用户在浏览器里点下载。
    ManualDownload,
    /// 随包文件不在分享码里。
    BundleMissing,
    /// 没有哈希可比对。
    Unverified,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanItem {
    pub name: String,
    pub action: PlanAction,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PlanSummary {
    pub items: Vec<PlanItem>,
    /// 计划无法执行的原因；为空才允许开始。
    pub blockers: Vec<String>,
}

/// 为一份清单生成安装计划。只看启用的 Mod。
pub fn plan_install(manifest: &PackManifest, library: &BTreeSet<BlobId>, mode: InstallMode) -> PlanSummary {
    let mut summary = PlanSummary::default();
    let mut needs_bundle = !manifest.config.is_empty();

    for entry in manifest.enabled_mods() {
        let (action, detail) = match (entry.source, entry.blob_id()) {
            (SourceKind::Bundled, _) => {
                needs_bundle = true;
                (PlanAction::BundleMissing, "分享码里没有随包文件，请向分享方索取整合包目录")
            }
            (_, Ok(Some(id))) if library.contains(&id) => (PlanAction::Present, "本地库已有，哈希一致"),
            (_, Ok(Some(_))) => match mode {
                InstallMode::Premium => (PlanAction::Download, "经 N 网 API 自动下载并校验哈希"),
                InstallMode::Free => {
                    (PlanAction::ManualDownload, "在浏览器里打开文件页下载，由本程序接管并校验哈希")
                }
                InstallMode::Offline => {
                    (PlanAction::ManualDownload, "在浏览器里打开文件页下载，再把文件导入本程序校验哈希")
                }
            },
            (_, Ok(None)) => (PlanAction::Unverified, "请让分享方补上文件的 SHA-256，再生成分享码"),
            (_, Err(_)) => (PlanAction::Unverified, "清单里的来源或哈希有误"),
        };
        summary.items.push(PlanItem { name: entry.name.clone(), action, detail: detail.to_owned() });
    }

    if needs_bundle {
        summary.blockers.push("分享码不含随包模组和配置文件。请向分享方索取完整目录。".to_owned());
    }
    if summary.items.iter().any(|item| item.action == PlanAction::Unverified) {
        summary.blockers.push("有模组缺少有效的 SHA-256，无法核对文件。请让分享方补全清单后重新分享。".to_owned());
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"
[pack]
id = "my-pack"
name = "我的整合包"
version = "1.0.0"
game_version = "1.03.5"
me3_version = "0.14.0"

[[mods]]
name = "已有的"
source = "nexus"
kind = "native"
entry = "a.dll"
domain = "eldenringnightreign"
mod_id = 1
file_id = 11
sha256 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"

[[mods]]
name = "缺少的"
source = "nexus"
kind = "package"
domain = "eldenringnightreign"
mod_id = 2
file_id = 22
sha256 = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"

[[mods]]
name = "没有哈希的"
source = "nexus"
kind = "native"
entry = "c.dll"
domain = "eldenringnightreign"
mod_id = 3
file_id = 33

[[mods]]
name = "随包的"
source = "bundled"
kind = "package"
path = "mods/mine/"

[[mods]]
name = "未启用的"
source = "nexus"
kind = "native"
entry = "e.dll"
domain = "eldenringnightreign"
mod_id = 5
file_id = 55
enabled = false
sha256 = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee"
"#;

    fn manifest() -> PackManifest {
        PackManifest::from_toml(MANIFEST).expect("解析")
    }

    fn library() -> BTreeSet<BlobId> {
        BTreeSet::from([BlobId::parse("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").expect("哈希")])
    }

    #[test]
    fn premium_plan_downloads_missing_files() {
        let plan = plan_install(&manifest(), &library(), InstallMode::Premium);
        let actions: Vec<PlanAction> = plan.items.iter().map(|i| i.action).collect();
        assert_eq!(
            actions,
            [
                PlanAction::Present,
                PlanAction::Download,
                PlanAction::Unverified,
                PlanAction::BundleMissing
            ]
        );
        assert_eq!(plan.blockers.len(), 2);
        assert!(plan.blockers[0].contains("随包"));
        assert!(plan.blockers[1].contains("SHA-256"));
    }

    #[test]
    fn free_plan_needs_manual_downloads() {
        let plan = plan_install(&manifest(), &library(), InstallMode::Free);
        assert_eq!(plan.items[1].action, PlanAction::ManualDownload);
        assert_eq!(plan.blockers.len(), 2);
    }

    #[test]
    fn offline_plan_can_start_and_imports_by_hand() {
        // 没有 API key 也能开始：缺的 Mod 由用户自己下载后导入，按哈希核对。
        // 离线时没法核对 file_id 是否还有效，所以不再因此拦住计划。
        let plan = plan_install(&manifest(), &library(), InstallMode::Offline);
        assert_eq!(plan.items[1].action, PlanAction::ManualDownload);
        assert_eq!(plan.blockers.len(), 2);
        assert!(plan.blockers[0].contains("随包"));

        let mut m = manifest();
        m.mods.retain(|entry| entry.name != "随包的");
        m.config.clear();
        let missing_hash = plan_install(&m, &library(), InstallMode::Offline);
        assert_eq!(missing_hash.blockers.len(), 1);
        assert!(missing_hash.blockers[0].contains("SHA-256"));
        m.mods.retain(|entry| entry.name != "没有哈希的");
        let plan = plan_install(&m, &library(), InstallMode::Offline);
        assert!(plan.blockers.is_empty());
    }

    #[test]
    fn fully_present_pack_has_no_blockers() {
        let mut m = manifest();
        m.mods.retain(|entry| entry.name == "已有的");
        m.config.clear();
        let plan = plan_install(&m, &library(), InstallMode::Offline);
        assert!(plan.blockers.is_empty());
        assert_eq!(plan.items.len(), 1);
        assert_eq!(plan.items[0].action, PlanAction::Present);
    }
}

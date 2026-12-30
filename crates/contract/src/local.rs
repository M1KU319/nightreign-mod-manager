//! 本地导入。界面只能提交扫描得到的条目序号，不能指定安装路径或入口。
use super::ModKind;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanLocalModsRequest {
    pub scan_id: String,
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_pack_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelLocalScanRequest {
    pub scan_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalPreview {
    pub scan_id: String,
    pub name: String,
    /// 有随包清单时用于匹配已安装的整合包。
    pub pack_id: Option<String>,
    pub version: Option<String>,
    pub items: Vec<LocalItem>,
    pub targets: Vec<LocalTarget>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalItem {
    pub name: String,
    pub kind: ModKind,
    pub origin: String,
    pub entry: Option<String>,
    pub files: u32,
    pub bytes: u64,
    pub enabled: bool,
    /// 同批次中写入同一游戏资源路径，或使用同名入口的其它条目。
    pub overlaps: Vec<LocalOverlap>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalOverlap {
    pub index: u32,
    pub file: String,
}

/// 和预览条目按相同顺序排列。切换目标不需要重新解压。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalTarget {
    pub pack_id: String,
    pub changes: Vec<LocalChange>,
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalChange {
    pub replaces: Option<String>,
    pub identical: bool,
    pub blocked: Option<String>,
    pub conflicts: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallLocalModsRequest {
    pub scan_id: String,
    /// 留空新建，已有包只允许按 ID 追加或显式更新。
    pub pack_id: Option<String>,
    pub name: String,
    pub indices: Vec<u32>,
    pub trust_native: bool,
    pub confirm_changes: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalInstallResult {
    pub pack_id: String,
    pub name: String,
    pub added: u32,
    pub updated: u32,
    pub skipped: u32,
}

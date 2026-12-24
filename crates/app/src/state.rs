//! 宿主的持久状态：活动整合包、存档绑定、待创建的存档、备份、出发记录。
//!
//! 存在本程序自己的数据目录里，不在 Steam 云同步范围内。演示宿主不落盘。

use std::collections::BTreeMap;

use nightferry_contract::{BackupEntry, LaunchRecord};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct State {
    pub active_pack_id: Option<String>,
    /// 整合包标识 → 绑定的存档文件名。
    pub bindings: BTreeMap<String, String>,
    /// 名字已经取好、文件还没落盘的存档。me3 首次启动时从原版存档复制。
    pub pending: BTreeMap<String, PendingSave>,
    /// 存档文件名 → 用户打的标签。
    pub save_tags: BTreeMap<String, Vec<String>>,
    pub backups: Vec<BackupEntry>,
    pub launches: Vec<LaunchRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PendingSave {
    /// 底本：创建时选的存档。
    pub base_file: String,
    pub created_unix_ms: i64,
}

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
    pub launches: Vec<LaunchRecord>,
    /// 仅保存在本机，用于玩家主动重新扫描上次导入的来源，不写入分享码。
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub local_sources: BTreeMap<String, Vec<String>>,
    /// 账号之间可能有完全相同的文件名。
    pub accounts: BTreeMap<String, AccountState>,
    /// 旧版未记录归属的备份和多账号数据只保留，不自动还原到任何账号。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unassigned: Option<AccountState>,
    #[serde(flatten, skip_serializing)]
    pub legacy: AccountState,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct AccountState {
    pub damage_meter: bool,
    /// 整合包标识 → 绑定的存档文件名。
    pub bindings: BTreeMap<String, String>,
    /// 名字已经取好、文件还没落盘的存档。me3 首次启动时从原版存档复制。
    pub pending: BTreeMap<String, PendingSave>,
    /// 存档文件名 → 用户打的标签。
    pub save_tags: BTreeMap<String, Vec<String>>,
    pub backups: Vec<BackupEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PendingSave {
    /// 底本：创建时选的存档。
    pub base_file: String,
    pub created_unix_ms: i64,
}

/// 在同一目录完整写出、同步并替换。失败时不截断之前的状态、清单或战绩。
pub(crate) fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::{
        fs,
        io::Write,
        sync::atomic::{AtomicU64, Ordering},
    };

    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let parent = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    fs::create_dir_all(parent)?;
    let temp = parent.join(format!(
        ".nightferry-{}-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = fs::File::create_new(&temp)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let replaced = written.and_then(|()| fs::rename(&temp, path));
    if replaced.is_err() {
        let _ = fs::remove_file(temp);
    }
    replaced
}

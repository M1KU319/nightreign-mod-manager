//! 战绩按一次出击结算，和启动器的进程记录分开。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MatchOutcome {
    Victory,
    Defeat,
    Abandoned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MatchSource {
    Manual,
    File,
    DamageMeter,
    Corrected,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DamageMeterStatus {
    pub available: bool,
    pub enabled: bool,
    pub provided_packs: Vec<String>,
    pub disabled_packs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetDamageMeterRequest {
    pub steam_id: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MatchPlayer {
    pub name: String,
    pub nightfarer: Option<String>,
    /// 整场出击累计伤害。未采集和确实打了 0 点不同。
    pub damage: Option<u32>,
    /// 本局实际受到的伤害，可独立于输出伤害记录。兼容没有此字段的旧战绩。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage_taken: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MatchResult {
    pub nightlord: String,
    pub outcome: MatchOutcome,
    pub duration_seconds: Option<u32>,
    /// 第一位固定为本人，其余依次为队友。
    pub players: Vec<MatchPlayer>,
}

/// 外部统计工具写入本地收件目录的单局结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MatchFile {
    pub schema_version: u32,
    pub steam_id: String,
    pub match_id: String,
    pub finished_unix_ms: i64,
    pub result: MatchResult,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchRecord {
    pub match_id: String,
    pub finished_unix_ms: i64,
    pub source: MatchSource,
    pub result: MatchResult,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchReport {
    pub record: MatchRecord,
    pub recorded_damage: u64,
    /// 队员伤害没有收全时不提供全队总伤害或占比。
    pub team_damage: Option<u64>,
    pub shares_permille: Vec<Option<u16>>,
    pub recorded_damage_taken: u64,
    pub team_damage_taken: Option<u64>,
    pub taken_shares_permille: Vec<Option<u16>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchStats {
    pub victories: u32,
    pub defeats: u32,
    pub abandoned: u32,
    pub personal_damage: u64,
    pub recorded_matches: u32,
    pub best_damage: Option<u32>,
    pub personal_damage_taken: u64,
    pub recorded_taken_matches: u32,
    pub best_damage_taken: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchHistory {
    pub steam_id: String,
    pub inbox_dir: String,
    pub matches: Vec<MatchReport>,
    pub stats: MatchStats,
    pub saved_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchHistoryRequest {
    pub steam_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveMatchRequest {
    /// 新建时为空，修改时必须是当前账号下已有的战绩。
    pub match_id: Option<String>,
    pub finished_unix_ms: Option<i64>,
    pub result: MatchResult,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteMatchRequest {
    pub match_id: String,
}

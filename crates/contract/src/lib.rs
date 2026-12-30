//! 夜渡的数据契约：宿主（`nightferry-app`）与界面（`nightferry-ui`）之间传递的全部类型。
//!
//! 约定：
//!
//! - 字段一律以 camelCase 序列化，界面侧拿到即可直接使用。
//! - 这里只有数据，没有行为；规则放在 `nightferry-domain`。
//! - 时间用 Unix 毫秒，文件大小用字节，路径用字符串。
//! - 任何改动都是破坏性的：宿主与界面必须使用同一版本的契约。
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

mod local;
pub use local::*;
mod matches;
pub use matches::*;

/// 界面启动时、以及收到 `stateChanged` 事件后，一次取回的全量状态。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub environment: Environment,
    pub packs: Vec<PackSummary>,
    pub saves: Vec<SaveEntry>,
    /// 备份放在程序自己的数据目录里，不在 Steam 云同步范围内。
    pub backups: Vec<BackupEntry>,
    pub active_pack_id: Option<String>,
    pub recent_launches: Vec<LaunchRecord>,
    /// 为真时表示数据来自演示夹具（没有真实游戏的环境），界面需要明示。
    pub sample: bool,
}

/// 运行环境：游戏、me3、N 网账号与当前存档账号。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Environment {
    pub platform: String,
    pub data_dir: String,
    pub game_running: bool,
    pub game: GameStatus,
    pub me3: Me3Status,
    pub nexus: NexusStatus,
    pub save_account: Option<SaveAccount>,
    #[serde(default)]
    pub save_discovery: SaveDiscovery,
    #[serde(default)]
    pub damage_meter: DamageMeterStatus,
}

/// 扫描到的存档位置。SteamID64 必须以字符串穿过 JavaScript，避免精度丢失。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SaveDiscovery {
    pub root: Option<String>,
    pub accounts: Vec<SaveAccount>,
    pub active_steam_id: Option<String>,
    pub manual_steam_id: Option<String>,
    pub error: Option<String>,
    pub has_unassigned_data: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GameStatus {
    pub installed: bool,
    pub path: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Me3Status {
    pub installed: bool,
    /// 随客户端提供。即使文件损坏也需显示修复提示，而非让玩家安装另一个版本。
    #[serde(default)]
    pub bundled: bool,
    pub path: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NexusStatus {
    pub api_key_present: bool,
    /// `None` 表示尚未查询或查询失败。
    pub premium: Option<bool>,
    pub hourly_remaining: Option<u32>,
    pub daily_remaining: Option<u32>,
    pub reset_at_unix_ms: Option<i64>,
}

/// 存档目录按 Steam 账号分开；一个账号一个目录。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveAccount {
    pub steam_id: String,
    pub dir: String,
    pub vanilla_present: bool,
}

/// 一个整合包在列表里的摘要。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackSummary {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    pub mod_count: u32,
    pub enabled_count: u32,
    pub missing_count: u32,
    pub bound_save: Option<String>,
    pub readiness: Readiness,
    pub issues: Vec<Issue>,
    pub last_launched_unix_ms: Option<i64>,
    /// 只显示文件名，完整来源路径留在宿主。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_import: Option<String>,
}

/// 整合包详情：摘要加上按加载顺序排列的 Mod 行。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackDetail {
    pub summary: PackSummary,
    pub mods: Vec<ModRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModRow {
    /// 在清单里的位置，同时也是加载顺序。
    pub index: u32,
    pub name: String,
    pub source: ModSourceKind,
    /// 来源的可读说明，例如"N 网 · Mod 3 · 文件 12345"。
    pub origin: String,
    pub kind: ModKind,
    pub entry: Option<String>,
    pub version: Option<String>,
    /// 完整 sha256；界面自行截短显示。
    pub sha256: Option<String>,
    pub enabled: bool,
    pub state: ModState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModSourceKind {
    Nexus,
    Bundled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModKind {
    /// 一个 DLL，me3 里对应 `[[natives]]`。
    Native,
    /// 一整个资产目录，me3 里对应 `[[packages]]`。
    Package,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModState {
    /// 本地库里已有，且哈希与清单一致。
    Ready,
    /// 清单声明了哈希，但本地库里没有。
    Missing,
    /// 清单没有声明哈希，无法核对。
    Unverified,
}

/// 就绪程度：能否出发。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Readiness {
    Ready,
    /// 能出发，但有需要知道的事。
    Attention,
    /// 不能出发。
    Blocked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    Blocker,
    Warning,
    Note,
}

/// 一条具体的检查结论。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    /// 稳定的机器可读代码，例如 `game-version-mismatch`。
    pub code: String,
    pub severity: Severity,
    /// 出问题的对象，例如某个 Mod 名或存档文件名。
    pub subject: Option<String>,
    pub message: String,
    pub hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerificationReport {
    pub pack_id: String,
    pub readiness: Readiness,
    pub issues: Vec<Issue>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SaveRole {
    /// `NR0000.sl2`：原版存档，只读。
    Vanilla,
    Modded,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveEntry {
    pub file_name: String,
    pub role: SaveRole,
    pub size_bytes: u64,
    pub modified_unix_ms: i64,
    pub has_backup_companion: bool,
    pub bound_pack_id: Option<String>,
    pub bound_pack_name: Option<String>,
    /// 游戏运行期间所有存档都不可写；原版存档永远不可写。
    pub writable: bool,
    /// 文件还不存在：名字已经取好，等 me3 首次启动时从原版存档复制出来。
    pub pending: bool,
    /// 用户自己打的标签，按输入顺序去重排列。只是备注，不影响文件名和绑定。
    pub tags: Vec<String>,
}

/// 一份备份。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupEntry {
    pub id: String,
    pub save_file: String,
    pub created_unix_ms: i64,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchRecord {
    pub started_unix_ms: i64,
    pub pack_id: String,
    pub pack_name: String,
    pub save_file: String,
    pub mod_names: Vec<String>,
    pub outcome: LaunchOutcome,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum LaunchOutcome {
    Running,
    Exited { code: Option<i32> },
    Failed,
}

/// 粘贴分享码之后生成的安装计划。计划本身不改动任何东西。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallPlan {
    pub plan_id: String,
    #[serde(default)]
    pub pack_id: String,
    /// 只有本地已保存完全相同的清单时为真。
    #[serde(default)]
    pub installed: bool,
    /// 宿主已接入下载器。保存 API key 本身不会启用下载。
    #[serde(default)]
    pub can_download: bool,
    pub pack_name: String,
    pub pack_version: String,
    pub mode: InstallMode,
    pub items: Vec<PlanItem>,
    pub blockers: Vec<Issue>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallMode {
    /// 有 N 网 Premium，可经 API 全自动下载。
    Premium,
    /// 免费账号，逐个打开文件页，由 `nxm://` 接管下载。
    Free,
    /// 没有 API key。
    Offline,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanItem {
    pub name: String,
    pub action: PlanAction,
    pub detail: String,
    pub size_bytes: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlanAction {
    /// 本地库里已有。
    Present,
    /// 自动下载并校验。
    Download,
    /// 需要用户手动在浏览器里点下载。
    ManualDownload,
    /// 随包文件不在分享码里，需要另外拿到整合包文件夹或 zip。
    BundleMissing,
    /// 没有哈希可比对，下载后只能记录。
    Unverified,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareCode {
    pub code: String,
    pub length: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobHandle {
    pub job_id: String,
}

/// 宿主发往界面的事件。事件名固定为 `nightferry://event`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum AppEvent {
    /// 状态有变，界面应重新取快照。
    StateChanged { reason: String },
    JobProgress {
        job_id: String,
        phase: String,
        completed: u64,
        total: Option<u64>,
        message: String,
    },
    JobFinished {
        job_id: String,
        ok: bool,
        message: Option<String>,
    },
    LaunchChanged { record: LaunchRecord },
    /// 自动结算只发送已有的战绩 ID，退出游戏本身不触发结算。
    Settlement { steam_id: String, match_id: Option<String> },
    /// 补入历史、更新同局数据时只刷新列表，不打断当前操作。
    MatchesChanged { steam_id: String },
    MatchImportFailed { steam_id: String, message: String },
    /// 浏览器把 `nxm://` 链接交给了本程序。
    NxmReceived { link: String },
    /// 安装任务全部完成后按 `verify_pack` 做的一致性校验结果。
    InstallVerified {
        job_id: String,
        report: VerificationReport,
    },
    /// 用户把文件拖进了窗口。
    FilesDropped { paths: Vec<String> },
}

// ---- 命令入参 ----

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackRequest {
    pub pack_id: String,
}

/// 只允许选择扫描到的账号。空值恢复自动识别。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectSaveAccountRequest {
    pub steam_id: Option<String>,
}

/// 操作目标取自界面显示的账号，防止旧窗口或迟到的请求改写新账号的同名文件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountRequest<T> {
    pub steam_id: String,
    #[serde(flatten)]
    pub action: T,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSaveRequest {
    /// 以哪个存档为底本；原版存档只能作为底本，不能被覆盖。
    pub base_file: String,
    /// 建好后绑定给哪个整合包；为空则只创建不绑定。
    pub bind_to_pack_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NextSaveNameRequest {
    /// 准备绑到哪个整合包；为空表示只创建、不绑定。
    pub bind_to_pack_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupSaveRequest {
    pub file_name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreBackupRequest {
    pub backup_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetSaveTagsRequest {
    pub file_name: String,
    /// 新的标签列表，整份替换；空列表表示清空。
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BindSaveRequest {
    pub pack_id: String,
    /// `None` 表示解除绑定。
    pub save_file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetModEnabledRequest {
    pub pack_id: String,
    pub index: u32,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveModRequest {
    pub pack_id: String,
    pub from: u32,
    pub to: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareCodeRequest {
    pub pack_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanInstallRequest {
    pub code: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartInstallRequest {
    pub plan_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelJobRequest {
    pub job_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetNexusKeyRequest {
    pub api_key: String,
}

/// 对一份安装计划做某件事（打开文件页、导入文件）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanRequest {
    pub plan_id: String,
}

/// 手动导入用户下载好的文件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportFilesRequest {
    pub plan_id: String,
    /// 用户选中或拖进窗口的本地文件路径。
    pub paths: Vec<String>,
}

/// 一次手动导入的结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    /// 这次放进 Mod 库的 Mod 名。
    pub imported: Vec<String>,
    /// 哈希对不上清单的文件名。
    pub unmatched: Vec<String>,
    /// 读不了或入不了库的文件及原因。
    pub failed: Vec<String>,
    /// 计划里还缺文件的 Mod 名。
    pub still_missing: Vec<String>,
}

/// 宿主返回给界面的错误。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppError {
    pub code: String,
    pub message: String,
    pub hint: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_serializes_in_camel_case() {
        let snapshot = Snapshot {
            environment: Environment::default(),
            packs: vec![],
            saves: vec![],
            active_pack_id: None,
            recent_launches: vec![],
            backups: vec![],
            sample: true,
        };
        let json = serde_json::to_string(&snapshot).expect("序列化快照");
        assert!(json.contains("\"activePackId\""));
        assert!(json.contains("\"recentLaunches\""));
        assert!(json.contains("\"sample\":true"));
        assert!(json.contains("\"backups\":[]"));
    }

    #[test]
    fn launch_outcome_is_internally_tagged() {
        let outcome = LaunchOutcome::Exited { code: Some(0) };
        let json = serde_json::to_string(&outcome).expect("序列化结果");
        assert_eq!(json, r#"{"state":"exited","code":0}"#);
    }

    #[test]
    fn app_event_is_internally_tagged() {
        let event = AppEvent::StateChanged { reason: "pack-activated".into() };
        let json = serde_json::to_string(&event).expect("序列化事件");
        assert_eq!(json, r#"{"type":"stateChanged","reason":"pack-activated"}"#);
    }

    #[test]
    fn app_event_fields_serialize_in_camel_case() {
        let progress = AppEvent::JobProgress {
            job_id: "job-1".into(),
            phase: "waiting".into(),
            completed: 1,
            total: Some(2),
            message: "等待 nxm".into(),
        };
        assert_eq!(
            serde_json::to_string(&progress).expect("序列化进度"),
            r#"{"type":"jobProgress","jobId":"job-1","phase":"waiting","completed":1,"total":2,"message":"等待 nxm"}"#
        );
        let finished = AppEvent::JobFinished {
            job_id: "job-1".into(),
            ok: false,
            message: None,
        };
        assert_eq!(
            serde_json::to_string(&finished).expect("序列化结束"),
            r#"{"type":"jobFinished","jobId":"job-1","ok":false,"message":null}"#
        );
        let verified = AppEvent::InstallVerified {
            job_id: "job-1".into(),
            report: VerificationReport {
                pack_id: "with-friends".into(),
                readiness: Readiness::Blocked,
                issues: vec![],
            },
        };
        assert_eq!(
            serde_json::to_string(&verified).expect("序列化校验"),
            r#"{"type":"installVerified","jobId":"job-1","report":{"packId":"with-friends","readiness":"blocked","issues":[]}}"#
        );
    }

    #[test]
    fn requests_serialize_in_camel_case() {
        let next = NextSaveNameRequest { bind_to_pack_id: Some("my-pack".into()) };
        assert_eq!(
            serde_json::to_string(&next).expect("序列化"),
            r#"{"bindToPackId":"my-pack"}"#
        );
        let backup = BackupSaveRequest { file_name: "NR0000.sl2".into() };
        assert_eq!(
            serde_json::to_string(&backup).expect("序列化"),
            r#"{"fileName":"NR0000.sl2"}"#
        );
        let restore = RestoreBackupRequest { backup_id: "1".into() };
        assert_eq!(serde_json::to_string(&restore).expect("序列化"), r#"{"backupId":"1"}"#);
        let bind = BindSaveRequest { pack_id: "my-pack".into(), save_file: None };
        assert_eq!(
            serde_json::to_string(&bind).expect("序列化"),
            r#"{"packId":"my-pack","saveFile":null}"#
        );
        let tags = SetSaveTagsRequest {
            file_name: "NRP8E761E-01.sl2".into(),
            tags: vec!["改过数据".into()],
        };
        assert_eq!(
            serde_json::to_string(&tags).expect("序列化"),
            r#"{"fileName":"NRP8E761E-01.sl2","tags":["改过数据"]}"#
        );
    }
}

// ---- 浏览（N 网榜单） ----

/// 浏览页的榜单种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BrowseKind {
    /// 热门榜：v1 `trending.json`。
    Trending,
    /// 月榜：v1 没有月度热度端点，宿主用近一月更新近似（口径未核实，见 `note`）。
    Monthly,
    /// 最近更新：v1 `latest_updated.json`。
    LatestUpdated,
}

/// 浏览请求。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseRequest {
    pub kind: BrowseKind,
    /// 为真时忽略本地缓存重新拉取；限流退避仍然生效。
    #[serde(default)]
    pub refresh: bool,
}

/// 浏览页的一张条目卡片。字段名与口径来自公开资料推断，未经真实 API key 实测。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseItem {
    pub mod_id: u64,
    pub name: String,
    pub summary: String,
    pub author: String,
    pub version: String,
    pub downloads: u64,
    pub endorsements: u64,
    /// 最后更新时间（Unix 毫秒）；拿不到时为 `None`。
    pub updated_unix_ms: Option<i64>,
    pub picture_url: Option<String>,
}

/// 榜单结果的来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BrowseSource {
    Cache,
    Network,
}

/// 一个榜单的结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseList {
    pub kind: BrowseKind,
    pub items: Vec<BrowseItem>,
    /// 这份数据取到的时间（Unix 毫秒），界面用来提示缓存时间。
    pub fetched_unix_ms: i64,
    pub source: BrowseSource,
    /// 为真表示占位示例数据，不是 N 网的真实榜单。
    pub sample: bool,
    /// 数据口径说明，例如月榜用的是近一月更新近似。
    pub note: Option<String>,
    pub hourly_remaining: Option<u32>,
    pub daily_remaining: Option<u32>,
}

#[cfg(test)]
mod browse_tests {
    use super::*;

    #[test]
    fn browse_types_serialize_in_camel_case() {
        let request = BrowseRequest {
            kind: BrowseKind::LatestUpdated,
            refresh: true,
        };
        assert_eq!(
            serde_json::to_string(&request).expect("序列化"),
            r#"{"kind":"latestUpdated","refresh":true}"#
        );
        let list = BrowseList {
            kind: BrowseKind::Monthly,
            items: vec![BrowseItem {
                mod_id: 1,
                name: "示例".into(),
                summary: String::new(),
                author: "作者".into(),
                version: "1.0".into(),
                downloads: 10,
                endorsements: 2,
                updated_unix_ms: Some(1_700_000_000_000),
                picture_url: None,
            }],
            fetched_unix_ms: 1_700_000_000_000,
            source: BrowseSource::Cache,
            sample: true,
            note: None,
            hourly_remaining: Some(99),
            daily_remaining: Some(999),
        };
        let json = serde_json::to_string(&list).expect("序列化榜单");
        assert!(json.contains(r#""kind":"monthly""#));
        assert!(json.contains(r#""fetchedUnixMs":1700000000000"#));
        assert!(json.contains(r#""source":"cache""#));
        assert!(json.contains(r#""updatedUnixMs":1700000000000"#));
        assert!(json.contains(r#""hourlyRemaining":99"#));
    }
}

#[cfg(test)]
mod import_tests {
    use super::*;

    #[test]
    fn import_request_serializes_in_camel_case() {
        let request = ImportFilesRequest { plan_id: "plan-1".into(), paths: vec!["/tmp/a.zip".into()] };
        assert_eq!(
            serde_json::to_string(&request).expect("序列化"),
            r#"{"planId":"plan-1","paths":["/tmp/a.zip"]}"#
        );
        let result = ImportResult {
            imported: vec!["夜雨".into()],
            unmatched: vec![],
            failed: vec![],
            still_missing: vec!["练习模式".into()],
        };
        let json = serde_json::to_string(&result).expect("序列化");
        assert!(json.contains(r#""stillMissing":["练习模式"]"#));
    }

    #[test]
    fn files_dropped_event_serializes_in_camel_case() {
        let event = AppEvent::FilesDropped { paths: vec!["/tmp/a.zip".into()] };
        assert_eq!(
            serde_json::to_string(&event).expect("序列化事件"),
            r#"{"type":"filesDropped","paths":["/tmp/a.zip"]}"#
        );
    }
}

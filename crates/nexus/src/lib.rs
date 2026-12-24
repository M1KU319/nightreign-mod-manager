//! N 网（Nexus Mods）客户端。
//!
//! 只用 v1 REST。它覆盖了本项目需要的全部查询（元数据、文件列表、榜单、下载链接），
//! 而且是稳定文档化的接口；v2 GraphQL 官方仍标注为开发中，留作以后丰富浏览页时再评估。
//!
//! 2026-12 核实过的事实：
//!
//! - 基础地址 `https://api.nexusmods.com/v1`，`apikey` 请求头；无 key 返回 401。
//! - 限流响应头 `X-RL-Hourly-Limit`、`X-RL-Hourly-Remaining`、`X-RL-Hourly-Reset`、
//!   `X-RL-Daily-Limit`、`X-RL-Daily-Remaining`、`X-RL-Daily-Reset`；超限返回 429。
//!   两处官方文档给出的具体数值互相冲突，所以一律以响应头为准。
//! - `download_link.json`：Premium 直接返回链接数组；非 Premium 必须带上 nxm 链接里的
//!   `key` 与 `expires`，否则 403。
//! - 可接受使用政策要求公共应用带 `Application-Name` 与 `Application-Version` 请求头，
//!   不得使用个人 key，也不得在服务端保存用户 key。
//! - 公开 API 不提供 sha256；文件哈希只能由下载方自己计算。
//! - 2026-12 用公开资料（Nexus-Mods/node-nexus-api 仓库的类型定义与调用路径）复核：
//!   v1 的榜单端点只有 `trending.json`、`latest_updated.json`、`latest_added.json`，
//!   **没有月度热度榜单端点**；`updated.json?period=1m` 返回的是近一月有文件/活动更新的
//!   `{ mod_id, latest_file_update, latest_mod_activity }` 条目。因此 `monthly` 用
//!   `updated.json?period=1m` 的前几个 `mod_id` 再逐个取 `mod_info` 近似，属于尚未实测的假设。
//! - 榜单响应字段名（`mods` 外层、`mod_downloads`、`endorsement_count`、`updated_timestamp` 等）
//!   与上述类型定义一致，但没有对照官方 schema 或真实 API key 的返回实测；缺失字段按默认值兜底。
#![forbid(unsafe_code)]

use async_trait::async_trait;
use thiserror::Error;

pub const V1_BASE: &str = "https://api.nexusmods.com/v1";
/// 《黑夜君临》在 N 网的域名。
pub const NIGHTREIGN_DOMAIN: &str = "eldenringnightreign";
/// `monthly` 近似月榜最多取多少个 Mod 详情（每个详情都是一次请求，要节省限流额度）。
pub const MONTHLY_LIMIT: usize = 10;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum NexusError {
    #[error("没有 N 网 API key")]
    MissingApiKey,
    #[error("N 网拒绝了请求（401）：API key 无效或已过期")]
    Unauthorized,
    #[error("N 网拒绝了请求（403）：{0}")]
    Forbidden(String),
    #[error("N 网限流（429），请在 {reset_unix_s} 秒后重试")]
    RateLimited { reset_unix_s: u64 },
    #[error("N 网返回 {status}：{body}")]
    Status { status: u16, body: String },
    #[error("请求 N 网失败：{0}")]
    Transport(String),
    #[error("无法解析 N 网的响应：{0}")]
    Decode(String),
    #[error("nxm 链接无效：{0}")]
    Nxm(String),
}

/// 一条 `nxm://` 链接。
///
/// 格式：`nxm://{domain}/mods/{mod_id}/files/{file_id}?key=…&expires=…&user_id=…`。
/// `key` 与 `expires` 只有非 Premium 用户的链接才有。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NxmLink {
    pub domain: String,
    pub mod_id: u64,
    pub file_id: u64,
    pub key: Option<String>,
    pub expires: Option<u64>,
    pub user_id: Option<u64>,
}

/// 非 Premium 用户换取下载链接所需的凭据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NxmKey {
    pub key: String,
    pub expires: u64,
}

impl NxmLink {
    /// 解析链接。任何不符合格式的内容都算无效：链接来自浏览器，不能信任。
    pub fn parse(url: &str) -> Result<Self, NexusError> {
        let invalid = |reason: &str| NexusError::Nxm(reason.to_owned());
        let rest = url.trim().strip_prefix("nxm://").ok_or_else(|| invalid("不是 nxm 链接"))?;
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let parts: Vec<&str> = path.split('/').collect();
        if parts.len() != 5 || parts[1] != "mods" || parts[3] != "files" {
            return Err(invalid("路径应为 /mods/{mod_id}/files/{file_id}"));
        }
        let domain = parts[0];
        if domain.is_empty() || !domain.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return Err(invalid("域名不合法"));
        }
        let number = |value: &str, what: &str| {
            value.parse::<u64>().ok().filter(|n| *n > 0).ok_or_else(|| invalid(what))
        };
        let mod_id = number(parts[2], "mod_id 不是正整数")?;
        let file_id = number(parts[4], "file_id 不是正整数")?;
        let mut link = NxmLink { domain: domain.to_owned(), mod_id, file_id, key: None, expires: None, user_id: None };
        for pair in query.split('&').filter(|p| !p.is_empty()) {
            let (name, value) = pair.split_once('=').ok_or_else(|| invalid("查询参数格式不对"))?;
            match name {
                "key" if !value.is_empty() => link.key = Some(value.to_owned()),
                "expires" => link.expires = Some(number(value, "expires 不是正整数")?),
                "user_id" => link.user_id = Some(number(value, "user_id 不是正整数")?),
                _ => {}
            }
        }
        if link.key.is_some() != link.expires.is_some() {
            return Err(invalid("key 与 expires 必须同时出现"));
        }
        Ok(link)
    }

    /// 换下载链接用的凭据；Premium 链接没有。
    pub fn key(&self) -> Option<NxmKey> {
        match (&self.key, self.expires) {
            (Some(key), Some(expires)) => Some(NxmKey { key: key.clone(), expires }),
            _ => None,
        }
    }
}

/// 最近一次响应里的限流状态。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RateLimit {
    pub hourly_limit: Option<u32>,
    pub hourly_remaining: Option<u32>,
    pub hourly_reset_unix_s: Option<u64>,
    pub daily_limit: Option<u32>,
    pub daily_remaining: Option<u32>,
    pub daily_reset_unix_s: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserInfo {
    pub user_id: u64,
    pub name: String,
    pub is_premium: bool,
    pub is_supporter: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModInfo {
    pub mod_id: u64,
    pub domain: String,
    pub name: String,
    pub summary: String,
    pub version: String,
    pub author: String,
    pub downloads: u64,
    pub endorsements: u64,
    pub updated_unix_s: Option<i64>,
    pub picture_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModFile {
    pub file_id: u64,
    pub mod_id: u64,
    pub name: String,
    pub version: String,
    /// N 网的分类名，例如 `MAIN`、`UPDATE`、`OPTIONAL`。
    pub category: String,
    pub is_primary: bool,
    pub size_bytes: u64,
    pub uploaded_unix_s: Option<i64>,
    /// N 网只给 md5；sha256 要下载方自己算。
    pub md5: Option<String>,
}

/// 对 N 网的只读访问。
#[async_trait]
pub trait NexusClient: Send + Sync {
    fn has_api_key(&self) -> bool;
    /// 最近一次响应里的限流状态。
    fn rate_limit(&self) -> RateLimit;
    async fn user(&self) -> Result<UserInfo, NexusError>;
    async fn mod_info(&self, domain: &str, mod_id: u64) -> Result<ModInfo, NexusError>;
    async fn mod_files(&self, domain: &str, mod_id: u64) -> Result<Vec<ModFile>, NexusError>;
    /// 取某个文件的下载链接。Premium 传 `None`；非 Premium 必须传 nxm 链接里的凭据。
    async fn download_links(
        &self,
        domain: &str,
        mod_id: u64,
        file_id: u64,
        key: Option<&NxmKey>,
    ) -> Result<Vec<String>, NexusError>;
    async fn trending(&self, domain: &str) -> Result<Vec<ModInfo>, NexusError>;
    async fn latest_updated(&self, domain: &str) -> Result<Vec<ModInfo>, NexusError>;
    /// 月榜。v1 没有月度热度榜单端点：用 `updated.json?period=1m` 的近一月更新列表，
    /// 取前 [`MONTHLY_LIMIT`] 个 `mod_id` 逐个查详情近似（未核实，需要真实 key 验证）。
    async fn monthly(&self, domain: &str) -> Result<Vec<ModInfo>, NexusError>;
}

/// 一次 HTTP 请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

/// 一次 HTTP 响应。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// 发送 HTTP 请求的通道。正式实现用 reqwest；测试里换成假的。
#[async_trait]
pub trait HttpTransport: Send + Sync {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, NexusError>;
}

pub mod client;

pub use client::{HttpNexusClient, ReqwestTransport};

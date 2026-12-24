//! N 网浏览：热门 / 月榜 / 最近更新三个榜单，带本地缓存与限流退避。
//!
//! - 字段与端点核对说明见 `nightferry_nexus` 的模块文档；月榜没有 v1 端点，用
//!   `updated.json?period=1m` 的前几个 Mod 详情近似，属于未核实的假设，结果里的 `note` 会说明。
//! - 缓存放在 `<数据目录>/cache/nexus/`：每个榜单一个 JSON 文件（带取回时间），
//!   另有 `limits.json` 记录最近一次响应的限流额度、窗口重置时间和 429 退避截止时间。
//! - API key 从 `<数据目录>/nexus/api-key` 读取，找不到时回落到环境变量 `NEXUS_API_KEY`。

use std::{
    fs,
    path::{Path, PathBuf},
};

use nightferry_contract::{AppError, BrowseItem, BrowseKind, BrowseList, BrowseRequest, BrowseSource};
use nightferry_nexus::{
    HttpNexusClient, ModInfo, NexusClient, NexusError, RateLimit, ReqwestTransport, NIGHTREIGN_DOMAIN,
};
use serde::{Deserialize, Serialize};

use super::{app_error, now_ms, platform_error, Host};

/// 发往 N 网的应用名（可接受使用政策要求带上）。
const APP_NAME: &str = "夜渡";
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 榜单缓存有效期：榜单内容变化不快，尽量省下用户的限流额度。
const TRENDING_TTL_MS: i64 = 3 * 60 * 60 * 1000;
const MONTHLY_TTL_MS: i64 = 12 * 60 * 60 * 1000;
const LATEST_UPDATED_TTL_MS: i64 = 60 * 60 * 1000;

/// 缓存文件里保存的内容。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CachedList {
    fetched_unix_ms: i64,
    items: Vec<BrowseItem>,
}

/// 持续到磁盘的限流状态。时间一律存绝对 Unix 秒，方便跨次启动继续退避。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct LimitState {
    hourly_remaining: Option<u32>,
    hourly_reset_at_unix_s: Option<u64>,
    daily_remaining: Option<u32>,
    daily_reset_at_unix_s: Option<u64>,
    /// 收到 429 后的退避截止时间；在此之前不再发请求。
    backoff_until_unix_s: Option<u64>,
}

impl Host {
    /// 取一个榜单：先看本地缓存；缓存过期、没有缓存或 `refresh` 时走 N 网并更新缓存。
    ///
    /// 没有 API key 时返回 `nexus-missing-key`；限流或 429 退避期内返回 `nexus-rate-limited`。
    pub fn browse_list(&self, request: &BrowseRequest) -> Result<BrowseList, AppError> {
        let data_dir = self.platform.app_data_dir().map_err(platform_error)?;
        let cache_dir = data_dir.join("cache").join("nexus");
        let api_key = host_api_key(&data_dir);
        if api_key.is_none() {
            return Err(missing_key_error());
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| app_error("nexus-runtime", format!("无法启动 N 网请求：{error}")))?;
        let now = now_ms();
        runtime.block_on(async move {
            let transport = ReqwestTransport::new().map_err(map_nexus_error)?;
            let client = HttpNexusClient::new(transport, api_key, APP_NAME, APP_VERSION);
            browse_list_with(&client, NIGHTREIGN_DOMAIN, &cache_dir, request, now).await
        })
    }
}

/// 可注入客户端与时钟的核心逻辑，测试直接调用这里。
pub(crate) async fn browse_list_with(
    client: &dyn NexusClient,
    domain: &str,
    cache_dir: &Path,
    request: &BrowseRequest,
    now_unix_ms: i64,
) -> Result<BrowseList, AppError> {
    if !client.has_api_key() {
        return Err(missing_key_error());
    }
    let now_s = now_unix_ms.max(0) as u64 / 1000;

    if !request.refresh {
        if let Some(cached) = read_cache(cache_dir, request.kind) {
            if now_unix_ms.saturating_sub(cached.fetched_unix_ms) < ttl_ms(request.kind) {
                let limits = read_limits(cache_dir);
                return Ok(BrowseList {
                    kind: request.kind,
                    items: cached.items,
                    fetched_unix_ms: cached.fetched_unix_ms,
                    source: BrowseSource::Cache,
                    sample: false,
                    note: note_for(request.kind),
                    hourly_remaining: limits.hourly_remaining,
                    daily_remaining: limits.daily_remaining,
                });
            }
        }
    }

    let mut limits = read_limits(cache_dir);
    if let Some(wait_s) = rate_wait_seconds(&limits, now_s) {
        return Err(rate_limited_error(wait_s));
    }

    let items = match fetch_items(client, domain, request.kind).await {
        Ok(items) => items,
        Err(NexusError::RateLimited { reset_unix_s }) => {
            limits.backoff_until_unix_s = Some(now_s.saturating_add(reset_unix_s));
            apply_rate_limit(&mut limits, client.rate_limit(), now_s);
            write_limits(cache_dir, &limits);
            return Err(rate_limited_error(reset_unix_s));
        }
        Err(error) => return Err(map_nexus_error(error)),
    };

    limits.backoff_until_unix_s = None;
    apply_rate_limit(&mut limits, client.rate_limit(), now_s);
    write_limits(cache_dir, &limits);
    let cached = CachedList {
        fetched_unix_ms: now_unix_ms,
        items: items.clone(),
    };
    if let Err(error) = write_cache(cache_dir, request.kind, &cached) {
        // 缓存写不进去不影响这次展示，下次再试。
        eprintln!("夜渡：无法写入 N 网榜单缓存：{error}");
    }
    Ok(BrowseList {
        kind: request.kind,
        items,
        fetched_unix_ms: now_unix_ms,
        source: BrowseSource::Network,
        sample: false,
        note: note_for(request.kind),
        hourly_remaining: limits.hourly_remaining,
        daily_remaining: limits.daily_remaining,
    })
}

async fn fetch_items(client: &dyn NexusClient, domain: &str, kind: BrowseKind) -> Result<Vec<BrowseItem>, NexusError> {
    let mods = match kind {
        BrowseKind::Trending => client.trending(domain).await?,
        BrowseKind::Monthly => client.monthly(domain).await?,
        BrowseKind::LatestUpdated => client.latest_updated(domain).await?,
    };
    Ok(mods.into_iter().map(browse_item).collect())
}

fn browse_item(info: ModInfo) -> BrowseItem {
    BrowseItem {
        mod_id: info.mod_id,
        name: info.name,
        summary: info.summary,
        author: info.author,
        version: info.version,
        downloads: info.downloads,
        endorsements: info.endorsements,
        // N 网 v1 的时间戳按 Unix 秒解析（未用真实 key 实测），契约里统一用毫秒。
        updated_unix_ms: info.updated_unix_s.map(|seconds| seconds.saturating_mul(1000)),
        picture_url: info.picture_url,
    }
}

fn ttl_ms(kind: BrowseKind) -> i64 {
    match kind {
        BrowseKind::Trending => TRENDING_TTL_MS,
        BrowseKind::Monthly => MONTHLY_TTL_MS,
        BrowseKind::LatestUpdated => LATEST_UPDATED_TTL_MS,
    }
}

fn cache_file_name(kind: BrowseKind) -> &'static str {
    match kind {
        BrowseKind::Trending => "trending.json",
        BrowseKind::Monthly => "monthly.json",
        BrowseKind::LatestUpdated => "latest_updated.json",
    }
}

fn note_for(kind: BrowseKind) -> Option<String> {
    let common = "N 网 v1 响应字段名按公开类型定义解析，尚未用真实 API key 实测。";
    Some(match kind {
        BrowseKind::Monthly => format!(
            "月榜：v1 没有月度热度榜单端点，这里用 updated.json?period=1m 的近一月更新列表前几个 Mod 近似（口径与字段未核实）。{common}"
        ),
        _ => common.to_owned(),
    })
}

/// 从限流状态算出还要等多少秒；不需要等返回 `None`。
fn rate_wait_seconds(limits: &LimitState, now_s: u64) -> Option<u64> {
    if let Some(until) = limits.backoff_until_unix_s {
        if until > now_s {
            return Some(until - now_s);
        }
    }
    if limits.hourly_remaining == Some(0) {
        if let Some(reset) = limits.hourly_reset_at_unix_s {
            if reset > now_s {
                return Some(reset - now_s);
            }
        }
    }
    if limits.daily_remaining == Some(0) {
        if let Some(reset) = limits.daily_reset_at_unix_s {
            if reset > now_s {
                return Some(reset - now_s);
            }
        }
    }
    None
}

/// 把响应头里的相对重置秒数换算成绝对时间，只在额度用尽时记重置时间。
fn apply_rate_limit(state: &mut LimitState, limit: RateLimit, now_s: u64) {
    state.hourly_remaining = limit.hourly_remaining;
    state.hourly_reset_at_unix_s = if limit.hourly_remaining == Some(0) {
        limit.hourly_reset_unix_s.map(|seconds| now_s.saturating_add(seconds))
    } else {
        None
    };
    state.daily_remaining = limit.daily_remaining;
    state.daily_reset_at_unix_s = if limit.daily_remaining == Some(0) {
        limit.daily_reset_unix_s.map(|seconds| now_s.saturating_add(seconds))
    } else {
        None
    };
}

pub(super) fn api_key_path(data_dir: &Path) -> PathBuf {
    data_dir.join("nexus").join("api-key")
}

fn read_api_key_from(data_dir: &Path) -> Option<String> {
    fs::read_to_string(api_key_path(data_dir))
        .ok()
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
}

pub(super) fn host_api_key(data_dir: &Path) -> Option<String> {
    read_api_key_from(data_dir).or_else(|| {
        std::env::var("NEXUS_API_KEY")
            .ok()
            .map(|key| key.trim().to_owned())
            .filter(|key| !key.is_empty())
    })
}

fn read_cache(cache_dir: &Path, kind: BrowseKind) -> Option<CachedList> {
    let text = fs::read_to_string(cache_dir.join(cache_file_name(kind))).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_cache(cache_dir: &Path, kind: BrowseKind, cached: &CachedList) -> Result<(), std::io::Error> {
    fs::create_dir_all(cache_dir)?;
    let bytes = serde_json::to_vec_pretty(cached).map_err(std::io::Error::other)?;
    fs::write(cache_dir.join(cache_file_name(kind)), bytes)
}

fn read_limits(cache_dir: &Path) -> LimitState {
    fs::read_to_string(cache_dir.join("limits.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write_limits(cache_dir: &Path, limits: &LimitState) {
    let written = fs::create_dir_all(cache_dir)
        .and_then(|_| serde_json::to_vec_pretty(limits).map_err(std::io::Error::other))
        .and_then(|bytes| fs::write(cache_dir.join("limits.json"), bytes));
    if let Err(error) = written {
        eprintln!("夜渡：无法保存 N 网限流状态：{error}");
    }
}

fn missing_key_error() -> AppError {
    AppError {
        code: "nexus-missing-key".to_owned(),
        message: "没有 N 网 API key".to_owned(),
        hint: Some(
            "在 N 网账号设置里生成自己的 API key，保存到 <数据目录>/nexus/api-key（或设置环境变量 NEXUS_API_KEY）后重试。"
                .to_owned(),
        ),
    }
}

fn rate_limited_error(wait_seconds: u64) -> AppError {
    AppError {
        code: "nexus-rate-limited".to_owned(),
        message: format!("N 网限流中，请在 {wait_seconds} 秒后重试"),
        hint: Some("已经缓存的榜单会保留；等待限流窗口重置后再刷新。".to_owned()),
    }
}

fn map_nexus_error(error: NexusError) -> AppError {
    match error {
        NexusError::MissingApiKey => missing_key_error(),
        NexusError::Unauthorized => AppError {
            code: "nexus-unauthorized".to_owned(),
            message: "N 网拒绝了请求（401）：API key 无效或已过期".to_owned(),
            hint: Some("在 N 网账号设置里换一个 API key 后重试。".to_owned()),
        },
        NexusError::Forbidden(body) => AppError {
            code: "nexus-forbidden".to_owned(),
            message: format!("N 网拒绝了请求（403）：{body}"),
            hint: None,
        },
        NexusError::RateLimited { reset_unix_s } => rate_limited_error(reset_unix_s),
        NexusError::Status { status, body } => AppError {
            code: "nexus-status".to_owned(),
            message: format!("N 网返回 {status}：{body}"),
            hint: None,
        },
        NexusError::Transport(message) => AppError {
            code: "nexus-transport".to_owned(),
            message: format!("请求 N 网失败：{message}"),
            hint: Some("检查网络连接后重试。".to_owned()),
        },
        NexusError::Decode(message) => AppError {
            code: "nexus-decode".to_owned(),
            message: format!("无法解析 N 网的响应：{message}"),
            hint: Some("N 网接口返回的字段可能变了；榜单字段尚未用真实 key 实测。".to_owned()),
        },
        NexusError::Nxm(message) => app_error("nexus-nxm", format!("nxm 链接无效：{message}")),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        path::PathBuf,
        sync::{Arc, Mutex},
    };

    use async_trait::async_trait;
    use nightferry_nexus::{ModFile, NxmKey, UserInfo};

    use super::*;

    #[derive(Default)]
    struct FakeInner {
        has_key: bool,
        results: Mutex<Vec<Result<Vec<ModInfo>, NexusError>>>,
        calls: Mutex<Vec<String>>,
        rate_limit: Mutex<RateLimit>,
    }

    #[derive(Clone)]
    struct FakeClient {
        inner: Arc<FakeInner>,
    }

    impl FakeClient {
        fn with_key() -> Self {
            Self {
                inner: Arc::new(FakeInner {
                    has_key: true,
                    ..FakeInner::default()
                }),
            }
        }

        fn without_key() -> Self {
            Self::default()
        }

        fn push_result(&self, result: Result<Vec<ModInfo>, NexusError>) {
            self.inner.results.lock().expect("结果队列").push(result);
        }

        fn set_rate_limit(&self, limit: RateLimit) {
            *self.inner.rate_limit.lock().expect("限流状态") = limit;
        }

        fn calls(&self) -> Vec<String> {
            self.inner.calls.lock().expect("调用记录").clone()
        }

        fn next(&self, kind: &str) -> Result<Vec<ModInfo>, NexusError> {
            self.inner.calls.lock().expect("调用记录").push(kind.to_owned());
            let mut results = self.inner.results.lock().expect("结果队列");
            if results.is_empty() {
                return Err(NexusError::Transport("没有预设的假响应".to_owned()));
            }
            results.remove(0)
        }
    }

    impl Default for FakeClient {
        fn default() -> Self {
            Self {
                inner: Arc::new(FakeInner::default()),
            }
        }
    }

    #[async_trait]
    impl NexusClient for FakeClient {
        fn has_api_key(&self) -> bool {
            self.inner.has_key
        }

        fn rate_limit(&self) -> RateLimit {
            self.inner.rate_limit.lock().expect("限流状态").clone()
        }

        async fn user(&self) -> Result<UserInfo, NexusError> {
            Err(NexusError::Transport("测试未使用 user".to_owned()))
        }

        async fn mod_info(&self, _domain: &str, _mod_id: u64) -> Result<ModInfo, NexusError> {
            Err(NexusError::Transport("测试未使用 mod_info".to_owned()))
        }

        async fn mod_files(&self, _domain: &str, _mod_id: u64) -> Result<Vec<ModFile>, NexusError> {
            Err(NexusError::Transport("测试未使用 mod_files".to_owned()))
        }

        async fn download_links(
            &self,
            _domain: &str,
            _mod_id: u64,
            _file_id: u64,
            _key: Option<&NxmKey>,
        ) -> Result<Vec<String>, NexusError> {
            Err(NexusError::Transport("测试未使用 download_links".to_owned()))
        }

        async fn trending(&self, _domain: &str) -> Result<Vec<ModInfo>, NexusError> {
            self.next("trending")
        }

        async fn latest_updated(&self, _domain: &str) -> Result<Vec<ModInfo>, NexusError> {
            self.next("latest_updated")
        }

        async fn monthly(&self, _domain: &str) -> Result<Vec<ModInfo>, NexusError> {
            self.next("monthly")
        }
    }

    fn temp_cache(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nightferry-browse-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn mod_info(mod_id: u64, name: &str) -> ModInfo {
        ModInfo {
            mod_id,
            domain: NIGHTREIGN_DOMAIN.to_owned(),
            name: name.to_owned(),
            summary: "示例简介".to_owned(),
            version: "1.2.3".to_owned(),
            author: "示例作者".to_owned(),
            downloads: 98765,
            endorsements: 432,
            updated_unix_s: Some(1_710_000_000),
            picture_url: Some("https://example.invalid/pic.jpg".to_owned()),
        }
    }

    fn request(kind: BrowseKind) -> BrowseRequest {
        BrowseRequest {
            kind,
            refresh: false,
        }
    }

    #[tokio::test]
    async fn trending_parses_items_and_writes_cache() {
        let dir = temp_cache("parse");
        let client = FakeClient::with_key();
        client.push_result(Ok(vec![mod_info(1, "热门一号"), mod_info(2, "热门二号")]));
        client.set_rate_limit(RateLimit {
            hourly_remaining: Some(99),
            daily_remaining: Some(999),
            ..RateLimit::default()
        });
        let list = browse_list_with(&client, NIGHTREIGN_DOMAIN, &dir, &request(BrowseKind::Trending), 1_000_000)
            .await
            .expect("榜单");
        assert_eq!(list.kind, BrowseKind::Trending);
        assert_eq!(list.source, BrowseSource::Network);
        assert!(!list.sample);
        assert_eq!(list.fetched_unix_ms, 1_000_000);
        assert_eq!(list.hourly_remaining, Some(99));
        assert_eq!(list.daily_remaining, Some(999));
        assert!(list.note.as_deref().unwrap_or_default().contains("未"));
        assert_eq!(list.items.len(), 2);
        assert_eq!(list.items[0].mod_id, 1);
        assert_eq!(list.items[0].name, "热门一号");
        assert_eq!(list.items[0].downloads, 98765);
        assert_eq!(list.items[0].endorsements, 432);
        assert_eq!(list.items[0].updated_unix_ms, Some(1_710_000_000_000));
        assert_eq!(list.items[1].name, "热门二号");
        assert!(dir.join("trending.json").exists());
        assert!(dir.join("limits.json").exists());
        assert_eq!(client.calls(), ["trending"]);
    }

    #[tokio::test]
    async fn fresh_cache_is_returned_without_network() {
        let dir = temp_cache("hit");
        let client = FakeClient::with_key();
        client.push_result(Ok(vec![mod_info(1, "热门一号")]));
        client.set_rate_limit(RateLimit {
            hourly_remaining: Some(42),
            daily_remaining: Some(420),
            ..RateLimit::default()
        });
        browse_list_with(&client, NIGHTREIGN_DOMAIN, &dir, &request(BrowseKind::Trending), 1_000_000)
            .await
            .expect("首次");
        let cached = browse_list_with(
            &client,
            NIGHTREIGN_DOMAIN,
            &dir,
            &request(BrowseKind::Trending),
            1_000_000 + ttl_ms(BrowseKind::Trending) - 1,
        )
        .await
        .expect("缓存命中");
        assert_eq!(cached.source, BrowseSource::Cache);
        assert_eq!(cached.fetched_unix_ms, 1_000_000);
        assert_eq!(cached.items.len(), 1);
        assert_eq!(cached.items[0].name, "热门一号");
        assert_eq!(cached.hourly_remaining, Some(42));
        assert_eq!(client.calls().len(), 1, "缓存未过期不应再发请求");
    }

    #[tokio::test]
    async fn expired_cache_refetches_and_refresh_bypasses_fresh_cache() {
        let dir = temp_cache("expire");
        let client = FakeClient::with_key();
        client.push_result(Ok(vec![mod_info(1, "第一次")]));
        client.push_result(Ok(vec![mod_info(2, "过期后")]));
        client.push_result(Ok(vec![mod_info(3, "强刷")]));
        let ttl = ttl_ms(BrowseKind::Trending);
        browse_list_with(&client, NIGHTREIGN_DOMAIN, &dir, &request(BrowseKind::Trending), 1_000_000)
            .await
            .expect("首次");
        let expired = browse_list_with(&client, NIGHTREIGN_DOMAIN, &dir, &request(BrowseKind::Trending), 1_000_000 + ttl)
            .await
            .expect("过期后重新取");
        assert_eq!(expired.source, BrowseSource::Network);
        assert_eq!(expired.items[0].name, "过期后");
        assert_eq!(expired.fetched_unix_ms, 1_000_000 + ttl);
        assert_eq!(client.calls().len(), 2);

        let refreshed = browse_list_with(
            &client,
            NIGHTREIGN_DOMAIN,
            &dir,
            &BrowseRequest {
                kind: BrowseKind::Trending,
                refresh: true,
            },
            1_000_000 + ttl + 1,
        )
        .await
        .expect("强刷");
        assert_eq!(refreshed.source, BrowseSource::Network);
        assert_eq!(refreshed.items[0].name, "强刷");
        assert_eq!(client.calls().len(), 3);
    }

    #[tokio::test]
    async fn rate_limited_429_sets_backoff_and_skips_network() {
        let dir = temp_cache("backoff");
        let client = FakeClient::with_key();
        client.push_result(Err(NexusError::RateLimited { reset_unix_s: 120 }));
        let now = 1_000_000_000i64;
        let error = browse_list_with(&client, NIGHTREIGN_DOMAIN, &dir, &request(BrowseKind::Trending), now)
            .await
            .expect_err("429");
        assert_eq!(error.code, "nexus-rate-limited");
        assert!(error.message.contains("120"), "提示等待时间：{}", error.message);
        assert_eq!(client.calls().len(), 1);

        client.push_result(Ok(vec![mod_info(1, "恢复")]));
        let error = browse_list_with(&client, NIGHTREIGN_DOMAIN, &dir, &request(BrowseKind::Trending), now + 30_000)
            .await
            .expect_err("退避中");
        assert_eq!(error.code, "nexus-rate-limited");
        assert!(error.message.contains("90"), "剩余等待时间：{}", error.message);
        assert_eq!(client.calls().len(), 1, "退避期内不应再发请求");

        let list = browse_list_with(&client, NIGHTREIGN_DOMAIN, &dir, &request(BrowseKind::Trending), now + 121_000)
            .await
            .expect("退避结束");
        assert_eq!(list.source, BrowseSource::Network);
        assert_eq!(list.items[0].name, "恢复");
        assert_eq!(client.calls().len(), 2);
    }

    #[tokio::test]
    async fn exhausted_hourly_window_blocks_until_reset() {
        let dir = temp_cache("hourly");
        let client = FakeClient::with_key();
        client.push_result(Ok(vec![mod_info(1, "一次")]));
        client.set_rate_limit(RateLimit {
            hourly_remaining: Some(0),
            hourly_reset_unix_s: Some(600),
            daily_remaining: Some(7),
            daily_reset_unix_s: Some(9000),
            ..RateLimit::default()
        });
        let now = 1_000_000_000i64;
        browse_list_with(&client, NIGHTREIGN_DOMAIN, &dir, &request(BrowseKind::Trending), now)
            .await
            .expect("首次");

        client.push_result(Ok(vec![mod_info(2, "重置后")]));
        let refresh = BrowseRequest {
            kind: BrowseKind::Trending,
            refresh: true,
        };
        let error = browse_list_with(&client, NIGHTREIGN_DOMAIN, &dir, &refresh, now + 1_000)
            .await
            .expect_err("小时额度用尽");
        assert_eq!(error.code, "nexus-rate-limited");
        assert!(error.message.contains("599"), "{}", error.message);
        assert_eq!(client.calls().len(), 1);

        let list = browse_list_with(&client, NIGHTREIGN_DOMAIN, &dir, &refresh, now + 601_000)
            .await
            .expect("小时窗口已重置");
        assert_eq!(list.items[0].name, "重置后");
        assert_eq!(client.calls().len(), 2);
    }

    #[tokio::test]
    async fn exhausted_daily_window_blocks_until_reset() {
        let dir = temp_cache("daily");
        let client = FakeClient::with_key();
        client.push_result(Ok(vec![mod_info(1, "一次")]));
        client.set_rate_limit(RateLimit {
            hourly_remaining: Some(5),
            daily_remaining: Some(0),
            daily_reset_unix_s: Some(3600),
            ..RateLimit::default()
        });
        let now = 1_000_000_000i64;
        browse_list_with(&client, NIGHTREIGN_DOMAIN, &dir, &request(BrowseKind::Trending), now)
            .await
            .expect("首次");

        let refresh = BrowseRequest {
            kind: BrowseKind::Trending,
            refresh: true,
        };
        let error = browse_list_with(&client, NIGHTREIGN_DOMAIN, &dir, &refresh, now + 1_000)
            .await
            .expect_err("天额度用尽");
        assert_eq!(error.code, "nexus-rate-limited");
        assert!(error.message.contains("3599"), "{}", error.message);
        assert_eq!(client.calls().len(), 1);

        client.push_result(Ok(vec![mod_info(2, "第二天")]));
        let list = browse_list_with(&client, NIGHTREIGN_DOMAIN, &dir, &refresh, now + 3_601_000)
            .await
            .expect("天窗口已重置");
        assert_eq!(list.items[0].name, "第二天");
        assert_eq!(client.calls().len(), 2);
    }

    #[tokio::test]
    async fn missing_api_key_returns_clear_error_without_requests() {
        let dir = temp_cache("no-key");
        let client = FakeClient::without_key();
        let error = browse_list_with(&client, NIGHTREIGN_DOMAIN, &dir, &request(BrowseKind::Trending), 1_000_000)
            .await
            .expect_err("没有 key");
        assert_eq!(error.code, "nexus-missing-key");
        assert!(error.message.contains("API key"), "{}", error.message);
        assert!(error.hint.is_some());
        assert!(client.calls().is_empty(), "没有 key 时不应发出请求");
        assert!(!dir.join("trending.json").exists(), "没有 key 时不应写缓存");
    }

    #[tokio::test]
    async fn monthly_and_latest_updated_use_their_own_cache_and_endpoint() {
        let dir = temp_cache("kinds");
        let client = FakeClient::with_key();
        client.push_result(Ok(vec![mod_info(3, "月榜条目")]));
        client.push_result(Ok(vec![mod_info(4, "最近更新条目")]));
        let now = 1_000_000i64;
        let monthly = browse_list_with(&client, NIGHTREIGN_DOMAIN, &dir, &request(BrowseKind::Monthly), now)
            .await
            .expect("月榜");
        assert_eq!(monthly.kind, BrowseKind::Monthly);
        assert!(monthly.note.as_deref().unwrap_or_default().contains("月榜"));
        assert!(monthly.note.as_deref().unwrap_or_default().contains("未核实"));
        let latest = browse_list_with(&client, NIGHTREIGN_DOMAIN, &dir, &request(BrowseKind::LatestUpdated), now)
            .await
            .expect("最近更新");
        assert_eq!(latest.kind, BrowseKind::LatestUpdated);
        assert_eq!(latest.items[0].name, "最近更新条目");
        assert_eq!(client.calls(), ["monthly", "latest_updated"]);
        assert!(dir.join("monthly.json").exists());
        assert!(dir.join("latest_updated.json").exists());
    }

    #[test]
    fn api_key_is_read_from_data_dir_file() {
        let dir = temp_cache("keyfile");
        assert_eq!(read_api_key_from(&dir), None);
        fs::create_dir_all(dir.join("nexus")).expect("目录");
        fs::write(api_key_path(&dir), "  secret-key \n").expect("写 key");
        assert_eq!(read_api_key_from(&dir).as_deref(), Some("secret-key"));
    }
}

//! [`NexusClient`] 的 HTTP 实现。
//!
//! 所有端点都相对 [`V1_BASE`]，每次请求带上 `apikey`、`Application-Name` 与
//! `Application-Version` 请求头。请求通过 [`HttpTransport`] 发出：生产环境用
//! [`ReqwestTransport`]，测试里换成假的传输层。

use std::{sync::Mutex, time::Duration};

use async_trait::async_trait;
use serde::Deserialize;

use crate::{
    HttpRequest, HttpResponse, HttpTransport, ModFile, ModInfo, NexusClient, NexusError, NxmKey,
    RateLimit, UserInfo, MONTHLY_LIMIT, V1_BASE,
};

/// 创建连接的超时。
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// 单次请求的总超时。
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// 发往 N 网的 User-Agent。
pub const USER_AGENT: &str = concat!("Nightferry/", env!("CARGO_PKG_VERSION"));

/// 请求 N 网时附带的 `Accept` 头。
const ACCEPT_JSON: &str = "application/json";
/// 429 响应里既没有 `X-RL-Hourly-Reset` 也没有 `X-RL-Daily-Reset` 时的默认等待秒数。
const DEFAULT_RATE_LIMIT_RESET_S: u64 = 60;

/// 用 reqwest 发请求的传输层。只支持 GET。
#[derive(Debug, Clone)]
pub struct ReqwestTransport {
    client: reqwest::Client,
}

impl ReqwestTransport {
    /// 创建传输层：连接超时 10 秒、总超时 60 秒，并设置明确的 User-Agent。
    pub fn new() -> Result<Self, NexusError> {
        let client = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .user_agent(USER_AGENT)
            .build()
            .map_err(|e| NexusError::Transport(e.to_string()))?;
        Ok(Self { client })
    }
}

#[async_trait]
impl HttpTransport for ReqwestTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, NexusError> {
        if !request.method.eq_ignore_ascii_case("GET") {
            return Err(NexusError::Transport(format!(
                "只支持 GET，收到 {}",
                request.method
            )));
        }
        let mut builder = self.client.get(&request.url);
        for (name, value) in &request.headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        let response = builder
            .send()
            .await
            .map_err(|e| NexusError::Transport(e.to_string()))?;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .filter_map(|(name, value)| {
                value
                    .to_str()
                    .ok()
                    .map(|value| (name.as_str().to_owned(), value.to_owned()))
            })
            .collect();
        let body = response
            .bytes()
            .await
            .map_err(|e| NexusError::Transport(e.to_string()))?
            .to_vec();
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

/// 基于 [`HttpTransport`] 的 N 网客户端。
pub struct HttpNexusClient<T: HttpTransport> {
    transport: T,
    api_key: Option<String>,
    app_name: String,
    app_version: String,
    rate_limit: Mutex<RateLimit>,
}

impl<T: HttpTransport> HttpNexusClient<T> {
    /// 创建客户端。`api_key` 为 `None` 或空白时，除了 `has_api_key()` 之外的调用都返回
    /// [`NexusError::MissingApiKey`]，不会发出请求。
    pub fn new(
        transport: T,
        api_key: Option<String>,
        app_name: &str,
        app_version: &str,
    ) -> Self {
        let api_key = api_key
            .map(|key| key.trim().to_owned())
            .filter(|key| !key.is_empty());
        Self {
            transport,
            api_key,
            app_name: app_name.to_owned(),
            app_version: app_version.to_owned(),
            rate_limit: Mutex::new(RateLimit::default()),
        }
    }

    /// 发一次 GET 请求并处理状态码；`query` 里的参数会做百分号编码。
    async fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Vec<u8>, NexusError> {
        let api_key = self.api_key.as_deref().ok_or(NexusError::MissingApiKey)?;
        let mut url = format!("{V1_BASE}{path}");
        if !query.is_empty() {
            url.push('?');
            for (index, (name, value)) in query.iter().enumerate() {
                if index > 0 {
                    url.push('&');
                }
                url.push_str(&encode_query_value(name));
                url.push('=');
                url.push_str(&encode_query_value(value));
            }
        }
        let request = HttpRequest {
            method: "GET".to_owned(),
            url,
            headers: vec![
                ("apikey".to_owned(), api_key.to_owned()),
                ("Application-Name".to_owned(), self.app_name.clone()),
                ("Application-Version".to_owned(), self.app_version.clone()),
                ("Accept".to_owned(), ACCEPT_JSON.to_owned()),
            ],
            body: None,
        };

        let response = self.transport.send(request).await?;
        // 限流状态以最近一次响应为准。
        *self
            .rate_limit
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = parse_rate_limit(&response.headers);

        if (200..300).contains(&response.status) {
            return Ok(response.body);
        }
        let body = String::from_utf8_lossy(&response.body).into_owned();
        Err(match response.status {
            401 => NexusError::Unauthorized,
            403 => NexusError::Forbidden(body),
            429 => NexusError::RateLimited {
                reset_unix_s: rate_limit_reset_s(&response.headers),
            },
            status => NexusError::Status { status, body },
        })
    }

    /// 解析 `{"mods": [...]}` 形式的榜单响应。
    async fn mod_list(&self, path: &str) -> Result<Vec<ModInfo>, NexusError> {
        let body = self.get(path, &[]).await?;
        let raw: RawMods = decode(&body)?;
        Ok(raw.mods.into_iter().map(ModInfo::from).collect())
    }
}

#[async_trait]
impl<T: HttpTransport> NexusClient for HttpNexusClient<T> {
    fn has_api_key(&self) -> bool {
        self.api_key.is_some()
    }

    fn rate_limit(&self) -> RateLimit {
        self.rate_limit
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    async fn user(&self) -> Result<UserInfo, NexusError> {
        let body = self.get("/user.json", &[]).await?;
        let raw: RawUser = decode(&body)?;
        Ok(raw.into())
    }

    async fn mod_info(&self, domain: &str, mod_id: u64) -> Result<ModInfo, NexusError> {
        let body = self
            .get(&format!("/games/{domain}/mods/{mod_id}.json"), &[])
            .await?;
        let raw: RawMod = decode(&body)?;
        Ok(raw.into())
    }

    async fn mod_files(&self, domain: &str, mod_id: u64) -> Result<Vec<ModFile>, NexusError> {
        let body = self
            .get(&format!("/games/{domain}/mods/{mod_id}/files.json"), &[])
            .await?;
        let raw: RawFiles = decode(&body)?;
        Ok(raw.files.into_iter().map(ModFile::from).collect())
    }

    async fn download_links(
        &self,
        domain: &str,
        mod_id: u64,
        file_id: u64,
        key: Option<&NxmKey>,
    ) -> Result<Vec<String>, NexusError> {
        let path = format!("/games/{domain}/mods/{mod_id}/files/{file_id}/download_link.json");
        let expires;
        let query: Vec<(&str, &str)> = match key {
            Some(key) => {
                expires = key.expires.to_string();
                vec![("key", key.key.as_str()), ("expires", expires.as_str())]
            }
            None => Vec::new(),
        };
        let body = self.get(&path, &query).await?;
        let links: Vec<RawDownloadLink> = decode(&body)?;
        Ok(links.into_iter().map(|link| link.uri).collect())
    }

    async fn trending(&self, domain: &str) -> Result<Vec<ModInfo>, NexusError> {
        self.mod_list(&format!("/games/{domain}/mods/trending.json"))
            .await
    }

    async fn latest_updated(&self, domain: &str) -> Result<Vec<ModInfo>, NexusError> {
        self.mod_list(&format!("/games/{domain}/mods/latest_updated.json"))
            .await
    }

    /// 月榜近似：v1 没有月度热度榜单端点，用 `updated.json?period=1m` 取近一月有更新的 Mod，
    /// 按最近活动时间倒序取前 [`MONTHLY_LIMIT`] 个，再逐个取详情。
    ///
    /// 端点、响应形状（顶层数组或 `{"mods": [...]}`）与字段名都来自公开资料推断，
    /// 没有真实 API key 实测过；单个详情取失败时跳过该条，遇到鉴权/限流错误则直接返回。
    async fn monthly(&self, domain: &str) -> Result<Vec<ModInfo>, NexusError> {
        let body = self
            .get(&format!("/games/{domain}/mods/updated.json"), &[("period", "1m")])
            .await?;
        let raw: RawUpdates = decode(&body)?;
        let mut updates = raw.into_vec();
        let activity = |update: &RawUpdate| {
            update
                .latest_mod_activity
                .or(update.latest_file_update)
                .unwrap_or_default()
        };
        updates.sort_by(|a, b| activity(b).cmp(&activity(a)));
        let mut seen = std::collections::BTreeSet::new();
        let mut mods = Vec::new();
        for update in updates {
            if update.mod_id == 0 || !seen.insert(update.mod_id) {
                continue;
            }
            if seen.len() > MONTHLY_LIMIT {
                break;
            }
            match self.mod_info(domain, update.mod_id).await {
                Ok(info) => mods.push(info),
                Err(error @ NexusError::MissingApiKey)
                | Err(error @ NexusError::Unauthorized)
                | Err(error @ NexusError::RateLimited { .. }) => return Err(error),
                Err(_) => continue,
            }
        }
        Ok(mods)
    }
}

/// 按 RFC 3986 对查询参数做百分号编码，只保留非保留字符。
fn encode_query_value(value: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(char::from(byte));
            }
            other => {
                // 写入 String 不会失败。
                let _ = write!(out, "%{other:02X}");
            }
        }
    }
    out
}

/// 从响应头里按大小写不敏感的名字取一个值。
fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

fn header_u32(headers: &[(String, String)], name: &str) -> Option<u32> {
    header_value(headers, name)?.trim().parse().ok()
}

fn header_u64(headers: &[(String, String)], name: &str) -> Option<u64> {
    header_value(headers, name)?.trim().parse().ok()
}

/// 解析最近的 `X-RL-*` 限流响应头；缺失或无法解析的项为 `None`。
fn parse_rate_limit(headers: &[(String, String)]) -> RateLimit {
    RateLimit {
        hourly_limit: header_u32(headers, "x-rl-hourly-limit"),
        hourly_remaining: header_u32(headers, "x-rl-hourly-remaining"),
        hourly_reset_unix_s: header_u64(headers, "x-rl-hourly-reset"),
        daily_limit: header_u32(headers, "x-rl-daily-limit"),
        daily_remaining: header_u32(headers, "x-rl-daily-remaining"),
        daily_reset_unix_s: header_u64(headers, "x-rl-daily-reset"),
    }
}

/// 429 时建议的等待秒数：标准 `Retry-After`（整数秒）优先，其次小时窗口的重置时间，
/// 再次天窗口，都没有时用 60。HTTP-date 形式的 `Retry-After` 暂不解析，会回落到 `X-RL-*`。
fn rate_limit_reset_s(headers: &[(String, String)]) -> u64 {
    header_u64(headers, "retry-after")
        .or_else(|| header_u64(headers, "x-rl-hourly-reset"))
        .or_else(|| header_u64(headers, "x-rl-daily-reset"))
        .unwrap_or(DEFAULT_RATE_LIMIT_RESET_S)
}

fn decode<T: for<'de> Deserialize<'de>>(body: &[u8]) -> Result<T, NexusError> {
    serde_json::from_slice(body).map_err(|e| NexusError::Decode(e.to_string()))
}

// ---- v1 响应的原始结构。字段缺失时用默认值兜底，避免一个可选字段缺失就整条失败。 ----

#[derive(Debug, Deserialize)]
struct RawUser {
    #[serde(default)]
    user_id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    is_premium: bool,
    #[serde(default)]
    is_supporter: bool,
}

impl From<RawUser> for UserInfo {
    fn from(raw: RawUser) -> Self {
        Self {
            user_id: raw.user_id,
            name: raw.name,
            is_premium: raw.is_premium,
            is_supporter: raw.is_supporter,
        }
    }
}

#[derive(Debug, Deserialize)]
struct RawMod {
    #[serde(default)]
    mod_id: u64,
    #[serde(default)]
    domain_name: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    mod_downloads: u64,
    #[serde(default)]
    endorsement_count: u64,
    #[serde(default)]
    updated_timestamp: Option<i64>,
    #[serde(default)]
    picture_url: Option<String>,
}

impl From<RawMod> for ModInfo {
    fn from(raw: RawMod) -> Self {
        Self {
            mod_id: raw.mod_id,
            domain: raw.domain_name,
            name: raw.name,
            summary: raw.summary,
            version: raw.version,
            author: raw.author,
            downloads: raw.mod_downloads,
            endorsements: raw.endorsement_count,
            updated_unix_s: raw.updated_timestamp,
            picture_url: raw.picture_url,
        }
    }
}

#[derive(Debug, Deserialize)]
struct RawMods {
    #[serde(default)]
    mods: Vec<RawMod>,
}

/// `updated.json?period=1m` 的条目。字段名来自公开类型定义，未实测。
#[derive(Debug, Deserialize)]
struct RawUpdate {
    #[serde(default)]
    mod_id: u64,
    #[serde(default)]
    latest_file_update: Option<i64>,
    #[serde(default)]
    latest_mod_activity: Option<i64>,
}

/// `updated.json` 既可能直接返回数组，也可能包在 `mods` 里；两种都接受。
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RawUpdates {
    Wrapped { #[serde(default)] mods: Vec<RawUpdate> },
    Direct(Vec<RawUpdate>),
}

impl RawUpdates {
    fn into_vec(self) -> Vec<RawUpdate> {
        match self {
            RawUpdates::Wrapped { mods } => mods,
            RawUpdates::Direct(updates) => updates,
        }
    }
}

#[derive(Debug, Deserialize)]
struct RawFiles {
    #[serde(default)]
    files: Vec<RawFile>,
}

#[derive(Debug, Deserialize)]
struct RawFile {
    #[serde(default)]
    file_id: u64,
    #[serde(default)]
    mod_id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    category_name: String,
    #[serde(default)]
    is_primary: bool,
    #[serde(default)]
    size_in_bytes: u64,
    #[serde(default)]
    uploaded_timestamp: Option<i64>,
    #[serde(default)]
    md5: Option<String>,
}

impl From<RawFile> for ModFile {
    fn from(raw: RawFile) -> Self {
        Self {
            file_id: raw.file_id,
            mod_id: raw.mod_id,
            name: raw.name,
            version: raw.version,
            category: raw.category_name,
            is_primary: raw.is_primary,
            size_bytes: raw.size_in_bytes,
            uploaded_unix_s: raw.uploaded_timestamp,
            md5: raw.md5,
        }
    }
}

#[derive(Debug, Deserialize)]
struct RawDownloadLink {
    #[serde(default, rename = "URI")]
    uri: String,
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use async_trait::async_trait;

    use super::*;
    use crate::{NxmKey, NxmLink, NIGHTREIGN_DOMAIN};

    const TEST_KEY: &str = "test-api-key";
    const APP_NAME: &str = "夜渡";
    const APP_VERSION: &str = "0.1.0";

    #[derive(Default)]
    struct FakeState {
        responses: Vec<(String, HttpResponse)>,
        requests: Vec<HttpRequest>,
    }

    /// 按完整 URL 匹配预设响应的假传输层，并记录收到的每个请求。
    #[derive(Clone, Default)]
    struct FakeTransport {
        state: Arc<Mutex<FakeState>>,
    }

    impl FakeTransport {
        fn new() -> Self {
            Self::default()
        }

        fn on(&self, url: impl Into<String>, response: HttpResponse) -> &Self {
            self.state
                .lock()
                .unwrap()
                .responses
                .push((url.into(), response));
            self
        }

        fn requests(&self) -> Vec<HttpRequest> {
            self.state.lock().unwrap().requests.clone()
        }
    }

    #[async_trait]
    impl HttpTransport for FakeTransport {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, NexusError> {
            let mut state = self.state.lock().unwrap();
            state.requests.push(request.clone());
            state
                .responses
                .iter()
                .find(|(url, _)| *url == request.url)
                .map(|(_, response)| response.clone())
                .ok_or_else(|| NexusError::Transport(format!("没有为 {} 预设响应", request.url)))
        }
    }

    fn json_response(status: u16, headers: &[(&str, &str)], value: serde_json::Value) -> HttpResponse {
        HttpResponse {
            status,
            headers: headers
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            body: serde_json::to_vec(&value).expect("测试数据应能序列化"),
        }
    }

    fn text_response(status: u16, headers: &[(&str, &str)], body: &str) -> HttpResponse {
        HttpResponse {
            status,
            headers: headers
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            body: body.as_bytes().to_vec(),
        }
    }

    fn client_with_key(fake: &FakeTransport) -> HttpNexusClient<FakeTransport> {
        HttpNexusClient::new(fake.clone(), Some(TEST_KEY.to_owned()), APP_NAME, APP_VERSION)
    }

    fn api_url(path: &str) -> String {
        format!("{V1_BASE}{path}")
    }

    fn game_url(rest: &str) -> String {
        api_url(&format!("/games/{NIGHTREIGN_DOMAIN}/mods/{rest}"))
    }

    /// 一份典型的 v1 Mod 响应。
    fn sample_mod(mod_id: u64, name: &str) -> serde_json::Value {
        serde_json::json!({
            "name": name,
            "summary": "示例简介",
            "description": "<p>示例描述</p>",
            "picture_url": "https://staticdelivery.nexusmods.com/mods/7800/images/1.jpg",
            "mod_id": mod_id,
            "game_id": 7800,
            "domain_name": NIGHTREIGN_DOMAIN,
            "version": "1.2.3",
            "category_id": 1,
            "category_name": "Gameplay",
            "adult_content": false,
            "author": "夜渡测试作者",
            "uploaded_by": "夜渡测试作者",
            "mod_downloads": 98765,
            "mod_unique_downloads": 43210,
            "endorsement_count": 432,
            "created_timestamp": 1_700_000_000i64,
            "updated_timestamp": 1_710_000_000i64,
            "allow_ratings": true
        })
    }

    /// 一份典型的 v1 `user.json` 响应。
    fn sample_user() -> serde_json::Value {
        serde_json::json!({
            "user_id": 1234567,
            "key": TEST_KEY,
            "name": "NightferryTester",
            "is_premium": true,
            "is_supporter": false,
            "email": "tester@example.com",
            "profile_url": "https://www.nexusmods.com/users/1234567"
        })
    }

    /// 一份典型的 v1 `download_link.json` 响应（这里只关心 `URI`）。
    fn sample_download_links() -> serde_json::Value {
        serde_json::json!([
            {
                "name": "主文件",
                "short_name": "main",
                "URI": "https://cf-files.nexusmods.com/cdn/7800/4321/main.zip",
                "mod_id": 4321,
                "file_id": 111,
                "game_id": 7800,
                "mod_name": "夜渡示例 Mod",
                "file_name": "main.zip",
                "md5": "d41d8cd98f00b204e9800998ecf8427e",
                "version": "1.2.3",
                "file_size": 1048576
            },
            {
                "URI": "https://cf-files.nexusmods.com/cdn/7800/4321/mirror.zip"
            }
        ])
    }

    // ---- 请求头与 URL ----

    #[tokio::test]
    async fn requests_carry_headers_and_hit_expected_urls() {
        let fake = FakeTransport::new();
        fake.on(api_url("/user.json"), json_response(200, &[], sample_user()));
        fake.on(game_url("4321.json"), json_response(200, &[], sample_mod(4321, "A")));
        fake.on(
            game_url("4321/files.json"),
            json_response(200, &[], serde_json::json!({ "files": [] })),
        );
        fake.on(
            game_url("4321/files/111/download_link.json"),
            json_response(200, &[], serde_json::json!([])),
        );
        fake.on(
            game_url("trending.json"),
            json_response(200, &[], serde_json::json!({ "mods": [] })),
        );
        fake.on(
            game_url("latest_updated.json"),
            json_response(200, &[], serde_json::json!({ "mods": [] })),
        );

        let client = client_with_key(&fake);
        assert!(client.has_api_key());
        client.user().await.unwrap();
        client.mod_info(NIGHTREIGN_DOMAIN, 4321).await.unwrap();
        client.mod_files(NIGHTREIGN_DOMAIN, 4321).await.unwrap();
        client
            .download_links(NIGHTREIGN_DOMAIN, 4321, 111, None)
            .await
            .unwrap();
        client.trending(NIGHTREIGN_DOMAIN).await.unwrap();
        client.latest_updated(NIGHTREIGN_DOMAIN).await.unwrap();

        let expected_urls = vec![
            format!("{V1_BASE}/user.json"),
            format!("{V1_BASE}/games/{NIGHTREIGN_DOMAIN}/mods/4321.json"),
            format!("{V1_BASE}/games/{NIGHTREIGN_DOMAIN}/mods/4321/files.json"),
            format!("{V1_BASE}/games/{NIGHTREIGN_DOMAIN}/mods/4321/files/111/download_link.json"),
            format!("{V1_BASE}/games/{NIGHTREIGN_DOMAIN}/mods/trending.json"),
            format!("{V1_BASE}/games/{NIGHTREIGN_DOMAIN}/mods/latest_updated.json"),
        ];
        let requests = fake.requests();
        assert_eq!(requests.len(), expected_urls.len());
        for (request, expected_url) in requests.iter().zip(&expected_urls) {
            assert_eq!(request.method, "GET");
            assert_eq!(request.url, *expected_url);
            assert!(request.body.is_none());
            assert!(
                request
                    .headers
                    .iter()
                    .any(|(k, v)| k == "apikey" && v == TEST_KEY),
                "缺少 apikey 头：{:?}",
                request.headers
            );
            assert!(
                request
                    .headers
                    .iter()
                    .any(|(k, v)| k == "Application-Name" && v == APP_NAME)
            );
            assert!(
                request
                    .headers
                    .iter()
                    .any(|(k, v)| k == "Application-Version" && v == APP_VERSION)
            );
        }
    }

    // ---- 缺少 key ----

    #[tokio::test]
    async fn missing_api_key_never_sends_request() {
        let fake = FakeTransport::new();
        let client = HttpNexusClient::new(fake.clone(), None, APP_NAME, APP_VERSION);
        assert!(!client.has_api_key());
        assert_eq!(client.user().await, Err(NexusError::MissingApiKey));
        assert_eq!(
            client.mod_info(NIGHTREIGN_DOMAIN, 1).await,
            Err(NexusError::MissingApiKey)
        );
        assert_eq!(
            client.mod_files(NIGHTREIGN_DOMAIN, 1).await,
            Err(NexusError::MissingApiKey)
        );
        assert_eq!(
            client.download_links(NIGHTREIGN_DOMAIN, 1, 2, None).await,
            Err(NexusError::MissingApiKey)
        );
        assert_eq!(
            client.trending(NIGHTREIGN_DOMAIN).await,
            Err(NexusError::MissingApiKey)
        );
        assert_eq!(
            client.latest_updated(NIGHTREIGN_DOMAIN).await,
            Err(NexusError::MissingApiKey)
        );
        assert_eq!(
            client.monthly(NIGHTREIGN_DOMAIN).await,
            Err(NexusError::MissingApiKey)
        );
        assert!(fake.requests().is_empty(), "没有 key 时不应发出请求");
        assert_eq!(client.rate_limit(), RateLimit::default());
    }

    #[tokio::test]
    async fn blank_api_key_counts_as_missing() {
        let fake = FakeTransport::new();
        let client = HttpNexusClient::new(fake.clone(), Some("   ".to_owned()), APP_NAME, APP_VERSION);
        assert!(!client.has_api_key());
        assert_eq!(client.user().await, Err(NexusError::MissingApiKey));
        assert!(fake.requests().is_empty());
    }

    // ---- 状态码 ----

    #[tokio::test]
    async fn unauthorized_maps_401() {
        let fake = FakeTransport::new();
        fake.on(
            api_url("/user.json"),
            text_response(401, &[], "{\"error\":\"unauthorized\"}"),
        );
        let client = client_with_key(&fake);
        assert_eq!(client.user().await, Err(NexusError::Unauthorized));
    }

    #[tokio::test]
    async fn forbidden_maps_403_with_body() {
        let fake = FakeTransport::new();
        fake.on(game_url("1.json"), text_response(403, &[], "Invalid key"));
        let client = client_with_key(&fake);
        assert_eq!(
            client.mod_info(NIGHTREIGN_DOMAIN, 1).await,
            Err(NexusError::Forbidden("Invalid key".to_owned()))
        );
    }

    #[tokio::test]
    async fn other_status_keeps_status_and_body() {
        let fake = FakeTransport::new();
        fake.on(game_url("trending.json"), text_response(404, &[], "Not Found"));
        fake.on(game_url("1/files.json"), text_response(500, &[], "server error"));
        let client = client_with_key(&fake);
        assert_eq!(
            client.trending(NIGHTREIGN_DOMAIN).await,
            Err(NexusError::Status {
                status: 404,
                body: "Not Found".to_owned()
            })
        );
        assert_eq!(
            client.mod_files(NIGHTREIGN_DOMAIN, 1).await,
            Err(NexusError::Status {
                status: 500,
                body: "server error".to_owned()
            })
        );
    }

    #[tokio::test]
    async fn rate_limited_uses_hourly_reset_and_updates_rate_limit() {
        let fake = FakeTransport::new();
        fake.on(
            api_url("/user.json"),
            json_response(
                429,
                &[
                    ("X-RL-Hourly-Limit", "2500"),
                    ("X-RL-Hourly-Remaining", "0"),
                    ("X-RL-Hourly-Reset", "1800"),
                    ("X-RL-Daily-Limit", "20000"),
                    ("X-RL-Daily-Remaining", "0"),
                    ("X-RL-Daily-Reset", "40000"),
                ],
                serde_json::json!({ "error": "rate limited" }),
            ),
        );
        let client = client_with_key(&fake);
        assert_eq!(
            client.user().await,
            Err(NexusError::RateLimited { reset_unix_s: 1800 })
        );
        assert_eq!(
            client.rate_limit(),
            RateLimit {
                hourly_limit: Some(2500),
                hourly_remaining: Some(0),
                hourly_reset_unix_s: Some(1800),
                daily_limit: Some(20000),
                daily_remaining: Some(0),
                daily_reset_unix_s: Some(40000),
            }
        );
    }

    #[tokio::test]
    async fn rate_limited_falls_back_to_daily_reset_then_60() {
        let fake = FakeTransport::new();
        fake.on(
            api_url("/user.json"),
            text_response(429, &[("x-rl-daily-reset", "3600")], "slow down"),
        );
        fake.on(game_url("trending.json"), text_response(429, &[], "slow down"));
        let client = client_with_key(&fake);

        assert_eq!(
            client.user().await,
            Err(NexusError::RateLimited { reset_unix_s: 3600 })
        );
        assert_eq!(
            client.rate_limit(),
            RateLimit {
                daily_reset_unix_s: Some(3600),
                ..RateLimit::default()
            }
        );

        assert_eq!(
            client.trending(NIGHTREIGN_DOMAIN).await,
            Err(NexusError::RateLimited { reset_unix_s: 60 })
        );
        assert_eq!(client.rate_limit(), RateLimit::default());
    }

    #[tokio::test]
    async fn retry_after_header_takes_priority_on_429() {
        let fake = FakeTransport::new();
        fake.on(
            api_url("/user.json"),
            text_response(
                429,
                &[
                    ("Retry-After", "42"),
                    ("X-RL-Hourly-Reset", "1800"),
                    ("X-RL-Daily-Reset", "40000"),
                ],
                "slow down",
            ),
        );
        let client = client_with_key(&fake);
        assert_eq!(
            client.user().await,
            Err(NexusError::RateLimited { reset_unix_s: 42 })
        );
    }

    // ---- 限流响应头 ----

    #[tokio::test]
    async fn rate_limit_headers_are_parsed_case_insensitively() {
        let fake = FakeTransport::new();
        fake.on(
            api_url("/user.json"),
            json_response(
                200,
                &[
                    ("x-rl-hourly-limit", "500"),
                    ("X-RL-HOURLY-REMAINING", "499"),
                    ("X-rl-hourly-reset", "1234"),
                    ("X-RL-Daily-Limit", "5000"),
                    ("x-rl-daily-remaining", "4999"),
                    ("X-RL-DAILY-RESET", "5678"),
                ],
                sample_user(),
            ),
        );
        let client = client_with_key(&fake);
        assert_eq!(client.rate_limit(), RateLimit::default());
        client.user().await.unwrap();
        assert_eq!(
            client.rate_limit(),
            RateLimit {
                hourly_limit: Some(500),
                hourly_remaining: Some(499),
                hourly_reset_unix_s: Some(1234),
                daily_limit: Some(5000),
                daily_remaining: Some(4999),
                daily_reset_unix_s: Some(5678),
            }
        );
    }

    #[tokio::test]
    async fn unparsable_rate_limit_headers_are_ignored() {
        let fake = FakeTransport::new();
        fake.on(
            api_url("/user.json"),
            json_response(
                200,
                &[("X-RL-Hourly-Limit", "many"), ("X-RL-Daily-Remaining", "7")],
                sample_user(),
            ),
        );
        let client = client_with_key(&fake);
        client.user().await.unwrap();
        assert_eq!(
            client.rate_limit(),
            RateLimit {
                daily_remaining: Some(7),
                ..RateLimit::default()
            }
        );
    }

    // ---- 下载链接 ----

    #[tokio::test]
    async fn download_links_non_premium_puts_key_and_expires_in_query() {
        let fake = FakeTransport::new();
        let expected =
            game_url("4321/files/111/download_link.json?key=abc%2Bdef%2F123%3D&expires=1710000000");
        fake.on(expected.clone(), json_response(200, &[], sample_download_links()));
        let client = client_with_key(&fake);
        let key = NxmKey {
            key: "abc+def/123=".to_owned(),
            expires: 1_710_000_000,
        };
        let links = client
            .download_links(NIGHTREIGN_DOMAIN, 4321, 111, Some(&key))
            .await
            .unwrap();
        assert_eq!(
            links,
            vec![
                "https://cf-files.nexusmods.com/cdn/7800/4321/main.zip".to_owned(),
                "https://cf-files.nexusmods.com/cdn/7800/4321/mirror.zip".to_owned(),
            ]
        );
        let requests = fake.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].url, expected);
        assert_eq!(requests[0].method, "GET");
    }

    #[tokio::test]
    async fn download_links_premium_has_no_query() {
        let fake = FakeTransport::new();
        let expected = game_url("4321/files/111/download_link.json");
        fake.on(
            expected.clone(),
            json_response(
                200,
                &[],
                serde_json::json!([{
                    "URI": "https://cf-files.nexusmods.com/cdn/7800/4321/main.zip"
                }]),
            ),
        );
        let client = client_with_key(&fake);
        let links = client
            .download_links(NIGHTREIGN_DOMAIN, 4321, 111, None)
            .await
            .unwrap();
        assert_eq!(
            links,
            vec!["https://cf-files.nexusmods.com/cdn/7800/4321/main.zip".to_owned()]
        );
        let requests = fake.requests();
        assert_eq!(requests[0].url, expected);
        assert!(!requests[0].url.contains('?'));
    }

    // ---- 响应解析 ----

    #[tokio::test]
    async fn user_parses_v1_response() {
        let fake = FakeTransport::new();
        fake.on(api_url("/user.json"), json_response(200, &[], sample_user()));
        let client = client_with_key(&fake);
        let user = client.user().await.unwrap();
        assert_eq!(
            user,
            UserInfo {
                user_id: 1234567,
                name: "NightferryTester".to_owned(),
                is_premium: true,
                is_supporter: false,
            }
        );
    }

    #[tokio::test]
    async fn mod_info_parses_v1_response() {
        let fake = FakeTransport::new();
        fake.on(
            game_url("4321.json"),
            json_response(200, &[], sample_mod(4321, "夜渡示例 Mod")),
        );
        let client = client_with_key(&fake);
        let info = client.mod_info(NIGHTREIGN_DOMAIN, 4321).await.unwrap();
        assert_eq!(
            info,
            ModInfo {
                mod_id: 4321,
                domain: NIGHTREIGN_DOMAIN.to_owned(),
                name: "夜渡示例 Mod".to_owned(),
                summary: "示例简介".to_owned(),
                version: "1.2.3".to_owned(),
                author: "夜渡测试作者".to_owned(),
                downloads: 98765,
                endorsements: 432,
                updated_unix_s: Some(1_710_000_000),
                picture_url: Some(
                    "https://staticdelivery.nexusmods.com/mods/7800/images/1.jpg".to_owned()
                ),
            }
        );
    }

    #[tokio::test]
    async fn mod_info_tolerates_missing_fields() {
        let fake = FakeTransport::new();
        fake.on(
            game_url("1.json"),
            json_response(200, &[], serde_json::json!({ "mod_id": 1, "name": "只有名字" })),
        );
        let client = client_with_key(&fake);
        let info = client.mod_info(NIGHTREIGN_DOMAIN, 1).await.unwrap();
        assert_eq!(info.mod_id, 1);
        assert_eq!(info.name, "只有名字");
        assert_eq!(info.domain, "");
        assert_eq!(info.summary, "");
        assert_eq!(info.version, "");
        assert_eq!(info.author, "");
        assert_eq!(info.downloads, 0);
        assert_eq!(info.endorsements, 0);
        assert_eq!(info.updated_unix_s, None);
        assert_eq!(info.picture_url, None);
    }

    #[tokio::test]
    async fn mod_files_parses_v1_response() {
        let fake = FakeTransport::new();
        fake.on(
            game_url("4321/files.json"),
            json_response(
                200,
                &[],
                serde_json::json!({
                    "files": [
                        {
                            "file_id": 111,
                            "mod_id": 4321,
                            "name": "主文件",
                            "version": "1.2.3",
                            "category_id": 1,
                            "category_name": "MAIN",
                            "is_primary": true,
                            "size_in_bytes": 1048576,
                            "uploaded_timestamp": 1_710_000_001i64,
                            "md5": "d41d8cd98f00b204e9800998ecf8427e"
                        },
                        {
                            "file_id": 222,
                            "name": "可选补丁",
                            "category_name": "OPTIONAL",
                            "is_primary": false
                        }
                    ],
                    "file_updates": []
                }),
            ),
        );
        let client = client_with_key(&fake);
        let files = client.mod_files(NIGHTREIGN_DOMAIN, 4321).await.unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(
            files[0],
            ModFile {
                file_id: 111,
                mod_id: 4321,
                name: "主文件".to_owned(),
                version: "1.2.3".to_owned(),
                category: "MAIN".to_owned(),
                is_primary: true,
                size_bytes: 1048576,
                uploaded_unix_s: Some(1_710_000_001),
                md5: Some("d41d8cd98f00b204e9800998ecf8427e".to_owned()),
            }
        );
        assert_eq!(
            files[1],
            ModFile {
                file_id: 222,
                mod_id: 0,
                name: "可选补丁".to_owned(),
                version: String::new(),
                category: "OPTIONAL".to_owned(),
                is_primary: false,
                size_bytes: 0,
                uploaded_unix_s: None,
                md5: None,
            }
        );
    }

    #[tokio::test]
    async fn trending_and_latest_updated_parse_mods_array() {
        let fake = FakeTransport::new();
        fake.on(
            game_url("trending.json"),
            json_response(
                200,
                &[],
                serde_json::json!({
                    "mods": [sample_mod(1, "热门一号"), sample_mod(2, "热门二号")]
                }),
            ),
        );
        fake.on(
            game_url("latest_updated.json"),
            json_response(
                200,
                &[],
                serde_json::json!({ "mods": [{ "mod_id": 3, "name": "刚更新" }] }),
            ),
        );
        let client = client_with_key(&fake);

        let trending = client.trending(NIGHTREIGN_DOMAIN).await.unwrap();
        assert_eq!(trending.len(), 2);
        assert_eq!(trending[0].mod_id, 1);
        assert_eq!(trending[0].name, "热门一号");
        assert_eq!(trending[0].domain, NIGHTREIGN_DOMAIN);
        assert_eq!(trending[1].mod_id, 2);

        let latest = client.latest_updated(NIGHTREIGN_DOMAIN).await.unwrap();
        assert_eq!(latest.len(), 1);
        assert_eq!(latest[0].mod_id, 3);
        assert_eq!(latest[0].name, "刚更新");
        assert_eq!(latest[0].updated_unix_s, None);
        assert_eq!(latest[0].picture_url, None);
    }

    #[tokio::test]
    async fn monthly_uses_recent_updates_and_fetches_mod_details_in_order() {
        let fake = FakeTransport::new();
        fake.on(
            game_url("updated.json?period=1m"),
            json_response(
                200,
                &[],
                serde_json::json!([
                    { "mod_id": 1, "latest_file_update": 100, "latest_mod_activity": 500 },
                    { "mod_id": 1, "latest_file_update": 110, "latest_mod_activity": 510 },
                    { "mod_id": 2, "latest_file_update": 300, "latest_mod_activity": 900 },
                    { "mod_id": 0, "latest_file_update": 999, "latest_mod_activity": 999 }
                ]),
            ),
        );
        fake.on(
            game_url("2.json"),
            json_response(200, &[], sample_mod(2, "月榜二号")),
        );
        fake.on(
            game_url("1.json"),
            json_response(200, &[], sample_mod(1, "月榜一号")),
        );
        let client = client_with_key(&fake);
        let monthly = client.monthly(NIGHTREIGN_DOMAIN).await.unwrap();
        let ids: Vec<u64> = monthly.iter().map(|info| info.mod_id).collect();
        assert_eq!(ids, [2, 1]);
        assert_eq!(monthly[0].name, "月榜二号");
        let urls: Vec<String> = fake.requests().into_iter().map(|request| request.url).collect();
        assert_eq!(urls[0], game_url("updated.json?period=1m"));
        assert!(urls[0].ends_with("updated.json?period=1m"));
    }

    #[tokio::test]
    async fn monthly_accepts_wrapped_updates_and_caps_detail_requests() {
        let fake = FakeTransport::new();
        let updates: Vec<serde_json::Value> = (1..=12)
            .map(|mod_id| {
                serde_json::json!({
                    "mod_id": mod_id,
                    "latest_file_update": mod_id * 10,
                    "latest_mod_activity": mod_id * 10
                })
            })
            .collect();
        fake.on(
            game_url("updated.json?period=1m"),
            json_response(200, &[], serde_json::json!({ "mods": updates })),
        );
        for mod_id in 1..=12u64 {
            fake.on(
                game_url(&format!("{mod_id}.json")),
                json_response(200, &[], sample_mod(mod_id, &format!("Mod {mod_id}"))),
            );
        }
        let client = client_with_key(&fake);
        let monthly = client.monthly(NIGHTREIGN_DOMAIN).await.unwrap();
        assert_eq!(monthly.len(), MONTHLY_LIMIT);
        // 按活动时间倒序取，先取最新的 12，再依次到 3。
        let ids: Vec<u64> = monthly.iter().map(|info| info.mod_id).collect();
        assert_eq!(ids.first(), Some(&12));
        assert_eq!(ids.last(), Some(&3));
        assert_eq!(fake.requests().len(), 1 + MONTHLY_LIMIT);
    }

    #[tokio::test]
    async fn missing_mods_or_files_arrays_become_empty() {
        let fake = FakeTransport::new();
        fake.on(game_url("trending.json"), json_response(200, &[], serde_json::json!({})));
        fake.on(
            game_url("1/files.json"),
            json_response(200, &[], serde_json::json!({})),
        );
        let client = client_with_key(&fake);
        assert!(client.trending(NIGHTREIGN_DOMAIN).await.unwrap().is_empty());
        assert!(client.mod_files(NIGHTREIGN_DOMAIN, 1).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn invalid_json_is_decode_error() {
        let fake = FakeTransport::new();
        fake.on(api_url("/user.json"), text_response(200, &[], "not json"));
        fake.on(
            game_url("1/files.json"),
            json_response(200, &[], serde_json::json!({ "files": "oops" })),
        );
        let client = client_with_key(&fake);
        assert!(matches!(client.user().await, Err(NexusError::Decode(_))));
        assert!(matches!(
            client.mod_files(NIGHTREIGN_DOMAIN, 1).await,
            Err(NexusError::Decode(_))
        ));
    }

    // ---- NxmLink::parse ----

    #[test]
    fn nxm_link_parses_valid_link_with_key() {
        let link = NxmLink::parse(
            "nxm://eldenringnightreign/mods/4321/files/111?key=abcDEF123&expires=1710000000&user_id=42",
        )
        .unwrap();
        assert_eq!(link.domain, "eldenringnightreign");
        assert_eq!(link.mod_id, 4321);
        assert_eq!(link.file_id, 111);
        assert_eq!(link.key.as_deref(), Some("abcDEF123"));
        assert_eq!(link.expires, Some(1_710_000_000));
        assert_eq!(link.user_id, Some(42));
        assert_eq!(
            link.key(),
            Some(NxmKey {
                key: "abcDEF123".to_owned(),
                expires: 1_710_000_000,
            })
        );
    }

    #[test]
    fn nxm_link_parses_premium_link_without_key() {
        let link = NxmLink::parse("  nxm://eldenringnightreign/mods/1/files/2  ").unwrap();
        assert_eq!(link.domain, "eldenringnightreign");
        assert_eq!(link.mod_id, 1);
        assert_eq!(link.file_id, 2);
        assert_eq!(link.key, None);
        assert_eq!(link.expires, None);
        assert_eq!(link.user_id, None);
        assert_eq!(link.key(), None);
    }

    #[test]
    fn nxm_link_ignores_unknown_query_parameters() {
        let link = NxmLink::parse(
            "nxm://eldenringnightreign/mods/1/files/2?key=k1&expires=99&user_id=7&extra=1",
        )
        .unwrap();
        assert_eq!(
            link.key(),
            Some(NxmKey {
                key: "k1".to_owned(),
                expires: 99,
            })
        );
        assert_eq!(link.user_id, Some(7));
    }

    #[test]
    fn nxm_link_rejects_missing_key_or_expires() {
        for bad in [
            "nxm://eldenringnightreign/mods/1/files/2?key=k1",
            "nxm://eldenringnightreign/mods/1/files/2?expires=99",
            "nxm://eldenringnightreign/mods/1/files/2?key=&expires=99",
        ] {
            assert!(
                matches!(NxmLink::parse(bad), Err(NexusError::Nxm(_))),
                "应拒绝：{bad}"
            );
        }
    }

    #[test]
    fn nxm_link_rejects_bad_path() {
        for bad in [
            "nxm://eldenringnightreign/mods/1/download/2",
            "nxm://eldenringnightreign/1/files/2",
            "nxm://eldenringnightreign/mods/1/files",
            "nxm://eldenringnightreign/mods/1/files/2/extra",
            "nxm://eldenringnightreign/mods//files/2",
            "https://eldenringnightreign/mods/1/files/2",
            "eldenringnightreign/mods/1/files/2",
        ] {
            assert!(
                matches!(NxmLink::parse(bad), Err(NexusError::Nxm(_))),
                "应拒绝：{bad}"
            );
        }
    }

    #[test]
    fn nxm_link_rejects_bad_numbers() {
        for bad in [
            "nxm://eldenringnightreign/mods/abc/files/2",
            "nxm://eldenringnightreign/mods/1/files/2x",
            "nxm://eldenringnightreign/mods/0/files/2",
            "nxm://eldenringnightreign/mods/1/files/0",
            "nxm://eldenringnightreign/mods/-1/files/2",
            "nxm://eldenringnightreign/mods/1/files/2?key=k&expires=abc",
            "nxm://eldenringnightreign/mods/1/files/2?key=k&expires=0",
            "nxm://eldenringnightreign/mods/1/files/2?key=k&expires=9&user_id=x",
            "nxm://eldenringnightreign/mods/1/files/2?key=k&expires=9&user_id=0",
        ] {
            assert!(
                matches!(NxmLink::parse(bad), Err(NexusError::Nxm(_))),
                "应拒绝：{bad}"
            );
        }
    }

    #[test]
    fn nxm_link_rejects_bad_domain_and_query() {
        for bad in [
            "nxm:///mods/1/files/2",
            "nxm://bad domain/mods/1/files/2",
            "nxm://nexusmods.com/mods/1/files/2",
            "nxm://../mods/1/files/2",
            "nxm://eldenring nightreign/mods/1/files/2",
            "nxm://eldenringnightreign/mods/1/files/2?key=k&expires=9&broken",
        ] {
            assert!(
                matches!(NxmLink::parse(bad), Err(NexusError::Nxm(_))),
                "应拒绝：{bad}"
            );
        }
    }

    // ---- ReqwestTransport ----

    #[tokio::test]
    async fn reqwest_transport_builds_and_rejects_non_get() {
        let transport = ReqwestTransport::new().expect("应能创建 reqwest 客户端");
        let request = HttpRequest {
            method: "POST".to_owned(),
            url: "https://example.invalid/".to_owned(),
            headers: Vec::new(),
            body: None,
        };
        let err = transport.send(request).await.unwrap_err();
        assert!(matches!(err, NexusError::Transport(_)));
    }
}

use crate::{
    GatewayCallStats, Journal, Phase, ValidatedPayload, decode,
    registry::{AuthMode, ProviderProfile},
};
use anyhow::{Result, bail, ensure};
use reqwest::{Client, Response, StatusCode, Url};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};
use uuid::Uuid;

const RESPONSE_LIMIT: usize = 32 * 1024;
const MODELS_LIMIT: usize = 512 * 1024;

#[derive(Debug, Clone, Default, Serialize)]
pub struct CompletionMeta {
    pub cost_rub: Option<serde_json::Number>,
    pub content: String,
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    pub total_tokens: Option<u64>,
    pub latency_ms: u64,
}

pub(super) enum CloudProvider {
    Mock(MockProvider),
    Remote(OpenAiCompatible),
}

pub(super) struct MockProvider;

impl MockProvider {
    fn complete(&self, phase: Phase, ops: &[engine::Operation]) -> CompletionMeta {
        let order: Vec<_> = (0..ops.len()).collect();
        let content = match phase {
            Phase::Plan => json!({"order":order,"focus":"Evidence"}).to_string(),
            Phase::Compose(..) => {
                let options = phase.options(ops);
                let mut obj = serde_json::Map::new();
                obj.insert("order".into(), json!(order));
                for i in 0..ops.len() {
                    let choice = options
                        .iter()
                        .find(|x| x.1 == i)
                        .map(|x| x.0.clone())
                        .unwrap_or_default();
                    obj.insert(format!("fact_{i}"), json!(choice));
                }
                obj.insert("presentation".into(), json!("SummaryFirst"));
                obj.insert(
                    "relation".into(),
                    json!(if ops.len() > 1 {
                        "CompareMetrics"
                    } else {
                        "SingleSummary"
                    }),
                );
                serde_json::Value::Object(obj).to_string()
            }
        };
        CompletionMeta {
            cost_rub: None,
            content,
            prompt_tokens: None,
            completion_tokens: None,
            total_tokens: None,
            latency_ms: 0,
        }
    }
}

pub(super) struct OpenAiCompatible {
    pub(super) profile: &'static ProviderProfile,
    client: Client,
    key: Option<SecretString>,
    base_url: String,
    retries: u8,
    attempts: AtomicU64,
    #[cfg(test)]
    pub(super) endpoint: String,
}

fn is_forbidden_cloud_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_forbidden_v4(v4);
            }
            let [a, b, ..] = v6.segments();
            a & 0xe000 != 0x2000 || a == 0x2002 || (a == 0x2001 && (b < 0x200 || b == 0xdb8))
        }
    }
}

fn is_forbidden_v4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_broadcast()
        || v4.is_documentation()
        || v4.is_unspecified()
        || v4.is_multicast()
        || (o[0] == 100 && (o[1] & 0xc0) == 64) // CGNAT 100.64.0.0/10
        || o[0] == 0
        || o[0] >= 240
        || (o[0] == 198 && matches!(o[1],18|19))
        || (o[0] == 192 && matches!(o[1],0|88))
}

pub(super) fn validate_base_url(
    raw: &str,
    profile: &'static ProviderProfile,
    custom_admin_approved: bool,
) -> Result<(Url, String, u16)> {
    let trimmed = raw.trim().trim_end_matches('/');
    ensure!(!trimmed.is_empty(), "empty provider base URL");
    let url = Url::parse(trimmed).map_err(|_| anyhow::anyhow!("invalid provider base URL"))?;
    ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "forbidden URL components"
    );
    let host = url
        .host_str()
        .ok_or_else(|| anyhow::anyhow!("missing provider host"))?
        .to_ascii_lowercase();
    if profile.allow_http_loopback {
        ensure!(url.scheme() == "http", "ollama must use local http");
        ensure!(
            profile.allowed_hosts.contains(&host.as_str()) || host == "[::1]",
            "ollama allowed only on loopback"
        );
        ensure!(
            url.port() == Some(11434) && url.path() == "/v1",
            "invalid Ollama endpoint"
        );
        return Ok((url, host, 11434));
    }
    ensure!(url.scheme() == "https", "cloud provider must use https");
    if profile.id == "custom" {
        ensure!(
            custom_admin_approved,
            "custom endpoint requires admin approval"
        );
        if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
            ensure!(!is_forbidden_cloud_ip(ip), "forbidden private IP");
        }
    } else {
        ensure!(
            profile.allowed_hosts.contains(&host.as_str()),
            "destination host not in allowlist"
        );
    }
    let port = url.port_or_known_default().unwrap_or(443);
    Ok((url, host, port))
}

async fn resolve_validated(host: &str, port: u16, allow_loopback: bool) -> Result<Vec<SocketAddr>> {
    let clean_host = host.trim_matches(['[', ']']);
    if let Ok(ip) = clean_host.parse::<IpAddr>() {
        if allow_loopback {
            ensure!(ip.is_loopback(), "loopback IP required");
        } else {
            ensure!(!is_forbidden_cloud_ip(ip), "forbidden cloud IP");
        }
        return Ok(vec![SocketAddr::new(ip, port)]);
    }
    let mut addrs = Vec::new();
    for addr in tokio::net::lookup_host((clean_host, port))
        .await
        .map_err(|_| anyhow::anyhow!("DNS resolution failed"))?
    {
        if allow_loopback {
            ensure!(addr.ip().is_loopback(), "non-loopback DNS resolution");
        } else {
            ensure!(
                !is_forbidden_cloud_ip(addr.ip()),
                "forbidden private/loopback DNS resolution"
            );
        }
        addrs.push(addr);
    }
    ensure!(!addrs.is_empty(), "empty DNS resolution");
    Ok(addrs)
}

impl OpenAiCompatible {
    pub async fn new(
        profile: &'static ProviderProfile,
        base_url: &str,
        key: Option<SecretString>,
        timeout: Duration,
        retries: u8,
        custom_admin_approved: bool,
    ) -> Result<Self> {
        let validated_key = match profile.auth_mode {
            AuthMode::None => None,
            AuthMode::Bearer => {
                let k = key.ok_or_else(|| anyhow::anyhow!("API key required"))?;
                let secret = k.expose_secret();
                ensure!(
                    (8..=512).contains(&secret.len())
                        && secret.bytes().all(|b| b.is_ascii_graphic()),
                    "invalid API key"
                );
                Some(k)
            }
        };
        let (url, host, port) = validate_base_url(base_url, profile, custom_admin_approved)?;
        let addrs = resolve_validated(&host, port, profile.allow_http_loopback).await?;
        let mut builder = Client::builder()
            .no_proxy()
            .http1_only()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(timeout);
        let clean_host = host.trim_matches(['[', ']']);
        if clean_host.parse::<IpAddr>().is_err() {
            builder = builder.resolve_to_addrs(clean_host, &addrs);
        }
        let client = builder.build()?;
        let base_str = url.as_str().trim_end_matches('/').to_owned();
        #[cfg(test)]
        let endpoint = format!("{base_str}/chat/completions");
        Ok(Self {
            profile,
            client,
            key: validated_key,
            base_url: base_str,
            retries,
            attempts: AtomicU64::new(0),
            #[cfg(test)]
            endpoint,
        })
    }

    #[cfg(test)]
    pub fn for_mock_server(
        profile: &'static ProviderProfile,
        key: SecretString,
        timeout: Duration,
        retries: u8,
        endpoint: String,
    ) -> Result<Self> {
        let secret = key.expose_secret();
        ensure!(
            (8..=512).contains(&secret.len()) && secret.bytes().all(|b| b.is_ascii_graphic()),
            "invalid API key"
        );
        let client = Client::builder()
            .no_proxy()
            .http1_only()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(timeout)
            .build()?;
        let base_url = endpoint
            .strip_suffix("/chat/completions")
            .unwrap_or(&endpoint)
            .to_owned();
        Ok(Self {
            profile,
            client,
            key: Some(key),
            base_url,
            retries,
            attempts: AtomicU64::new(0),
            endpoint,
        })
    }

    fn chat_destination(&self) -> String {
        #[cfg(test)]
        return self.endpoint.clone();
        #[cfg(not(test))]
        format!("{}/chat/completions", self.base_url)
    }

    fn models_destination(&self) -> String {
        if self.profile.id == "polza" {
            return format!("{}/models?type=chat", self.base_url);
        }
        format!("{}/models", self.base_url)
    }

    async fn send(
        &self,
        journal: &Journal,
        id: Uuid,
        body: Option<&ValidatedPayload>,
        stats: &mut GatewayCallStats,
    ) -> Result<Vec<u8>> {
        let destination = if body.is_some() {
            self.chat_destination()
        } else {
            self.models_destination()
        };
        if let Some(key) = &self.key
            && (destination.contains(key.expose_secret())
                || body.is_some_and(|b| b.text().contains(key.expose_secret())))
        {
            journal.blocked(id).await?;
            bail!("forbidden payload");
        }
        for attempt in 0..=self.retries {
            if attempt > 0 {
                stats.attempts += 1;
                tokio::time::sleep(Duration::from_millis(250 * u64::from(attempt))).await;
            }
            let mut request = match body {
                Some(b) => self
                    .client
                    .post(&destination)
                    .header("Content-Type", "application/json")
                    .body(b.text().to_owned()),
                None => self.client.get(&destination),
            };
            if let Some(key) = &self.key
                && (body.is_some() || self.profile.id != "polza")
            {
                request = request.bearer_auth(key.expose_secret());
            }
            if self.profile.id == "openrouter" {
                request = request
                    .header("HTTP-Referer", "http://127.0.0.1:8787")
                    .header("X-Title", "PrivacyGate");
            }
            let audit_id = journal
                .record(id, self.profile.id, &destination, body)
                .await?;
            stats.audit_ids.push(audit_id.to_string());
            stats.network_calls += 1;
            self.attempts.fetch_add(1, Ordering::Relaxed);
            // Once dispatched the result must be journalled even if the UI disconnects.
            let log = Journal(journal.0.clone());
            let url = destination.clone();
            let provider = self.profile.id;
            let limit = if body.is_some() {
                RESPONSE_LIMIT
            } else if self.profile.id == "polza" {
                4 * 1024 * 1024
            } else {
                MODELS_LIMIT
            };
            let (retry, bytes) = tokio::spawn(async move {
                let result = request.send().await;
                let status = result.as_ref().ok().map(|r| r.status().as_u16());
                let retry = match &result {
                    Ok(r) => {
                        r.status().is_server_error()
                            || matches!(
                                r.status(),
                                StatusCode::TOO_MANY_REQUESTS | StatusCode::REQUEST_TIMEOUT
                            )
                    }
                    Err(e) => e.is_timeout() || e.is_connect(),
                };
                let bytes = match result {
                    Ok(r) if r.status() == StatusCode::OK => read_limited(r, limit).await,
                    _ => Err(anyhow::anyhow!("provider request failed")),
                };
                log.finish(id, audit_id, provider, &url, status, bytes.is_ok())
                    .await?;
                Ok::<_, anyhow::Error>((retry, bytes))
            })
            .await
            .map_err(|_| anyhow::anyhow!("transport interrupted"))??;
            stats.responses += u64::from(bytes.is_ok());
            if !retry {
                return bytes;
            }
        }
        bail!("provider unavailable")
    }

    pub async fn list_models(&self, journal: &Journal) -> Result<Vec<String>> {
        if !self.profile.supports_models_endpoint {
            return Ok(self
                .profile
                .supported_models
                .iter()
                .map(|s| (*s).to_owned())
                .collect());
        }
        let bytes = self
            .send(
                journal,
                Uuid::new_v4(),
                None,
                &mut GatewayCallStats::default(),
            )
            .await?;
        #[derive(Deserialize)]
        struct ModelsList {
            data: Vec<ModelEntry>,
        }
        #[derive(Deserialize)]
        struct ModelEntry {
            id: String,
        }
        let list: ModelsList =
            serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("invalid models list"))?;
        Ok(list
            .data
            .into_iter()
            .map(|m| m.id)
            .filter(|m| {
                crate::valid_model_id(m)
                    && !self
                        .key
                        .as_ref()
                        .is_some_and(|k| m.contains(k.expose_secret()))
            })
            .collect())
    }
}

impl CloudProvider {
    pub fn attempts(&self) -> u64 {
        match self {
            Self::Mock(_) => 0,
            Self::Remote(remote) => remote.attempts.load(Ordering::Relaxed),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Mock(_) => "mock",
            Self::Remote(remote) => remote.profile.id,
        }
    }

    pub fn profile(&self) -> &'static ProviderProfile {
        match self {
            Self::Mock(_) => crate::registry::find_profile("mock").unwrap(),
            Self::Remote(remote) => remote.profile,
        }
    }

    pub fn base_url(&self) -> &str {
        match self {
            Self::Mock(_) => "mock://local",
            Self::Remote(remote) => &remote.base_url,
        }
    }

    pub async fn list_models(&self, journal: &Journal) -> Result<Vec<String>> {
        match self {
            Self::Mock(_) => Ok(vec!["mock-v1".into()]),
            Self::Remote(remote) => remote.list_models(journal).await,
        }
    }

    pub async fn complete(
        &self,
        journal: &Journal,
        id: Uuid,
        body: &ValidatedPayload,
        phase: Phase,
        ops: &[engine::Operation],
        stats: &mut GatewayCallStats,
    ) -> Result<CompletionMeta> {
        let remote = match self {
            Self::Mock(mock) => return Ok(mock.complete(phase, ops)),
            Self::Remote(remote) => remote,
        };
        let started = Instant::now();
        let bytes = remote.send(journal, id, Some(body), stats).await?;
        let mut meta = read_completion(&bytes)?;
        meta.latency_ms = started.elapsed().as_millis() as u64;
        Ok(meta)
    }
}

#[derive(Deserialize)]
struct CloudResponse {
    choices: [Choice; 1],
    usage: Option<Usage>,
}
#[derive(Deserialize)]
struct Usage {
    cost_rub: Option<serde_json::Number>,
    prompt_tokens: Option<u64>,
    completion_tokens: Option<u64>,
    total_tokens: Option<u64>,
}
#[derive(Deserialize)]
struct Choice {
    finish_reason: String,
    message: Message,
}
#[derive(Deserialize)]
struct Message {
    role: String,
    content: String,
    refusal: Option<String>,
    tool_calls: Option<serde_json::Value>,
    function_call: Option<serde_json::Value>,
}

async fn read_limited(mut response: Response, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| anyhow::anyhow!("provider read failed"))?
    {
        ensure!(bytes.len() + chunk.len() <= limit, "response too large");
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn read_completion(bytes: &[u8]) -> Result<CompletionMeta> {
    let text = std::str::from_utf8(bytes).map_err(|_| anyhow::anyhow!("invalid response"))?;
    let CloudResponse {
        choices: [choice],
        usage,
    } = decode(text)?;
    let msg = choice.message;
    ensure!(
        choice.finish_reason == "stop"
            && msg.role == "assistant"
            && msg.refusal.is_none()
            && msg.tool_calls.is_none()
            && msg.function_call.is_none(),
        "invalid completion"
    );
    Ok(CompletionMeta {
        cost_rub: usage
            .as_ref()
            .and_then(|u| u.cost_rub.clone())
            .filter(|n| n.as_f64().is_some_and(|v| v >= 0.0)),
        content: msg.content,
        prompt_tokens: usage.as_ref().and_then(|u| u.prompt_tokens),
        completion_tokens: usage.as_ref().and_then(|u| u.completion_tokens),
        total_tokens: usage.as_ref().and_then(|u| u.total_tokens),
        latency_ms: 0,
    })
}

#[allow(dead_code)]
fn _ipv6_unused(_: Ipv6Addr) {}

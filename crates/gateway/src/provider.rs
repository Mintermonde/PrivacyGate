use crate::{
    GatewayCallStats, Journal, Phase, ValidatedPayload, decode,
    registry::{
        AuthMode, CatalogEntry, CatalogRoute, ProviderProfile, SupportLevel, curated_catalog,
    },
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

// Durable slots of 0.125 RUB, never refunded on failure.
pub(super) fn reserve(dir: &std::path::Path, body: &str, rc8: bool) -> Result<()> {
    let b: serde_json::Value = serde_json::from_str(body)?;
    let route = match b["model"].as_str() {
        Some("qwen/qwen4-35b-a3b") => "chutes/fp4",
        Some("deepseek/deepseek-v4.1-flash-1214") if !rc8 => "modelrun/fp4",
        _ => bail!("unexpected budget model"),
    };
    let p = &b["provider"];
    ensure!(
        body.len() <= 4096
            && body.is_ascii()
            && b["store"] == false
            && b["reasoning"]["effort"] == "none"
            && (b["max_tokens"] == 512 || (rc8 && b["max_tokens"] == 960))
            && p["only"] == json!([route])
            && p["allow_fallbacks"] == false
            && p["require_parameters"] == true
            && p["max_price"] == json!({"prompt":5,"completion":40,"request":0}),
        "invalid budget envelope"
    );
    reserve_slot(
        dir,
        rc8 && std::env::var_os("PRIVACYGATE_RC8_EXTENSION").is_some(),
    )
}

pub(super) fn reserve_slot(dir: &std::path::Path, extension: bool) -> Result<()> {
    let slots = if extension {
        ensure!(
            (0..40).all(|i| dir.join(format!("slot-{i}")).is_file()),
            "missing initial reserves"
        );
        40..60
    } else {
        0..40
    };
    for i in slots {
        match std::fs::File::create_new(dir.join(format!("slot-{i}"))) {
            Ok(file) => {
                file.sync_all()?;
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    bail!("acceptance budget exhausted")
}

const RESPONSE_LIMIT: usize = 32 * 1024;
const MODELS_LIMIT: usize = 512 * 1024;
const POLZA_MODELS_LIMIT: usize = 8 * 1024 * 1024;
const ERROR_SNIFF_LIMIT: usize = 4 * 1024;

fn classify_http_failure(status: StatusCode, snippet: &[u8]) -> &'static str {
    let text = std::str::from_utf8(snippet)
        .unwrap_or_default()
        .to_ascii_lowercase();
    match status {
        StatusCode::UNAUTHORIZED => "auth_failed",
        StatusCode::PAYMENT_REQUIRED => {
            if text.contains("max_price") || text.contains("price limit") {
                "price_limit_exceeded"
            } else {
                "insufficient_balance"
            }
        }
        StatusCode::FORBIDDEN => "access_forbidden",
        StatusCode::TOO_MANY_REQUESTS => "rate_limited",
        StatusCode::NOT_FOUND => {
            if text.contains("provider") || text.contains("route") || text.contains("fallback") {
                "route_unavailable"
            } else {
                "model_unavailable"
            }
        }
        StatusCode::SERVICE_UNAVAILABLE => {
            if text.contains("max_price") || text.contains("price") {
                "price_limit_exceeded"
            } else {
                "route_unavailable"
            }
        }
        StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY => {
            if text.contains("max_price")
                || text.contains("price_limit")
                || text.contains("price limit")
            {
                "price_limit_exceeded"
            } else if text.contains("no endpoints")
                || text.contains("no provider")
                || text.contains("allow_fallbacks")
                || text.contains("data_residency")
                || (text.contains("provider")
                    && (text.contains("unavailable")
                        || text.contains("not found")
                        || text.contains("disabled")))
            {
                "route_unavailable"
            } else if text.contains("model")
                && (text.contains("not found")
                    || text.contains("unknown")
                    || text.contains("unavailable")
                    || text.contains("does not exist"))
            {
                "model_unavailable"
            } else if text.contains("reasoning")
                || text.contains("response_format")
                || text.contains("json_schema")
                || text.contains("structured_outputs")
                || text.contains("max_tokens")
                || text.contains("max_completion_tokens")
                || text.contains("temperature")
                || text.contains("unsupported")
                || text.contains("invalid parameter")
                || text.contains("unrecognized")
            {
                "incompatible_parameter"
            } else {
                "provider_error"
            }
        }
        s if s.is_server_error() => "provider_http_5xx",
        _ => "provider_error",
    }
}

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
    pub(super) fn complete(
        &self,
        phase: Phase,
        ops: &[engine::Operation],
        signals: crate::SafeSignals,
    ) -> CompletionMeta {
        let order: Vec<_> = (0..ops.len()).collect();
        let content = match phase {
            Phase::Plan => json!({"order":order,"focus":"Evidence"}).to_string(),
            Phase::Compose(..) => {
                let options = phase.options_with_signals(ops, signals);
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
                let review = matches!(phase, Phase::Compose(_, _, Some(crate::Goal::Review)));
                obj.insert(
                    "presentation".into(),
                    json!(if review { "Steps" } else { "SummaryFirst" }),
                );
                obj.insert(
                    "relation".into(),
                    json!(if review {
                        "Verification"
                    } else if ops.len() > 1 {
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
    #[cfg(any(test, feature = "test-utils"))]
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

#[cfg(test)]
#[tokio::test]
async fn cloud_rejects_dns_answers_pointing_back_to_loopback() {
    let local = resolve_validated("localhost", 11434, true).await.unwrap();
    assert!(!local.is_empty() && local.iter().all(|a| a.ip().is_loopback()));
    assert!(resolve_validated("localhost", 443, false).await.is_err());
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
        #[cfg(any(test, feature = "test-utils"))]
        let endpoint = format!("{base_str}/chat/completions");
        Ok(Self {
            profile,
            client,
            key: validated_key,
            base_url: base_str,
            retries,
            attempts: AtomicU64::new(0),
            #[cfg(any(test, feature = "test-utils"))]
            endpoint,
        })
    }

    #[cfg(any(test, feature = "test-utils"))]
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
        #[cfg(any(test, feature = "test-utils"))]
        return self.endpoint.clone();
        #[cfg(not(any(test, feature = "test-utils")))]
        format!("{}/chat/completions", self.base_url)
    }

    fn models_destination(&self) -> String {
        if self.profile.id == "polza" {
            return format!(
                "{}/models?type=chat&include_providers=true&include_capabilities=true",
                self.base_url
            );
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
            let request = request
                .build()
                .map_err(|_| anyhow::anyhow!("invalid request"))?;
            if let Some(payload) = body {
                ensure!(
                    request.url().as_str() == destination
                        && request.method() == reqwest::Method::POST
                        && request.body().and_then(|b| b.as_bytes())
                            == Some(payload.text().as_bytes()),
                    "final request mismatch"
                );
            }
            let rc8_budget = std::env::var_os("PRIVACYGATE_RC8_BUDGET");
            let rc8 = rc8_budget.is_some();
            if let Some(dir) = rc8_budget
                .or_else(|| std::env::var_os("PRIVACYGATE_RC6_BUDGET"))
                .or_else(|| std::env::var_os("PRIVACYGATE_RC5_BUDGET"))
                && let Some(payload) = body
            {
                ensure!(
                    self.profile.id == "polza" && self.retries == 0,
                    "unexpected budget provider"
                );
                reserve(std::path::Path::new(&dir), payload.text(), rc8)?;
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
                POLZA_MODELS_LIMIT
            } else {
                MODELS_LIMIT
            };
            let client = self.client.clone();
            let (retry, outcome) = tokio::spawn(async move {
                let result = client.execute(request).await;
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
                let outcome: std::result::Result<Vec<u8>, (&'static str, Option<u16>)> =
                    match result {
                        Ok(r) if r.status() == StatusCode::OK => read_limited(r, limit)
                            .await
                            .map_err(|_| ("provider_error", status)),
                        Ok(r) => {
                            let st = r.status();
                            let snippet =
                                read_limited(r, ERROR_SNIFF_LIMIT).await.unwrap_or_default();
                            Err((classify_http_failure(st, &snippet), Some(st.as_u16())))
                        }
                        Err(e) => {
                            let code = if e.is_timeout() {
                                "provider_timeout"
                            } else {
                                "provider_error"
                            };
                            Err((code, None))
                        }
                    };
                let audit_outcome = outcome.as_ref().map(|_| ()).map_err(|(c, _)| *c);
                log.finish(id, audit_id, provider, &url, status, audit_outcome)
                    .await?;
                Ok::<_, anyhow::Error>((retry, outcome))
            })
            .await
            .map_err(|_| anyhow::anyhow!("transport interrupted"))??;
            stats.responses += u64::from(outcome.is_ok());
            if !retry || attempt == self.retries {
                return outcome.map_err(|(code, status)| {
                    let st = status.map_or_else(|| "none".to_owned(), |s| s.to_string());
                    anyhow::anyhow!("provider_http:{code}:{st}")
                });
            }
        }
        bail!("provider_http:route_unavailable:none")
    }

    pub async fn list_models(&self, journal: &Journal) -> Result<Vec<CatalogEntry>> {
        if !self.profile.supports_models_endpoint {
            return Ok(curated_catalog(self.profile.id));
        }
        let bytes = self
            .send(
                journal,
                Uuid::new_v4(),
                None,
                &mut GatewayCallStats::default(),
            )
            .await?;
        parse_catalog_response(
            &bytes,
            self.key.as_ref().map(ExposeSecret::expose_secret),
            self.profile.id,
        )
    }
}

#[derive(Deserialize)]
struct RawCatalog {
    data: Vec<RawModel>,
}

#[derive(Deserialize, Default)]
struct RawReasoningMeta {
    #[serde(default)]
    supported_efforts: Vec<String>,
}

#[derive(Deserialize)]
struct RawModel {
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    is_fz152_compliant: Option<bool>,
    #[serde(default)]
    stores_data_in_russia: Option<bool>,
    #[serde(default)]
    supported_parameters: Vec<String>,
    #[serde(default)]
    reasoning: Option<RawReasoningMeta>,
    #[serde(default)]
    top_provider: Option<RawProvider>,
    #[serde(default)]
    providers: Vec<RawProvider>,
}

#[derive(Deserialize, Default)]
struct RawProvider {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    is_fz152_compliant: Option<bool>,
    #[serde(default)]
    stores_data_in_russia: Option<bool>,
    #[serde(default)]
    is_unofficial: Option<bool>,
    #[serde(default)]
    pricing: Option<RawPricing>,
    #[serde(default)]
    supported_parameters: Vec<String>,
    #[serde(default)]
    reasoning: Option<RawReasoningMeta>,
    #[serde(default)]
    capabilities: std::collections::BTreeMap<String, RawCapability>,
}

#[derive(Deserialize, Default)]
struct RawPricing {
    #[serde(default)]
    prompt_per_million: Option<String>,
    #[serde(default)]
    completion_per_million: Option<String>,
}

#[derive(Deserialize, Default)]
struct RawCapability {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    values: Vec<String>,
}

fn cap_level(
    caps: &std::collections::BTreeMap<String, RawCapability>,
    cap_key: &str,
    params: &[String],
    param_key: &str,
) -> SupportLevel {
    if let Some(c) = caps.get(cap_key)
        && let Some(st) = c.status.as_deref()
    {
        return match st {
            "supported" => SupportLevel::Supported,
            "rejected" | "unsupported" | "ignored" => SupportLevel::Unsupported,
            _ => SupportLevel::Unknown,
        };
    }
    if !params.is_empty() {
        if params.iter().any(|p| p == param_key) {
            return SupportLevel::Supported;
        }
        return SupportLevel::Unsupported;
    }
    SupportLevel::Unknown
}

fn parse_route(p: &RawProvider, fallback_params: &[String]) -> CatalogRoute {
    let params = if p.supported_parameters.is_empty() {
        fallback_params
    } else {
        &p.supported_parameters
    };
    let json_schema = cap_level(
        &p.capabilities,
        "json_schema_strict",
        params,
        "structured_outputs",
    );
    let json_object = cap_level(&p.capabilities, "json_object", params, "response_format");
    let mut reasoning_efforts = p
        .capabilities
        .get("reasoning_effort")
        .map(|c| c.values.clone())
        .unwrap_or_default();
    if reasoning_efforts.is_empty()
        && let Some(meta) = &p.reasoning
    {
        reasoning_efforts = meta.supported_efforts.clone();
    }
    let reasoning = params
        .iter()
        .any(|x| x == "reasoning" || x == "reasoning_effort")
        || p.capabilities.contains_key("reasoning_effort")
        || !reasoning_efforts.is_empty();
    CatalogRoute {
        name: p.name.clone().unwrap_or_default(),
        prompt_per_million: p
            .pricing
            .as_ref()
            .and_then(|x| x.prompt_per_million.clone()),
        completion_per_million: p
            .pricing
            .as_ref()
            .and_then(|x| x.completion_per_million.clone()),
        stores_data_in_russia: p.stores_data_in_russia,
        is_fz152_compliant: p.is_fz152_compliant,
        is_unofficial: p.is_unofficial,
        max_tokens: params.is_empty() || params.iter().any(|x| x == "max_tokens"),
        max_completion_tokens: params.iter().any(|x| x == "max_completion_tokens"),
        temperature: params.is_empty() || params.iter().any(|x| x == "temperature"),
        json_schema,
        json_object,
        reasoning,
        reasoning_efforts,
    }
}

pub(super) fn parse_catalog_response(
    bytes: &[u8],
    secret: Option<&str>,
    profile_id: &str,
) -> Result<Vec<CatalogEntry>> {
    let list: RawCatalog =
        serde_json::from_slice(bytes).map_err(|_| anyhow::anyhow!("invalid models list"))?;
    let mut entries = Vec::with_capacity(list.data.len());
    for raw in list.data {
        if !crate::valid_model_id(&raw.id) || secret.is_some_and(|k| raw.id.contains(k)) {
            continue;
        }
        let routes: Vec<CatalogRoute> = raw
            .providers
            .iter()
            .filter(|p| {
                p.name
                    .as_deref()
                    .is_some_and(crate::privacy::valid_route_id)
            })
            .map(|p| parse_route(p, &raw.supported_parameters))
            .collect();
        let top = raw.top_provider.as_ref();
        let top_params = top
            .filter(|t| !t.supported_parameters.is_empty())
            .map(|t| t.supported_parameters.as_slice())
            .unwrap_or(&raw.supported_parameters);
        let empty_caps = Default::default();
        let top_caps = top.map(|t| &t.capabilities).unwrap_or(&empty_caps);

        let any_schema = routes
            .iter()
            .any(|r| r.json_schema == SupportLevel::Supported);
        let all_schema_unsupported = !routes.is_empty()
            && routes
                .iter()
                .all(|r| r.json_schema == SupportLevel::Unsupported);
        let mut json_schema = cap_level(
            top_caps,
            "json_schema_strict",
            top_params,
            "structured_outputs",
        );
        if any_schema {
            json_schema = SupportLevel::Supported;
        } else if all_schema_unsupported {
            json_schema = SupportLevel::Unsupported;
        }

        let any_json = routes
            .iter()
            .any(|r| r.json_object == SupportLevel::Supported);
        let mut json_object = cap_level(top_caps, "json_object", top_params, "response_format");
        if any_json {
            json_object = SupportLevel::Supported;
        }

        let mut efforts = top_caps
            .get("reasoning_effort")
            .map(|c| c.values.clone())
            .unwrap_or_default();
        if efforts.is_empty()
            && let Some(meta) = &raw.reasoning
        {
            efforts = meta.supported_efforts.clone();
        }
        if efforts.is_empty()
            && let Some(r) = routes.iter().find(|r| !r.reasoning_efforts.is_empty())
        {
            efforts = r.reasoning_efforts.clone();
        }
        let max_tokens = if top_params.is_empty() {
            profile_id == "ollama" || profile_id == "polza"
        } else {
            top_params.iter().any(|x| x == "max_tokens")
        };
        let max_completion_tokens = if top_params.is_empty() {
            profile_id != "ollama" && profile_id != "polza"
        } else {
            top_params.iter().any(|x| x == "max_completion_tokens")
        };
        let temperature = top_params.is_empty() || top_params.iter().any(|x| x == "temperature");
        let reasoning = top_params
            .iter()
            .any(|x| x == "reasoning" || x == "reasoning_effort")
            || !efforts.is_empty();

        let display = raw
            .name
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| raw.id.clone());
        entries.push(CatalogEntry {
            id: raw.id,
            name: display,
            curated: false,
            stores_data_in_russia: raw.stores_data_in_russia,
            is_fz152_compliant: raw.is_fz152_compliant,
            prompt_per_million: top
                .and_then(|t| t.pricing.as_ref())
                .and_then(|p| p.prompt_per_million.clone())
                .or_else(|| routes.first().and_then(|r| r.prompt_per_million.clone())),
            completion_per_million: top
                .and_then(|t| t.pricing.as_ref())
                .and_then(|p| p.completion_per_million.clone())
                .or_else(|| {
                    routes
                        .first()
                        .and_then(|r| r.completion_per_million.clone())
                }),
            max_tokens,
            max_completion_tokens,
            temperature,
            json_schema,
            json_object,
            reasoning,
            reasoning_efforts: efforts,
            routes,
        });
    }
    Ok(entries)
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

    pub async fn list_models(&self, journal: &Journal) -> Result<Vec<CatalogEntry>> {
        match self {
            Self::Mock(_) => Ok(curated_catalog("mock")),
            Self::Remote(remote) => remote.list_models(journal).await,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn complete(
        &self,
        journal: &Journal,
        id: Uuid,
        body: &ValidatedPayload,
        phase: Phase,
        ops: &[engine::Operation],
        signals: crate::SafeSignals,
        stats: &mut GatewayCallStats,
    ) -> Result<CompletionMeta> {
        let remote = match self {
            Self::Mock(mock) => return Ok(mock.complete(phase, ops, signals)),
            Self::Remote(remote) => remote,
        };
        let started = Instant::now();
        let bytes = remote.send(journal, id, Some(body), stats).await?;
        let mut meta = read_completion(&bytes, stats)?;
        meta.latency_ms = started.elapsed().as_millis() as u64;
        Ok(meta)
    }

    pub async fn complete_cloud_json(
        &self,
        journal: &Journal,
        id: Uuid,
        body: &ValidatedPayload,
        mock_response: impl FnOnce() -> String,
        stats: &mut GatewayCallStats,
    ) -> Result<CompletionMeta> {
        let remote = match self {
            Self::Mock(_) => {
                return Ok(CompletionMeta {
                    cost_rub: None,
                    content: mock_response(),
                    latency_ms: 0,
                    prompt_tokens: None,
                    completion_tokens: None,
                    total_tokens: None,
                });
            }
            Self::Remote(remote) => remote,
        };
        let started = Instant::now();
        let bytes = remote.send(journal, id, Some(body), stats).await?;
        let mut meta = read_completion(&bytes, stats)?;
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
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    reasoning_content: Option<String>,
    #[serde(default)]
    reasoning: Option<String>,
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

fn read_completion(bytes: &[u8], stats: &mut GatewayCallStats) -> Result<CompletionMeta> {
    let text = std::str::from_utf8(bytes).map_err(|_| anyhow::anyhow!("invalid response"))?;
    let CloudResponse {
        choices: [choice],
        usage,
    } = decode(text)?;
    let msg = choice.message;
    let has_reasoning_trace = msg
        .reasoning_content
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
        || msg
            .reasoning
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
    let meta = CompletionMeta {
        cost_rub: usage
            .as_ref()
            .and_then(|u| u.cost_rub.clone())
            .filter(|n| n.as_f64().is_some_and(|v| v >= 0.0)),
        content: msg.content.unwrap_or_default(),
        prompt_tokens: usage.as_ref().and_then(|u| u.prompt_tokens),
        completion_tokens: usage.as_ref().and_then(|u| u.completion_tokens),
        total_tokens: usage.as_ref().and_then(|u| u.total_tokens),
        latency_ms: 0,
    };
    // Providers can bill a truncated or refused completion.
    stats.add_meta(&meta);
    let no_refusal = msg.refusal.as_deref().is_none_or(str::is_empty);
    let no_tools = msg
        .tool_calls
        .as_ref()
        .is_none_or(|v| v.is_null() || v.as_array().is_some_and(Vec::is_empty));
    let no_func = msg
        .function_call
        .as_ref()
        .is_none_or(|v| v.is_null() || v.as_object().is_some_and(|m| m.is_empty()));
    if choice.finish_reason == "length" {
        bail!(
            "TRUNCATED: finish_reason=length (completion_tokens={}, reasoning_trace={})",
            meta.completion_tokens.unwrap_or(0),
            has_reasoning_trace
        );
    }
    ensure!(no_refusal, "provider_rejected: refusal returned");
    ensure!(
        no_tools && no_func,
        "SCHEMA_MISMATCH: unexpected tool call in completion"
    );
    ensure!(
        choice.finish_reason == "stop",
        "provider_rejected: non-stop finish_reason"
    );
    ensure!(msg.role == "assistant", "provider_rejected: invalid role");
    ensure!(
        !meta.content.trim().is_empty(),
        "INVALID_JSON: empty assistant content (completion_tokens={}, reasoning_trace={})",
        meta.completion_tokens.unwrap_or(0),
        has_reasoning_trace
    );
    Ok(meta)
}

#[allow(dead_code)]
fn _ipv6_unused(_: Ipv6Addr) {}

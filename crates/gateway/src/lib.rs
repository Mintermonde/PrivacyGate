#![forbid(unsafe_code)]

mod journal;
mod privacy;
mod provider;
pub mod registry;

use anyhow::{Result, anyhow, bail, ensure};
use engine::Operation;
use journal::Journal;
use privacy::{PayloadOptions, Phase, ValidatedPayload, valid_model_id};
use provider::{CloudProvider, CompletionMeta, MockProvider, OpenAiCompatible};
use registry::{CompatibilityStatus, ProviderProfile, RetentionPolicy, find_profile};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use std::{env, time::Duration};
use uuid::Uuid;

pub struct Gateway {
    revision: Uuid,
    catalog: std::sync::Mutex<Vec<String>>,
    provider: CloudProvider,
    model: String,
    journal: Journal,
    min_group: usize,
    timeout_secs: u64,
    retries: u8,
    temperature_zero: bool,
    has_api_key: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presentation {
    SummaryFirst,
    TableFirst,
    Steps,
}

impl<'de> Deserialize<'de> for Presentation {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        match value.as_str() {
            "SummaryFirst" => Ok(Self::SummaryFirst),
            "TableFirst" => Ok(Self::TableFirst),
            "Steps" => Ok(Self::Steps),
            other => Err(serde::de::Error::unknown_variant(
                other,
                &["SummaryFirst", "TableFirst", "Steps"],
            )),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Goal {
    Result,
    Compare,
    Rank,
    Count,
}

#[derive(Debug, Clone, Copy)]
pub enum Focus {
    Evidence,
    Highlights,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Claim {
    Peak,
    Low,
    Range,
    Breakdown,
    First,
    Coverage,
    Sources,
    Check,
    DueDate,
    Proof,
}

impl Focus {
    fn allowed(self, op: Operation) -> [Claim; 2] {
        use Claim::*;
        use Operation::*;
        match op {
            Revenue | Profit | Margin | Markup | Average | Trend | Stock | Shortage | Sales
            | Payroll => match self {
                Self::Evidence => [Range, Breakdown],
                Self::Highlights => [Peak, Low],
            },
            Reminder => [DueDate, Proof],
            _ => match self {
                Self::Evidence => [Sources, Coverage],
                Self::Highlights => [First, Check],
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    SingleSummary,
    CompareMetrics,
    OrderVsRealization,
    PeriodDynamics,
    Verification,
}

impl<'de> Deserialize<'de> for Relation {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        match value.as_str() {
            "SingleSummary" => Ok(Self::SingleSummary),
            "CompareMetrics" => Ok(Self::CompareMetrics),
            "OrderVsRealization" => Ok(Self::OrderVsRealization),
            "PeriodDynamics" => Ok(Self::PeriodDynamics),
            "Verification" => Ok(Self::Verification),
            other => Err(serde::de::Error::unknown_variant(
                other,
                &[
                    "SingleSummary",
                    "CompareMetrics",
                    "OrderVsRealization",
                    "PeriodDynamics",
                    "Verification",
                ],
            )),
        }
    }
}

#[derive(Debug)]
pub struct Composition {
    pub order: Vec<usize>,
    pub claims: Vec<Claim>,
    pub presentation: Presentation,
    pub relation: Relation,
}

fn validate_answer(text: &str, phase: Phase, ops: &[Operation]) -> Result<Composition> {
    let raw: serde_json::Value = decode(text)?;
    let obj = raw
        .as_object()
        .ok_or_else(|| anyhow!("schema_mismatch: expected JSON object"))?;
    ensure!(
        obj.len() == ops.len() + 3,
        "schema_mismatch: unexpected or missing fields"
    );
    let order_val = obj
        .get("order")
        .ok_or_else(|| anyhow!("schema_mismatch: missing order"))?;
    let order: Vec<usize> = serde_json::from_value(order_val.clone())
        .map_err(|_| anyhow!("schema_mismatch: invalid order array"))?;
    permutation(order.iter().copied(), ops.len())?;

    let presentation_val = obj
        .get("presentation")
        .ok_or_else(|| anyhow!("schema_mismatch: missing presentation"))?;
    let presentation: Presentation = serde_json::from_value(presentation_val.clone())
        .map_err(|_| anyhow!("schema_mismatch: invalid presentation"))?;

    let relation_val = obj
        .get("relation")
        .ok_or_else(|| anyhow!("schema_mismatch: missing relation"))?;
    let relation: Relation = serde_json::from_value(relation_val.clone())
        .map_err(|_| anyhow!("schema_mismatch: invalid relation"))?;

    let options = phase.options(ops);
    let mut fact_claims = Vec::with_capacity(ops.len());
    for i in 0..ops.len() {
        let key = format!("fact_{i}");
        let token = obj
            .get(&key)
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("schema_mismatch: missing fact slot"))?;
        let (_, _, claim) = options
            .iter()
            .find(|x| x.1 == i && x.0 == token)
            .ok_or_else(|| anyhow!("unknown_predicate: invalid fact reference"))?;
        fact_claims.push(*claim);
    }
    let claims = order.iter().map(|&i| fact_claims[i]).collect();
    Ok(Composition {
        order,
        claims,
        presentation,
        relation,
    })
}

pub fn classify_error(err: &anyhow::Error) -> &'static str {
    let msg = err.to_string();
    if msg.contains("invalid reference") || msg.contains("missing reference") {
        "duplicate_or_missing_fact"
    } else if msg.contains("unknown_predicate") {
        "unknown_predicate"
    } else if msg.contains("schema_mismatch") {
        "schema_mismatch"
    } else if msg.contains("invalid provider") {
        "invalid_json"
    } else if msg.contains("forbidden payload") {
        "payload_blocked"
    } else if msg.contains("rejected") {
        "provider_rejected"
    } else if msg.contains("unavailable") {
        "provider_unavailable"
    } else {
        "validation_failed"
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct GatewayCallStats {
    pub attempts: u64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    pub latency_ms: u64,
    pub network_calls: u64,
    pub responses: u64,
    pub audit_ids: Vec<String>,
}

impl GatewayCallStats {
    fn add_meta(&mut self, meta: &CompletionMeta) {
        if let Some(p) = meta.prompt_tokens {
            self.prompt_tokens = self.prompt_tokens.saturating_add(p);
        }
        if let Some(c) = meta.completion_tokens {
            self.completion_tokens = self.completion_tokens.saturating_add(c);
        }
        if let Some(t) = meta.total_tokens {
            self.total_tokens = self.total_tokens.saturating_add(t);
        }
    }
}

#[derive(Debug, Clone)]
pub struct GatewayConfig {
    pub provider_id: String,
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub api_key: Option<SecretString>,
    pub timeout_secs: u64,
    pub retries: u8,
    pub min_group: usize,
    pub temperature_zero: bool,
    pub custom_admin_approved: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct GatewayStatus {
    pub revision: String,
    pub provider: String,
    pub display_name: String,
    pub model: String,
    pub base_url: String,
    pub timeout_secs: u64,
    pub retries: u8,
    pub temperature_zero: bool,
    pub has_api_key: bool,
    pub retention_policy: RetentionPolicy,
    pub compatibility_status: CompatibilityStatus,
    pub attempts: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConnectionTestResult {
    pub cost_rub: Option<serde_json::Number>,
    pub ok: bool,
    pub provider: String,
    pub model: String,
    pub latency_ms: u64,
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    pub message: String,
}

fn setting(name: &str, default: &str) -> Result<String> {
    match env::var(name) {
        Ok(value) => Ok(value),
        Err(env::VarError::NotPresent) => Ok(default.into()),
        Err(_) => bail!("invalid gateway setting"),
    }
}

impl Gateway {
    pub async fn from_env() -> Result<Self> {
        let min_group = setting("PRIVACY_MIN_GROUP", "5")?.parse()?;
        let provider_id = setting("CLOUD_PROVIDER", "mock")?;
        let profile =
            find_profile(&provider_id).ok_or_else(|| anyhow!("unknown cloud provider"))?;
        let base_env = env::var("CLOUD_BASE_URL").ok().filter(|s| !s.is_empty());
        let model = env::var("CLOUD_MODEL").ok().filter(|s| !s.is_empty());
        let timeout_secs: u64 = setting(
            "CLOUD_TIMEOUT_SECONDS",
            &profile.default_timeout_secs.to_string(),
        )?
        .parse()?;
        let retries: u8 = setting("CLOUD_MAX_RETRIES", "0")?.parse()?;
        let temperature_zero = setting("CLOUD_TEMPERATURE_ZERO", "true")? == "true";
        let custom_admin_approved = setting("CLOUD_ALLOW_CUSTOM_ENDPOINT", "false")? == "true";
        let api_key = env::var("CLOUD_API_KEY")
            .ok()
            .filter(|s| !s.is_empty())
            .map(SecretString::from);
        Self::from_config(GatewayConfig {
            provider_id,
            base_url: base_env,
            model,
            api_key,
            timeout_secs,
            retries,
            min_group,
            temperature_zero,
            custom_admin_approved,
        })
        .await
    }

    pub async fn from_config(cfg: GatewayConfig) -> Result<Self> {
        if cfg.provider_id == "polza" {
            Self::check_endpoint(&cfg)?;
            ensure!(cfg.retries == 0, "Polza.AI retries must be zero");
        }
        ensure!(cfg.min_group >= 2, "invalid privacy threshold");
        let profile =
            find_profile(&cfg.provider_id).ok_or_else(|| anyhow!("unknown cloud provider"))?;
        ensure!(
            (1..=profile.max_timeout_secs).contains(&cfg.timeout_secs) && cfg.retries <= 2,
            "invalid gateway limits"
        );
        let model = cfg
            .model
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| profile.default_model.to_owned());
        ensure!(valid_model_id(&model), "model not allowed");
        if let Some(key) = &cfg.api_key {
            ensure!(
                !model.contains(key.expose_secret())
                    && !cfg
                        .base_url
                        .as_ref()
                        .is_some_and(|url| url.contains(key.expose_secret())),
                "invalid provider configuration"
            );
        }
        let has_api_key = cfg.api_key.is_some();
        let provider = if profile.id == "mock" {
            CloudProvider::Mock(MockProvider)
        } else {
            let base_url = cfg
                .base_url
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| profile.base_url.to_owned());
            CloudProvider::Remote(
                OpenAiCompatible::new(
                    profile,
                    &base_url,
                    cfg.api_key,
                    Duration::from_secs(cfg.timeout_secs),
                    cfg.retries,
                    cfg.custom_admin_approved,
                )
                .await?,
            )
        };
        Ok(Self {
            revision: Uuid::new_v4(),
            catalog: Default::default(),
            provider,
            model,
            journal: Journal(".private".into()),
            min_group: cfg.min_group,
            timeout_secs: cfg.timeout_secs,
            retries: cfg.retries,
            temperature_zero: cfg.temperature_zero,
            has_api_key,
        })
    }

    pub fn provider(&self) -> &str {
        self.provider.name()
    }
    pub fn model(&self) -> &str {
        &self.model
    }
    pub fn attempts(&self) -> u64 {
        self.provider.attempts()
    }
    pub fn min_group(&self) -> usize {
        self.min_group
    }
    pub fn profile(&self) -> &'static ProviderProfile {
        self.provider.profile()
    }

    pub fn renew_revision(&mut self) {
        self.revision = Uuid::new_v4();
    }

    pub fn status(&self) -> GatewayStatus {
        let p = self.profile();
        GatewayStatus {
            revision: self.revision.to_string(),
            provider: p.id.to_owned(),
            display_name: p.display_name.to_owned(),
            model: self.model.clone(),
            base_url: self.provider.base_url().to_owned(),
            timeout_secs: self.timeout_secs,
            retries: self.retries,
            temperature_zero: self.temperature_zero,
            has_api_key: self.has_api_key,
            retention_policy: p.retention_policy,
            compatibility_status: p.compatibility_status,
            attempts: self.attempts(),
        }
    }

    pub async fn audit(&self) -> Result<String> {
        self.journal.read().await
    }

    pub async fn blocked(&self, id: Uuid) -> Result<()> {
        self.journal.blocked(id).await
    }

    pub async fn list_models(&self) -> Result<Vec<String>> {
        let models = self.provider.list_models(&self.journal).await?;
        self.catalog
            .lock()
            .map_err(|_| anyhow!("model catalog unavailable"))?
            .clone_from(&models);
        Ok(models)
    }

    fn check_endpoint(cfg: &GatewayConfig) -> Result<()> {
        let profile =
            find_profile(&cfg.provider_id).ok_or_else(|| anyhow!("unknown cloud provider"))?;
        let url = cfg
            .base_url
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(profile.base_url)
            .trim_end_matches('/');
        if profile.id == "custom" {
            ensure!(
                cfg.custom_admin_approved
                    && setting("CLOUD_ALLOW_CUSTOM_ENDPOINT", "false")? == "true"
                    && setting("CLOUD_CUSTOM_ENDPOINT", "")?.trim_end_matches('/') == url,
                "custom endpoint not approved on server"
            );
        } else if !profile.allow_http_loopback {
            ensure!(url == profile.base_url, "unexpected endpoint");
        }
        Ok(())
    }

    /// The local encrypted profile already passed the catalog check at selection.
    /// Always recheck endpoint permissions and rebuild the validated HTTP client.
    pub async fn restore(cfg: GatewayConfig) -> Result<Self> {
        Self::check_endpoint(&cfg)?;
        Self::from_config(cfg).await
    }

    pub async fn reconfigure(&self, cfg: GatewayConfig) -> Result<Self> {
        Self::check_endpoint(&cfg)?;
        let profile =
            find_profile(&cfg.provider_id).ok_or_else(|| anyhow!("unknown cloud provider"))?;
        let url = cfg
            .base_url
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(profile.base_url)
            .trim_end_matches('/');
        if let Some(model) = cfg.model.as_ref().filter(|s| !s.is_empty()) {
            let current = self.provider() == profile.id && self.provider.base_url() == url;
            ensure!(
                model == profile.default_model
                    || profile.supported_models.contains(&model.as_str())
                    || (current
                        && (model == self.model()
                            || self.catalog.lock().is_ok_and(|list| list.contains(model)))),
                "model not in profile or active catalog"
            );
        }
        Self::from_config(cfg).await
    }

    pub async fn test_connection(&self) -> Result<ConnectionTestResult> {
        let id = Uuid::new_v4();
        let phase = Phase::compose(Focus::Evidence);
        let meta = self
            .request(
                id,
                phase,
                &[Operation::Revenue],
                &[Goal::Result],
                &mut GatewayCallStats::default(),
            )
            .await?;
        validate_answer(&meta.content, phase, &[Operation::Revenue])?;
        Ok(ConnectionTestResult {
            cost_rub: meta.cost_rub,
            ok: true,
            provider: self.provider().to_owned(),
            model: self.model.clone(),
            latency_ms: meta.latency_ms,
            prompt_tokens: meta.prompt_tokens,
            completion_tokens: meta.completion_tokens,
            message: "Подключение проверено без передачи корпоративных данных.".into(),
        })
    }

    async fn request(
        &self,
        id: Uuid,
        phase: Phase,
        ops: &[Operation],
        goals: &[Goal],
        stats: &mut GatewayCallStats,
    ) -> Result<CompletionMeta> {
        stats.attempts += 1;
        let profile = self.profile();
        let legacy_polza = profile.id == "polza" && self.model != profile.default_model;
        let opts = PayloadOptions {
            model: &self.model,
            reasoning_control: if legacy_polza {
                registry::ReasoningControl::None
            } else {
                profile.reasoning_control
            },
            use_json_schema: profile.supports_json_schema && !legacy_polza,
            temperature_zero: self.temperature_zero && profile.id != "mock",
            goals,
        };
        let payload = match ValidatedPayload::new(opts, phase, ops) {
            Ok(payload) => payload,
            Err(error) => {
                self.blocked(id).await?;
                return Err(error);
            }
        };
        let start = std::time::Instant::now();
        let result = self
            .provider
            .complete(&self.journal, id, &payload, phase, ops, stats)
            .await;
        stats.latency_ms += start.elapsed().as_millis() as u64;
        if let Ok(meta) = &result {
            stats.add_meta(meta);
        }
        result
    }

    pub async fn plan_with_goals(
        &self,
        id: Uuid,
        candidates: &[Operation],
        goals: &[Goal],
        stats: &mut GatewayCallStats,
    ) -> Result<(Vec<Operation>, Focus)> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Plan {
            order: Vec<usize>,
            focus: String,
        }
        let meta = self
            .request(id, Phase::Plan, candidates, goals, stats)
            .await?;
        let Plan { order, focus } = decode(&meta.content)?;
        let focus = match focus.as_str() {
            "Evidence" => Focus::Evidence,
            "Highlights" => Focus::Highlights,
            _ => bail!("schema_mismatch: invalid focus"),
        };
        permutation(order.iter().copied(), candidates.len())?;
        let ordered = order.into_iter().map(|i| candidates[i]).collect();
        Ok((ordered, focus))
    }

    pub async fn compose_with_goals(
        &self,
        id: Uuid,
        ops: &[Operation],
        goals: &[Goal],
        focus: Focus,
        stats: &mut GatewayCallStats,
    ) -> Result<Composition> {
        let phase = Phase::compose(focus);
        let meta = self.request(id, phase, ops, goals, stats).await?;
        validate_answer(&meta.content, phase, ops)
    }

    pub async fn plan_with_context(
        &self,
        id: Uuid,
        candidates: &[Operation],
        goal: Goal,
        stats: &mut GatewayCallStats,
    ) -> Result<(Vec<Operation>, Focus)> {
        self.plan_with_goals(id, candidates, &[goal], stats).await
    }

    pub async fn compose_with_context(
        &self,
        id: Uuid,
        ops: &[Operation],
        goal: Goal,
        focus: Focus,
        stats: &mut GatewayCallStats,
    ) -> Result<Composition> {
        self.compose_with_goals(id, ops, &[goal], focus, stats)
            .await
    }

    pub async fn plan(&self, id: Uuid, candidates: &[Operation]) -> Result<Vec<Operation>> {
        Ok(self
            .plan_with_context(
                id,
                candidates,
                Goal::Result,
                &mut GatewayCallStats::default(),
            )
            .await?
            .0)
    }

    pub async fn compose_answer(&self, id: Uuid, ops: &[Operation]) -> Result<Composition> {
        self.compose_with_context(
            id,
            ops,
            Goal::Result,
            Focus::Evidence,
            &mut GatewayCallStats::default(),
        )
        .await
    }

    pub async fn compose(&self, id: Uuid, ops: &[Operation]) -> Result<Vec<usize>> {
        Ok(self.compose_answer(id, ops).await?.order)
    }
}

fn decode<T: serde::de::DeserializeOwned>(content: &str) -> Result<T> {
    let trimmed = content.trim();
    ensure!(trimmed.starts_with('{'), "invalid provider object");
    serde_json::from_str(trimmed).map_err(|_| anyhow!("invalid provider content"))
}

fn permutation(indices: impl Iterator<Item = usize>, count: usize) -> Result<()> {
    let mut seen = vec![false; count];
    for i in indices {
        ensure!(i < count && !seen[i], "invalid reference");
        seen[i] = true;
    }
    ensure!(seen.into_iter().all(|flag| flag), "missing reference");
    Ok(())
}

#[cfg(test)]
mod tests;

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
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use std::{env, time::Duration};
use uuid::Uuid;

pub struct Gateway {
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

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Composition {
    pub order: Vec<usize>,
    pub presentation: Presentation,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct GatewayCallStats {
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

    pub fn status(&self) -> GatewayStatus {
        let p = self.profile();
        GatewayStatus {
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
        self.provider.list_models(&self.journal).await
    }

    pub async fn test_connection(&self) -> Result<ConnectionTestResult> {
        let id = Uuid::new_v4();
        let meta = self
            .request(
                id,
                Phase::Compose,
                &[Operation::Revenue],
                "",
                &mut GatewayCallStats::default(),
            )
            .await?;
        let parsed: Composition = decode(&meta.content)?;
        permutation(parsed.order.iter().copied(), 1)?;
        Ok(ConnectionTestResult {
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
        context_flags: &str,
        stats: &mut GatewayCallStats,
    ) -> Result<CompletionMeta> {
        let profile = self.profile();
        let opts = PayloadOptions {
            model: &self.model,
            reasoning_control: profile.reasoning_control,
            use_json_schema: profile.supports_json_schema,
            temperature_zero: self.temperature_zero && profile.id != "mock",
            context_flags,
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
            .complete(&self.journal, id, &payload, phase, ops.len(), stats)
            .await;
        stats.latency_ms += start.elapsed().as_millis() as u64;
        if let Ok(meta) = &result {
            stats.add_meta(meta);
        }
        result
    }

    pub async fn plan_with_context(
        &self,
        id: Uuid,
        candidates: &[Operation],
        context_flags: &str,
        stats: &mut GatewayCallStats,
    ) -> Result<(Vec<Operation>, CompletionMeta)> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Plan {
            order: Vec<usize>,
        }
        let meta = self
            .request(id, Phase::Plan, candidates, context_flags, stats)
            .await?;
        let Plan { order } = decode(&meta.content)?;
        permutation(order.iter().copied(), candidates.len())?;
        let ordered = order.into_iter().map(|i| candidates[i]).collect();
        Ok((ordered, meta))
    }

    pub async fn compose_with_context(
        &self,
        id: Uuid,
        ops: &[Operation],
        context_flags: &str,
        stats: &mut GatewayCallStats,
    ) -> Result<(Composition, CompletionMeta)> {
        let meta = self
            .request(id, Phase::Compose, ops, context_flags, stats)
            .await?;
        let answer: Composition = decode(&meta.content)?;
        permutation(answer.order.iter().copied(), ops.len())?;
        Ok((answer, meta))
    }

    pub async fn plan(&self, id: Uuid, candidates: &[Operation]) -> Result<Vec<Operation>> {
        Ok(self
            .plan_with_context(id, candidates, "", &mut GatewayCallStats::default())
            .await?
            .0)
    }

    pub async fn compose_answer(&self, id: Uuid, ops: &[Operation]) -> Result<Composition> {
        Ok(self
            .compose_with_context(id, ops, "", &mut GatewayCallStats::default())
            .await?
            .0)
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

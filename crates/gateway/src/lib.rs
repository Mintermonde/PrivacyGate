#![forbid(unsafe_code)]

pub mod cloud;
mod journal;
mod privacy;
mod provider;
#[cfg(any(test, feature = "test-utils"))]
pub mod rc9;
pub mod registry;

use anyhow::{Result, anyhow, bail, ensure};
use engine::Operation;
use journal::Journal;
use privacy::{
    PayloadOptions, Phase, PolzaPayload, ReasoningParam, TokenParam, ValidatedPayload,
    valid_model_id, valid_route_id,
};
use provider::{CloudProvider, CompletionMeta, MockProvider, OpenAiCompatible};
use registry::{
    CatalogEntry, CatalogRoute, CompatibilityStatus, ProviderProfile, RetentionPolicy,
    RoutingOptions, SupportLevel, curated_catalog, find_profile,
};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use std::{env, time::Duration};
use uuid::Uuid;

pub struct Gateway {
    revision: Uuid,
    catalog: std::sync::Mutex<Vec<CatalogEntry>>,
    provider: CloudProvider,
    model: String,
    routing: RoutingOptions,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Goal {
    Result,
    Compare,
    Rank,
    Count,
    Recommend,
    ExplainMargin,
    CustomerTotals,
    Review,
    Analyze,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum SafeSignal {
    HighConcentration = 1 << 0,
    ModerateConcentration = 1 << 1,
    RepaymentScenario = 1 << 2,
    PostFiltered = 1 << 3,
    CounterfactualGain = 1 << 4,
    CounterfactualGap = 1 << 5,
    UnitRatioActive = 1 << 6,
    PeriodGrowth = 1 << 7,
    PeriodDecline = 1 << 8,
    ZeroCostCaveat = 1 << 9,
    CountOnly = 1 << 10,
    BaselineCompared = 1 << 11,
    InventoryRisk = 1 << 12,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SafeSignals(pub u16);

impl SafeSignals {
    pub fn set(&mut self, sig: SafeSignal) {
        self.0 |= sig as u16;
    }

    pub fn has(self, sig: SafeSignal) -> bool {
        (self.0 & (sig as u16)) != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn names(self) -> Vec<&'static str> {
        use SafeSignal::*;
        [
            (HighConcentration, "HighConcentration"),
            (ModerateConcentration, "ModerateConcentration"),
            (RepaymentScenario, "RepaymentScenario"),
            (PostFiltered, "PostFiltered"),
            (CounterfactualGain, "CounterfactualGain"),
            (CounterfactualGap, "CounterfactualGap"),
            (UnitRatioActive, "UnitRatioActive"),
            (PeriodGrowth, "PeriodGrowth"),
            (PeriodDecline, "PeriodDecline"),
            (ZeroCostCaveat, "ZeroCostCaveat"),
            (CountOnly, "CountOnly"),
            (BaselineCompared, "BaselineCompared"),
            (InventoryRisk, "InventoryRisk"),
        ]
        .into_iter()
        .filter(|(s, _)| self.has(*s))
        .map(|(_, label)| label)
        .collect()
    }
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
    Prevention,
    FollowUp,
    Efficiency,
    EfficiencyBasis,
    Aging,
    StressTest,
    PriceMix,
    UnitCost,
    ConcentrationDriver,
    ScenarioSensitivity,
    CostStructure,
    CounterfactualVariance,
    BaselineShift,
    InventoryCoverage,
    NextStepNarrow,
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
    validate_answer_with_signals(text, phase, ops, SafeSignals::default())
}

fn validate_answer_with_signals(
    text: &str,
    phase: Phase,
    ops: &[Operation],
    signals: SafeSignals,
) -> Result<Composition> {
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
    if matches!(phase, Phase::Compose(_, _, Some(Goal::Review))) {
        ensure!(
            ops.len() == 1
                && relation == Relation::Verification
                && matches!(presentation, Presentation::Steps),
            "schema_mismatch: invalid review"
        );
    }

    let options = phase.options_with_signals(ops, signals);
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

pub fn extract_http_status(err: &anyhow::Error) -> Option<u16> {
    let msg = err.to_string();
    let rest = msg.strip_prefix("provider_http:")?;
    let (_, st) = rest.split_once(':')?;
    st.parse().ok()
}

pub fn classify_error(err: &anyhow::Error) -> &'static str {
    let msg = err.to_string();
    if let Some(rest) = msg.strip_prefix("provider_http:") {
        let code = rest.split(':').next().unwrap_or_default();
        return match code {
            "auth_failed" => "auth_failed",
            "insufficient_balance" => "insufficient_balance",
            "access_forbidden" => "access_forbidden",
            "model_unavailable" => "model_unavailable",
            "route_unavailable" => "route_unavailable",
            "price_limit_exceeded" => "price_limit_exceeded",
            "incompatible_parameter" => "incompatible_parameter",
            "rate_limited" => "rate_limited",
            "provider_http_5xx" => "provider_http_5xx",
            "provider_timeout" => "provider_timeout",
            _ => "provider_error",
        };
    }
    if msg.contains("TRUNCATED:") {
        "truncated"
    } else if msg.contains("INVALID_GRAPH:")
        || msg.contains("invalid reference")
        || msg.contains("missing reference")
    {
        "duplicate_or_missing_fact"
    } else if msg.contains("UNSUPPORTED_OPERATION:") || msg.contains("unknown_predicate") {
        "unknown_predicate"
    } else if msg.contains("SCHEMA_MISMATCH:") || msg.contains("schema_mismatch") {
        "schema_mismatch"
    } else if msg.contains("INVALID_JSON:") || msg.contains("invalid provider") {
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

pub fn safe_rejection_code(err: &anyhow::Error) -> &'static str {
    let msg = err.to_string();
    for code in [
        "SYNTH_STRUCTURE",
        "SYNTH_TYPE",
        "SYNTH_PLACEHOLDER",
        "SYNTH_SEMANTIC",
    ] {
        if msg.starts_with(code) {
            return code;
        }
    }
    if msg.starts_with("provider_http:") {
        return classify_error(err);
    }
    if msg.contains("TRUNCATED:") {
        "TRUNCATED"
    } else if msg.contains("INVALID_GRAPH:")
        || msg.contains("invalid reference")
        || msg.contains("missing reference")
    {
        "INVALID_GRAPH"
    } else if msg.contains("UNSUPPORTED_OPERATION:") || msg.contains("unknown_predicate") {
        "UNSUPPORTED_OPERATION"
    } else if msg.contains("SCHEMA_MISMATCH:") || msg.contains("schema_mismatch") {
        "SCHEMA_MISMATCH"
    } else if msg.contains("INVALID_JSON:") || msg.contains("invalid provider") {
        "INVALID_JSON"
    } else if msg.contains("forbidden payload") {
        "payload_blocked"
    } else if msg.contains("rejected") {
        "provider_rejected"
    } else if msg.contains("unavailable") {
        "provider_unavailable"
    } else {
        "SCHEMA_MISMATCH"
    }
}

pub fn safe_error_message(code: &str, http_status: Option<u16>) -> String {
    let status = http_status.map_or(String::new(), |s| format!(" (HTTP {s})"));
    match code {
        "auth_failed" => format!("Ошибка авторизации{status}: проверьте API-ключ провайдера."),
        "insufficient_balance" => format!("Недостаточный баланс у провайдера{status}."),
        "access_forbidden" => format!("Доступ запрещён политикой провайдера{status}."),
        "model_unavailable" => {
            format!("Выбранная модель недоступна или не найдена у провайдера{status}.")
        }
        "route_unavailable" => {
            format!("Нет доступного маршрута поставщика под текущие ограничения{status}.")
        }
        "price_limit_exceeded" => {
            format!("Стоимость маршрута превышает заданный лимит max_price{status}.")
        }
        "incompatible_parameter" => format!(
            "Модель или маршрут отклонили параметры запроса (reasoning/response_format/max_tokens){status}."
        ),
        "rate_limited" => format!("Превышен лимит запросов провайдера{status}. Повторите позже."),
        "provider_http_5xx" => format!("Временная ошибка сервера провайдера{status}."),
        "provider_timeout" => "Истекло время ожидания ответа провайдера.".into(),
        "provider_error" => format!("Ошибка обращения к провайдеру{status}."),
        "TRUNCATED" | "truncated" => {
            "Ответ модели обрезан по лимиту токенов (finish_reason=length).".into()
        }
        "INVALID_JSON" | "invalid_json" => {
            "Модель вернула пустой ответ или синтаксически некорректный JSON.".into()
        }
        "INVALID_GRAPH" => {
            "План модели содержит недопустимую топологию графа (дубли или цикл).".into()
        }
        "UNSUPPORTED_OPERATION" => "План модели запросил операцию вне разрешённой области.".into(),
        "SYNTH_STRUCTURE" => "В ответе модели нарушена структура полей.".into(),
        "SYNTH_TYPE" => "Модель вернула поле неверного типа.".into(),
        "SYNTH_PLACEHOLDER" => "Не подтверждены ссылки модели на показатели.".into(),
        "SYNTH_SEMANTIC" => {
            "Модель пропустила обязательный вывод или добавила непроверенные сведения.".into()
        }
        "SCHEMA_MISMATCH" | "schema_mismatch" => {
            "Ответ модели нарушил схему или ограничения подстановки значений.".into()
        }
        _ => "Ответ провайдера отклонён проверкой структуры.".into(),
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct GatewayCallStats {
    pub costs_rub: Vec<serde_json::Number>,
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
        if let Some(cost) = &meta.cost_rub {
            self.costs_rub.push(cost.clone());
        }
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
    pub routing: RoutingOptions,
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
    pub routing: RoutingOptions,
    pub model_json_schema: SupportLevel,
    pub model_json_object: SupportLevel,
    pub active_routes: Vec<String>,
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
            routing: RoutingOptions::default(),
        })
        .await
    }

    pub async fn from_config(cfg: GatewayConfig) -> Result<Self> {
        Self::from_config_with_catalog(cfg, Vec::new()).await
    }

    async fn from_config_with_catalog(
        cfg: GatewayConfig,
        mut cached_catalog: Vec<CatalogEntry>,
    ) -> Result<Self> {
        if cfg.provider_id == "polza" {
            Self::check_endpoint(&cfg)?;
            ensure!(cfg.retries == 0, "Polza.AI retries must be zero");
            for route in &cfg.routing.only_providers {
                ensure!(valid_route_id(route), "invalid routing provider slug");
            }
            ensure!(
                cfg.routing.only_providers.len() <= 8,
                "too many routing providers"
            );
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
        if cached_catalog.is_empty() {
            cached_catalog = curated_catalog(profile.id);
        }
        if let Some(entry) = cached_catalog.iter().find(|e| e.id == model) {
            ensure!(
                entry.json_schema != SupportLevel::Unsupported
                    || entry.json_object != SupportLevel::Unsupported,
                "model does not support structured JSON output"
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
            catalog: std::sync::Mutex::new(cached_catalog),
            provider,
            model,
            routing: cfg.routing,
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

    pub fn routing(&self) -> &RoutingOptions {
        &self.routing
    }

    pub fn set_catalog(&self, entries: Vec<CatalogEntry>) {
        if let Ok(mut guard) = self.catalog.lock() {
            *guard = entries;
        }
    }

    pub fn catalog_snapshot(&self) -> Vec<CatalogEntry> {
        self.catalog.lock().map(|c| c.clone()).unwrap_or_default()
    }

    fn resolve_model_entry(&self) -> Option<CatalogEntry> {
        if let Ok(guard) = self.catalog.lock()
            && let Some(found) = guard.iter().find(|e| e.id == self.model)
        {
            return Some(found.clone());
        }
        curated_catalog(self.profile().id)
            .into_iter()
            .find(|e| e.id == self.model)
    }

    fn select_polza_routes(&self, entry: Option<&CatalogEntry>) -> Vec<String> {
        if !self.routing.only_providers.is_empty() {
            return self.routing.only_providers.clone();
        }
        let Some(entry) = entry else {
            return Vec::new();
        };
        let within_price = |r: &CatalogRoute| -> bool {
            if !self.routing.price_limit_enabled {
                return true;
            }
            let ok_p = r
                .prompt_per_million
                .as_deref()
                .and_then(|s| s.parse::<f64>().ok())
                .is_none_or(|v| v <= f64::from(self.routing.max_prompt_rub));
            let ok_c = r
                .completion_per_million
                .as_deref()
                .and_then(|s| s.parse::<f64>().ok())
                .is_none_or(|v| v <= f64::from(self.routing.max_completion_rub));
            ok_p && ok_c
        };
        let ok_residency = |r: &CatalogRoute| -> bool {
            !self.routing.data_residency_ru
                || r.is_fz152_compliant == Some(true)
                || r.stores_data_in_russia == Some(true)
        };
        let mut eligible: Vec<&CatalogRoute> = entry
            .routes
            .iter()
            .filter(|r| {
                !r.is_unofficial.unwrap_or(false)
                    && ok_residency(r)
                    && within_price(r)
                    && (r.json_schema == SupportLevel::Supported
                        || r.json_object != SupportLevel::Unsupported)
            })
            .collect();
        // Prefer routes with strict json_schema support first.
        let schema_routes: Vec<&CatalogRoute> = eligible
            .iter()
            .copied()
            .filter(|r| r.json_schema == SupportLevel::Supported)
            .collect();
        if !schema_routes.is_empty() {
            eligible = schema_routes;
        }
        // Prefer routes that support disabling/minimizing reasoning so thinking does not exhaust JSON budget.
        let low_think_routes: Vec<&CatalogRoute> = eligible
            .iter()
            .copied()
            .filter(|r| {
                r.reasoning_efforts
                    .iter()
                    .any(|e| e == "none" || e == "minimal")
            })
            .collect();
        if !low_think_routes.is_empty() {
            eligible = low_think_routes;
        }
        eligible.sort_by(|a, b| {
            let cost = |r: &CatalogRoute| {
                r.prompt_per_million
                    .as_deref()
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(1e9)
                    + r.completion_per_million
                        .as_deref()
                        .and_then(|s| s.parse::<f64>().ok())
                        .unwrap_or(1e9)
            };
            cost(a).total_cmp(&cost(b))
        });
        eligible
            .into_iter()
            .take(8)
            .map(|r| r.name.clone())
            .collect()
    }

    pub fn status(&self) -> GatewayStatus {
        let p = self.profile();
        let entry = self.resolve_model_entry();
        let active_routes = if p.id == "polza" {
            self.select_polza_routes(entry.as_ref())
        } else {
            Vec::new()
        };
        let (model_json_schema, model_json_object) = match &entry {
            Some(e) => {
                if !active_routes.is_empty() {
                    let matched: Vec<&CatalogRoute> = e
                        .routes
                        .iter()
                        .filter(|r| active_routes.contains(&r.name))
                        .collect();
                    if matched.is_empty() {
                        (e.json_schema, e.json_object)
                    } else {
                        let js = if matched
                            .iter()
                            .all(|r| r.json_schema == SupportLevel::Supported)
                        {
                            SupportLevel::Supported
                        } else if matched
                            .iter()
                            .all(|r| r.json_schema == SupportLevel::Unsupported)
                        {
                            SupportLevel::Unsupported
                        } else {
                            SupportLevel::Unknown
                        };
                        let jo = if matched
                            .iter()
                            .any(|r| r.json_object == SupportLevel::Supported)
                        {
                            SupportLevel::Supported
                        } else {
                            e.json_object
                        };
                        (js, jo)
                    }
                } else {
                    (e.json_schema, e.json_object)
                }
            }
            None => (
                if p.supports_json_schema {
                    SupportLevel::Supported
                } else {
                    SupportLevel::Unknown
                },
                if p.supports_json_mode {
                    SupportLevel::Supported
                } else {
                    SupportLevel::Unknown
                },
            ),
        };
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
            routing: self.routing.clone(),
            model_json_schema,
            model_json_object,
            active_routes,
        }
    }

    pub async fn audit(&self) -> Result<String> {
        self.journal.read().await
    }

    pub async fn blocked(&self, id: Uuid) -> Result<()> {
        self.journal.blocked(id).await
    }

    pub async fn disclosure(&self, id: Uuid) -> Result<()> {
        self.journal.disclosure(id).await
    }

    pub async fn security_events(&self) -> Result<Vec<serde_json::Value>> {
        let raw = self.journal.read_file("policy.jsonl").await?;
        let mut events = vec![];
        for line in raw.lines().rev() {
            let e: serde_json::Value = serde_json::from_str(line)?;
            if e["category"] == "disclosure_or_bypass" {
                events.push(e);
            }
        }
        Ok(events)
    }

    pub async fn list_models(&self) -> Result<Vec<String>> {
        let entries = self.list_catalog().await?;
        Ok(entries.into_iter().map(|e| e.id).collect())
    }

    pub async fn list_catalog(&self) -> Result<Vec<CatalogEntry>> {
        let entries = self.provider.list_models(&self.journal).await?;
        self.catalog
            .lock()
            .map_err(|_| anyhow!("model catalog unavailable"))?
            .clone_from(&entries);
        Ok(entries)
    }

    /// Fetch official public catalog for Polza.AI without an API key (zero billing).
    pub async fn fetch_public_polza_catalog() -> Result<Vec<CatalogEntry>> {
        let mut profile = find_profile("polza")
            .ok_or_else(|| anyhow!("unknown cloud provider"))?
            .clone();
        profile.auth_mode = registry::AuthMode::None;
        let leaked: &'static ProviderProfile = Box::leak(Box::new(profile));
        let remote = OpenAiCompatible::new(
            leaked,
            leaked.base_url,
            None,
            Duration::from_secs(30),
            0,
            false,
        )
        .await?;
        let journal = Journal(".private".into());
        remote.list_models(&journal).await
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
        self.reconfigure_with_catalog(cfg, &[]).await
    }

    pub async fn reconfigure_with_catalog(
        &self,
        cfg: GatewayConfig,
        extra_catalog: &[CatalogEntry],
    ) -> Result<Self> {
        Self::check_endpoint(&cfg)?;
        let profile =
            find_profile(&cfg.provider_id).ok_or_else(|| anyhow!("unknown cloud provider"))?;
        let url = cfg
            .base_url
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(profile.base_url)
            .trim_end_matches('/');
        let current = self.provider() == profile.id && self.provider.base_url() == url;
        let mut combined_catalog = if !extra_catalog.is_empty() {
            extra_catalog.to_vec()
        } else if current {
            self.catalog_snapshot()
        } else {
            Vec::new()
        };
        if combined_catalog.is_empty() {
            combined_catalog = curated_catalog(profile.id);
        }
        if let Some(model) = cfg.model.as_ref().filter(|s| !s.is_empty()) {
            ensure!(
                model == profile.default_model
                    || profile.supported_models.contains(&model.as_str())
                    || combined_catalog.iter().any(|e| e.id == *model)
                    || (current && model == self.model()),
                "model not in profile or active catalog"
            );
        }
        Self::from_config_with_catalog(cfg, combined_catalog).await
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

    pub fn is_local_loopback(&self) -> bool {
        self.profile().id == "ollama"
    }

    async fn request(
        &self,
        id: Uuid,
        phase: Phase,
        ops: &[Operation],
        goals: &[Goal],
        stats: &mut GatewayCallStats,
    ) -> Result<CompletionMeta> {
        self.request_with_signals(id, phase, ops, SafeSignals::default(), goals, stats)
            .await
    }

    async fn send_cloud_phase(
        &self,
        id: Uuid,
        min_tokens: Option<u16>,
        build: impl FnOnce(PayloadOptions<'_>) -> Result<ValidatedPayload>,
        mock_fn: impl FnOnce() -> String,
        stats: &mut GatewayCallStats,
    ) -> Result<CompletionMeta> {
        stats.attempts += 1;
        let profile = self.profile();
        let entry = self.resolve_model_entry();
        let active_routes = if profile.id == "polza" {
            self.select_polza_routes(entry.as_ref())
        } else {
            Vec::new()
        };
        let matched_routes: Vec<&CatalogRoute> = entry
            .as_ref()
            .map(|e| {
                e.routes
                    .iter()
                    .filter(|r| active_routes.contains(&r.name))
                    .collect()
            })
            .unwrap_or_default();

        let (use_json_schema, json_object_ok, use_max_tokens, supports_temp, efforts) =
            if profile.id == "mock" {
                (true, true, false, false, Vec::new())
            } else if profile.id == "ollama" {
                (true, true, false, true, vec!["none".to_owned()])
            } else if !matched_routes.is_empty() {
                let js = matched_routes
                    .iter()
                    .all(|r| r.json_schema == SupportLevel::Supported);
                let jo = matched_routes
                    .iter()
                    .all(|r| r.json_object != SupportLevel::Unsupported);
                let mt = matched_routes.iter().all(|r| r.max_tokens);
                let temp = matched_routes.iter().all(|r| r.temperature);
                let eff: Vec<String> = matched_routes[0]
                    .reasoning_efforts
                    .iter()
                    .filter(|e| {
                        matched_routes[1..]
                            .iter()
                            .all(|r| r.reasoning_efforts.contains(e))
                    })
                    .cloned()
                    .collect();
                (js, jo, mt, temp, eff)
            } else if let Some(e) = &entry {
                (
                    e.json_schema == SupportLevel::Supported,
                    e.json_object != SupportLevel::Unsupported,
                    e.max_tokens && !e.max_completion_tokens || profile.id == "polza",
                    e.temperature,
                    e.reasoning_efforts.clone(),
                )
            } else {
                (
                    profile.supports_json_schema && profile.id != "polza",
                    profile.supports_json_mode,
                    profile.id == "polza",
                    true,
                    Vec::new(),
                )
            };

        if !use_json_schema && !json_object_ok {
            self.blocked(id).await?;
            bail!("provider_http:incompatible_parameter:none");
        }

        let (reasoning_param, default_budget) = if profile.id == "ollama" {
            (ReasoningParam::Effort("none"), 960)
        } else if profile.id == "polza" {
            if efforts.iter().any(|e| e == "minimal") {
                (ReasoningParam::PolzaEffort("minimal"), 256)
            } else if efforts.iter().any(|e| e == "none") {
                (ReasoningParam::PolzaEffort("none"), 512)
            } else {
                (ReasoningParam::None, 960)
            }
        } else {
            (ReasoningParam::None, 960)
        };
        let token_budget = min_tokens.map_or(default_budget, |m| default_budget.max(m));
        let token_param = if use_max_tokens {
            TokenParam::MaxTokens(token_budget)
        } else {
            TokenParam::MaxCompletionTokens(token_budget)
        };

        let polza = (profile.id == "polza").then(|| PolzaPayload {
            only: &active_routes,
            allow_fallbacks: self.routing.allow_fallbacks,
            require_parameters: true,
            max_prompt_rub: self
                .routing
                .price_limit_enabled
                .then_some(self.routing.max_prompt_rub),
            max_completion_rub: self
                .routing
                .price_limit_enabled
                .then_some(self.routing.max_completion_rub),
            max_request_rub: self
                .routing
                .price_limit_enabled
                .then_some(self.routing.max_request_rub),
            data_residency_ru: self.routing.data_residency_ru,
        });

        let opts = PayloadOptions {
            model: &self.model,
            store_false: profile.id != "mock",
            temperature_zero: self.temperature_zero && profile.id != "mock" && supports_temp,
            token_param,
            reasoning_param,
            polza,
            use_json_schema,
            goals: &[Goal::Analyze],
            signals: SafeSignals::default(),
        };
        let payload = match build(opts) {
            Ok(payload) => payload,
            Err(error) => {
                self.blocked(id).await?;
                return Err(error);
            }
        };
        let start = std::time::Instant::now();
        let result = self
            .provider
            .complete_cloud_json(&self.journal, id, &payload, mock_fn, stats)
            .await;
        stats.latency_ms += start.elapsed().as_millis() as u64;
        result
    }

    pub async fn interpret_semantic_plan(
        &self,
        id: Uuid,
        req: &cloud::SafeSemanticRequest,
        stats: &mut GatewayCallStats,
    ) -> Result<cloud::ValidatedCloudPlan> {
        let meta = self
            .send_cloud_phase(
                id,
                Some(2048),
                |opts| cloud::build_plan_payload(opts, req),
                || cloud::mock_plan_response(req),
                stats,
            )
            .await?;
        cloud::validate_cloud_plan(&meta.content, req)
    }

    pub async fn synthesize_analytical_answer(
        &self,
        id: Uuid,
        bundle: &cloud::SafeEvidenceBundle,
        values: &cloud::LocalPlaceholderValues,
        stats: &mut GatewayCallStats,
    ) -> Result<cloud::ValidatedSynthesis> {
        let meta = self
            .send_cloud_phase(
                id,
                Some(3072),
                |opts| cloud::build_synthesis_payload(opts, bundle),
                || cloud::mock_synthesis_response(bundle),
                stats,
            )
            .await?;
        cloud::validate_and_bind_synthesis(&meta.content, bundle, values)
    }

    async fn request_with_signals(
        &self,
        id: Uuid,
        phase: Phase,
        ops: &[Operation],
        signals: SafeSignals,
        goals: &[Goal],
        stats: &mut GatewayCallStats,
    ) -> Result<CompletionMeta> {
        stats.attempts += 1;
        let profile = self.profile();
        let entry = self.resolve_model_entry();
        let active_routes = if profile.id == "polza" {
            self.select_polza_routes(entry.as_ref())
        } else {
            Vec::new()
        };
        let matched_routes: Vec<&CatalogRoute> = entry
            .as_ref()
            .map(|e| {
                e.routes
                    .iter()
                    .filter(|r| active_routes.contains(&r.name))
                    .collect()
            })
            .unwrap_or_default();

        let (use_json_schema, json_object_ok, use_max_tokens, supports_temp, efforts) =
            if profile.id == "mock" {
                (true, true, false, false, Vec::new())
            } else if profile.id == "ollama" {
                (true, true, false, true, vec!["none".to_owned()])
            } else if !matched_routes.is_empty() {
                let js = matched_routes
                    .iter()
                    .all(|r| r.json_schema == SupportLevel::Supported);
                let jo = matched_routes
                    .iter()
                    .all(|r| r.json_object != SupportLevel::Unsupported);
                let mt = matched_routes.iter().all(|r| r.max_tokens);
                let temp = matched_routes.iter().all(|r| r.temperature);
                let eff: Vec<String> = matched_routes[0]
                    .reasoning_efforts
                    .iter()
                    .filter(|e| {
                        matched_routes[1..]
                            .iter()
                            .all(|r| r.reasoning_efforts.contains(e))
                    })
                    .cloned()
                    .collect();
                (js, jo, mt, temp, eff)
            } else if let Some(e) = &entry {
                (
                    e.json_schema == SupportLevel::Supported,
                    e.json_object != SupportLevel::Unsupported,
                    e.max_tokens && !e.max_completion_tokens || profile.id == "polza",
                    e.temperature,
                    e.reasoning_efforts.clone(),
                )
            } else {
                (
                    profile.supports_json_schema && profile.id != "polza",
                    profile.supports_json_mode,
                    profile.id == "polza",
                    true,
                    Vec::new(),
                )
            };

        if !use_json_schema && !json_object_ok {
            self.blocked(id).await?;
            bail!("provider_http:incompatible_parameter:none");
        }

        let (reasoning_param, token_budget) = if profile.id == "ollama" {
            (ReasoningParam::Effort("none"), 960)
        } else if profile.id == "polza" {
            if efforts.iter().any(|e| e == "minimal") {
                (ReasoningParam::PolzaEffort("minimal"), 256)
            } else if efforts.iter().any(|e| e == "none") {
                (ReasoningParam::PolzaEffort("none"), 512)
            } else {
                (ReasoningParam::None, 960)
            }
        } else {
            (ReasoningParam::None, 960)
        };

        let token_param = if use_max_tokens {
            TokenParam::MaxTokens(token_budget)
        } else {
            TokenParam::MaxCompletionTokens(token_budget)
        };

        let polza = (profile.id == "polza").then(|| PolzaPayload {
            only: &active_routes,
            allow_fallbacks: self.routing.allow_fallbacks,
            require_parameters: true,
            max_prompt_rub: self
                .routing
                .price_limit_enabled
                .then_some(self.routing.max_prompt_rub),
            max_completion_rub: self
                .routing
                .price_limit_enabled
                .then_some(self.routing.max_completion_rub),
            max_request_rub: self
                .routing
                .price_limit_enabled
                .then_some(self.routing.max_request_rub),
            data_residency_ru: self.routing.data_residency_ru,
        });

        let opts = PayloadOptions {
            model: &self.model,
            store_false: profile.id != "mock",
            temperature_zero: self.temperature_zero && profile.id != "mock" && supports_temp,
            token_param,
            reasoning_param,
            polza,
            use_json_schema,
            goals,
            signals,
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
            .complete(&self.journal, id, &payload, phase, ops, signals, stats)
            .await;
        stats.latency_ms += start.elapsed().as_millis() as u64;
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
        let phase = Phase::for_goals(focus, goals);
        let meta = self.request(id, phase, ops, goals, stats).await?;
        validate_answer(&meta.content, phase, ops)
    }

    pub async fn analyze_safe_structure(
        &self,
        id: Uuid,
        ops: &[Operation],
        signals: SafeSignals,
        goals: &[Goal],
        focus: Focus,
        stats: &mut GatewayCallStats,
    ) -> Result<Composition> {
        let phase = Phase::for_goals_and_signals(focus, goals, signals);
        let meta = self
            .request_with_signals(id, phase, ops, signals, goals, stats)
            .await?;
        validate_answer_with_signals(&meta.content, phase, ops, signals)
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

    #[cfg(any(test, feature = "test-utils"))]
    pub fn for_test_loopback(
        provider_id: &str,
        model: &str,
        endpoint_url: String,
        journal_dir: &std::path::Path,
    ) -> Result<Self> {
        let profile = find_profile(provider_id).ok_or_else(|| anyhow!("unknown cloud provider"))?;
        let provider = OpenAiCompatible::for_mock_server(
            profile,
            "synthetic-test-key".into(),
            Duration::from_secs(5),
            0,
            endpoint_url,
        )?;
        Ok(Self {
            revision: Uuid::new_v4(),
            catalog: std::sync::Mutex::new(curated_catalog(profile.id)),
            provider: CloudProvider::Remote(provider),
            model: model.to_owned(),
            routing: RoutingOptions::default(),
            min_group: 5,
            journal: Journal(journal_dir.to_path_buf()),
            timeout_secs: 5,
            retries: 0,
            temperature_zero: true,
            has_api_key: true,
        })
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

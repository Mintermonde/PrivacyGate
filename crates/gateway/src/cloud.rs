use crate::privacy::{
    FORMAT_JSON_OBJECT, FORMAT_SCHEMA, PayloadOptions, USER, ValidatedPayload,
    encode_options_prefix, tool_label, valid_model_id,
};
use anyhow::{Result, anyhow, bail, ensure};
use engine::Operation;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// Safe cloud representation of query semantics. Contains zero raw user text,
/// customer names, dates, document IDs, numbers or entity keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeriodRelation {
    Unspecified,
    SinglePeriod,
    TwoPeriodsCompare,
    SequentialShift,
    CounterfactualTwoPeriod,
    OpenBalanceAsOf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafeGrouping {
    Detail,
    Customer,
    ItemWarehouse,
    Reason,
    Period,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafeSemanticRequest {
    pub candidates: Vec<Operation>,
    pub period_relation: PeriodRelation,
    pub grouping: SafeGrouping,
    pub independent_filters: u8,
    pub has_limit: bool,
    pub has_repayment_scenario: bool,
    pub has_cost_counterfactual: bool,
    pub has_unit_ratio: bool,
    pub has_cost_price_audit: bool,
    pub has_dialogue_context: bool,
    pub wants_explanation: bool,
    pub wants_recommendation: bool,
    pub wants_risks: bool,
    pub wants_compact: bool,
    pub wants_no_table: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum AnalyticalFocus {
    FinancialPerformance,
    CreditRisk,
    CostStructure,
    InventoryRisk,
    ComparativeDynamics,
    DialogueDrilldown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum TablePreference {
    Compact,
    Detailed,
    SummaryOnly,
    TransposedComparison,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum RecommendedCheck {
    CheckZeroCostPrices,
    CheckMissingCostPrices,
    CheckCancelledOrders,
    CheckPopulationDenominator,
    CheckPaymentAdvances,
    CheckStockCoverage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedCloudPlan {
    pub ordered_ops: Vec<Operation>,
    pub focus: AnalyticalFocus,
    pub table_preference: TablePreference,
    pub extra_checks: Vec<RecommendedCheck>,
    pub join_customer_orders_debt: bool,
    pub include_cost_audit: bool,
    pub include_counterfactual: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceRole {
    PeriodTarget,
    PeriodReference,
    Revenue,
    Cost,
    Profit,
    MarginPct,
    CostPerUnit,
    CostRatioPct,
    ProjectedCost,
    ProjectedProfit,
    ProjectedRevenue,
    ProfitDelta,
    DebtSelected,
    DebtPopulation,
    ExpectedRepayment,
    RemainingDebt,
    RepaymentSharePct,
    OrdersCount,
    OrdersSum,
    StockPositions,
    NullCostCount,
    ZeroCostCount,
    SelectedCount,
    PopulationCount,
    AdvanceCreditSum,
    BaselineCount,
    BaselineSum,
    BaselineDelta,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceTrend {
    Neutral,
    Positive,
    Zero,
    Negative,
    Growth,
    Decline,
    Flat,
    HighConcentration,
    ModerateConcentration,
    LowConcentration,
    IssueDetected,
    Clean,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceholderSpec {
    pub token: String,
    pub role: EvidenceRole,
    pub trend: EvidenceTrend,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataGapKind {
    MissingPurchasePrices,
    ZeroPurchasePrices,
    IndirectExpensesExcluded,
    CancelledOrdersPresent,
    CustomerAdvancesPresent,
    SinglePeriodBaselineMissing,
    UnitCostDenominatorZero,
}

/// Strictly anonymized safe evidence passed to Cloud LLM for analytical reasoning.
/// Never carries rubles, kopeks, real IDs, PII, customer names, or dates.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SafeEvidenceBundle {
    pub domain: Option<Operation>,
    pub placeholders: Vec<PlaceholderSpec>,
    pub data_gaps: Vec<DataGapKind>,
    pub wants_explanation: bool,
    pub wants_recommendation: bool,
    pub wants_risks: bool,
    pub wants_no_table: bool,
    pub is_partial: bool,
    pub allowed_literals: Vec<String>,
}

/// Local-only placeholder value map. Never serialized to network or cloud audit.
#[derive(Debug, Clone, Default)]
pub struct LocalPlaceholderValues(pub BTreeMap<String, String>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedSynthesis {
    pub headline: String,
    pub facts: Vec<String>,
    pub analysis: String,
    pub analysis_has_token: bool,
    pub hypotheses: Vec<String>,
    pub recommendations: Vec<String>,
    pub data_gaps: Vec<String>,
    pub referenced_tokens: Vec<String>,
}

const PLAN_SYS: &str = "You are the PrivacyGate analytical planner. Given an anonymized typed intent profile without personal data, return JSON matching the schema: select ordered_indices (permutation or valid subset indices into candidates), focus, table_preference, join_customer_orders_debt (only if both Orders and Debt are requested for customers), include_cost_audit, include_counterfactual, and up to 4 extra_checks. Never output free text or SQL.";

const SYNTH_SYS: &str = "Write all JSON values in Russian (Cyrillic). You are a financial analyst. Each field one short sentence; arrays zero or one sentence. In analysis cite a supplied {{F...}} token verbatim and explain its business implication. Prefer ExpectedRepayment or ProjectedProfit if supplied. These are scenarios, not actuals. Tokens already include units: never append a percent or currency sign. No digits outside tokens, formulas, dates, names or IDs. Neutral gives no direction. Do not invent comparisons, causes or data gaps. For risk=true or rec=true give a testable hypothesis and a concrete action specific to the domain. Use only supplied tokens in facts.";

impl SafeSemanticRequest {
    pub(crate) fn context_ascii(&self) -> String {
        let mut s = String::with_capacity(512);
        let _ = write!(
            s,
            "period={:?};group={:?};filters={};limit={};scen={};cf={};ratio={};audit={};ctx={};explain={};rec={};risk={};compact={};notable={};candidates=",
            self.period_relation,
            self.grouping,
            self.independent_filters,
            self.has_limit,
            self.has_repayment_scenario,
            self.has_cost_counterfactual,
            self.has_unit_ratio,
            self.has_cost_price_audit,
            self.has_dialogue_context,
            self.wants_explanation,
            self.wants_recommendation,
            self.wants_risks,
            self.wants_compact,
            self.wants_no_table,
        );
        for (i, &op) in self.candidates.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            let _ = write!(s, "{i}:{}", tool_label(op));
        }
        s.push(';');
        s
    }

    fn schema_end(&self) -> String {
        let max_idx = self.candidates.len().saturating_sub(1);
        serde_json::json!({
            "type": "object",
            "properties": {
                "ordered_indices": {
                    "type": "array",
                    "items": {"type": "integer", "minimum": 0, "maximum": max_idx},
                    "minItems": 1,
                    "maxItems": self.candidates.len().max(1)
                },
                "focus": {"type": "string", "enum": ["FinancialPerformance", "CreditRisk", "CostStructure", "InventoryRisk", "ComparativeDynamics", "DialogueDrilldown"]},
                "table_preference": {"type": "string", "enum": ["Compact", "Detailed", "SummaryOnly", "TransposedComparison"]},
                "join_customer_orders_debt": {"type": "boolean"},
                "include_cost_audit": {"type": "boolean"},
                "include_counterfactual": {"type": "boolean"},
                "extra_checks": {
                    "type": "array",
                    "items": {"type": "string", "enum": ["CheckZeroCostPrices", "CheckMissingCostPrices", "CheckCancelledOrders", "CheckPopulationDenominator", "CheckPaymentAdvances", "CheckStockCoverage"]},
                    "maxItems": 4
                }
            },
            "required": ["ordered_indices", "focus", "table_preference", "join_customer_orders_debt", "include_cost_audit", "include_counterfactual", "extra_checks"],
            "additionalProperties": false
        })
        .to_string()
            + "}}}"
    }
}

impl SafeEvidenceBundle {
    pub(crate) fn context_ascii(&self) -> Result<String> {
        let domain = tool_label(self.domain.ok_or_else(|| anyhow!("missing domain"))?);
        ensure!(
            !self.placeholders.is_empty() && self.placeholders.len() <= 32,
            "invalid placeholder count"
        );
        let mut s = String::with_capacity(768);
        let _ = write!(
            s,
            "domain={};partial={};explain={};rec={};risk={};notable={};gaps=",
            domain.split_ascii_whitespace().next().unwrap(),
            self.is_partial,
            self.wants_explanation,
            self.wants_recommendation,
            self.wants_risks,
            self.wants_no_table,
        );
        if self.data_gaps.is_empty() {
            s.push_str("None");
        } else {
            for (i, g) in self.data_gaps.iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                let _ = write!(s, "{g:?}");
            }
        }
        s.push_str(";tokens=");
        for (i, p) in self.placeholders.iter().enumerate() {
            ensure!(
                p.token == format!("{{{{F{i}}}}}"),
                "invalid placeholder token"
            );
            if i > 0 {
                s.push(',');
            }
            let _ = write!(s, "{}:{:?}:{:?}", p.token, p.role, p.trend);
        }
        s.push(';');
        Ok(s)
    }

    fn schema_end(&self) -> String {
        serde_json::json!({
            "type": "object",
            "properties": {
                "headline": {"type": "string"},
                "facts": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": 6},
                "analysis": {"type": "string"},
                "hypotheses": {"type": "array", "items": {"type": "string"}, "maxItems": 4},
                "recommendations": {"type": "array", "items": {"type": "string"}, "maxItems": 4},
                "data_gaps": {"type": "array", "items": {"type": "string"}, "maxItems": 4}
            },
            "required": ["headline", "facts", "analysis", "hypotheses", "recommendations", "data_gaps"],
            "additionalProperties": false
        })
        .to_string()
            + "}}}"
    }
}

pub(super) fn build_plan_payload(
    opts: PayloadOptions<'_>,
    req: &SafeSemanticRequest,
) -> Result<ValidatedPayload> {
    ensure!(
        !req.candidates.is_empty() && req.candidates.len() <= 12,
        "invalid candidate count"
    );
    let ctx = req.context_ascii();
    build_ascii_envelope(opts, PLAN_SYS, &ctx, &req.schema_end())
}

pub(super) fn build_synthesis_payload(
    opts: PayloadOptions<'_>,
    bundle: &SafeEvidenceBundle,
) -> Result<ValidatedPayload> {
    let ctx = bundle.context_ascii()?;
    build_ascii_envelope(opts, SYNTH_SYS, &ctx, &bundle.schema_end())
}

pub(super) fn build_ascii_envelope(
    opts: PayloadOptions<'_>,
    sys: &str,
    user_content: &str,
    schema_end: &str,
) -> Result<ValidatedPayload> {
    ensure!(valid_model_id(opts.model), "model not allowed");
    ensure!(
        user_content.is_ascii()
            && !user_content.contains(['\\', '@', '+', '%', '/'])
            && !user_content
                .as_bytes()
                .windows(4)
                .any(|w| w.iter().all(u8::is_ascii_digit)),
        "forbidden payload content"
    );
    let mut body = encode_options_prefix(opts)?;
    body.push_str(sys);
    body.push_str(USER);
    body.push_str(user_content);
    if opts.use_json_schema {
        body.push_str(FORMAT_SCHEMA);
        body.push_str(schema_end);
    } else {
        body.push_str(FORMAT_JSON_OBJECT);
    }
    ensure!(
        body.len() <= 8192 && body.is_ascii() && !body.contains(['\\', '@', '+', '%']),
        "forbidden cloud envelope"
    );
    Ok(ValidatedPayload::from_checked(body))
}

pub fn validate_cloud_plan(
    raw_json: &str,
    req: &SafeSemanticRequest,
) -> Result<ValidatedCloudPlan> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct WirePlan {
        ordered_indices: Vec<usize>,
        focus: AnalyticalFocus,
        table_preference: TablePreference,
        join_customer_orders_debt: bool,
        include_cost_audit: bool,
        include_counterfactual: bool,
        extra_checks: Vec<RecommendedCheck>,
    }
    let trimmed = raw_json.trim();
    ensure!(trimmed.starts_with('{'), "invalid provider object");
    let wire: WirePlan = serde_json::from_str(trimmed)
        .map_err(|_| anyhow!("schema_mismatch: invalid cloud plan"))?;
    ensure!(
        !wire.ordered_indices.is_empty(),
        "schema_mismatch: empty plan"
    );
    let mut seen = BTreeSet::new();
    let mut ordered_ops = Vec::with_capacity(wire.ordered_indices.len());
    for idx in wire.ordered_indices {
        let op = *req
            .candidates
            .get(idx)
            .ok_or_else(|| anyhow!("invalid reference: index out of bounds"))?;
        ensure!(seen.insert(idx), "invalid reference: duplicate op index");
        ordered_ops.push(op);
    }
    ensure!(
        wire.extra_checks.len() <= 6,
        "schema_mismatch: too many checks"
    );
    let join_ok = wire.join_customer_orders_debt
        && req.candidates.contains(&Operation::Orders)
        && req.candidates.contains(&Operation::Debt);
    Ok(ValidatedCloudPlan {
        ordered_ops,
        focus: wire.focus,
        table_preference: wire.table_preference,
        extra_checks: wire.extra_checks,
        join_customer_orders_debt: join_ok,
        include_cost_audit: wire.include_cost_audit || req.has_cost_price_audit,
        include_counterfactual: wire.include_counterfactual || req.has_cost_counterfactual,
    })
}

pub fn validate_and_bind_synthesis(
    raw_json: &str,
    bundle: &SafeEvidenceBundle,
    values: &LocalPlaceholderValues,
) -> Result<ValidatedSynthesis> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct WireSynth {
        headline: String,
        facts: Vec<String>,
        analysis: String,
        hypotheses: Vec<String>,
        recommendations: Vec<String>,
        data_gaps: Vec<String>,
    }
    let trimmed = raw_json.trim();
    ensure!(trimmed.starts_with('{'), "invalid provider object");
    let wire: WireSynth =
        serde_json::from_str(trimmed).map_err(|_| anyhow!("schema_mismatch: invalid synthesis"))?;
    ensure!(
        !wire.headline.trim().is_empty(),
        "schema_mismatch: empty headline"
    );
    ensure!(!wire.facts.is_empty(), "schema_mismatch: empty facts");

    let valid_tokens: BTreeSet<&str> = bundle
        .placeholders
        .iter()
        .map(|p| p.token.as_str())
        .collect();
    let allowed_lits: BTreeSet<&str> = bundle.allowed_literals.iter().map(String::as_str).collect();
    let mut used = BTreeSet::new();

    let mut check_and_bind = |text: &str| -> Result<String> {
        ensure!(text.len() <= 1600, "synthesis text exceeds bound");
        ensure!(
            !text.contains("http://")
                && !text.contains("https://")
                && !text.to_ascii_uppercase().contains("SELECT ")
                && !text.to_ascii_uppercase().contains("UNION "),
            "unsafe content in model synthesis"
        );
        // Extract all {{...}} tokens and ensure each is authorized.
        let mut cursor = 0usize;
        let mut stripped = String::with_capacity(text.len());
        let mut local_used = BTreeSet::new();
        while let Some(open) = text[cursor..].find("{{") {
            let abs_open = cursor + open;
            stripped.push_str(&text[cursor..abs_open]);
            let rest = &text[abs_open..];
            let close = rest
                .find("}}")
                .ok_or_else(|| anyhow!("schema_mismatch: unclosed placeholder"))?;
            let token = &rest[..close + 2];
            ensure!(
                valid_tokens.contains(token),
                "unknown_predicate: unauthorized placeholder"
            );
            used.insert(token.to_owned());
            local_used.insert(token.to_owned());
            stripped.push(' ');
            cursor = abs_open + close + 2;
        }
        stripped.push_str(&text[cursor..]);
        ensure!(
            !stripped.contains(['{', '}']),
            "schema_mismatch: stray placeholder"
        );

        // Block hallucinated numbers, currencies or percentages outside placeholders.
        if stripped.contains(['₽', '$', '€', '%']) {
            bail!("unverified currency or percent symbol outside placeholder");
        }
        ensure!(
            !stripped.chars().any(|c| !c.is_ascii() && c.is_numeric()),
            "unverified numeric symbol"
        );
        let bytes = stripped.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i].is_ascii_digit() {
                let start = i;
                while i < bytes.len()
                    && (bytes[i].is_ascii_digit() || matches!(bytes[i], b'.' | b','))
                {
                    i += 1;
                }
                let num = stripped[start..i].trim_end_matches(['.', ',']);
                if !allowed_lits.contains(num) {
                    bail!("unverified numeric figure outside placeholder");
                }
            } else {
                i += 1;
            }
        }

        // Locally bind approved placeholder tokens to exact verified formatted values.
        let mut bound = text.to_owned();
        for tok in local_used {
            let replacement = values
                .0
                .get(&tok)
                .ok_or_else(|| anyhow!("missing local value for {tok}"))?;
            bound = bound.replace(&tok, replacement);
        }
        Ok(bound)
    };

    let headline = check_and_bind(&wire.headline)?;
    let mut facts = Vec::with_capacity(wire.facts.len());
    for f in &wire.facts {
        facts.push(check_and_bind(f)?);
    }
    let analysis = check_and_bind(&wire.analysis)?;
    let mut hypotheses = Vec::with_capacity(wire.hypotheses.len());
    for h in &wire.hypotheses {
        if !h.trim().is_empty() {
            hypotheses.push(check_and_bind(h)?);
        }
    }
    let mut recommendations = Vec::with_capacity(wire.recommendations.len());
    for r in &wire.recommendations {
        if !r.trim().is_empty() {
            recommendations.push(check_and_bind(r)?);
        }
    }
    let mut data_gaps = Vec::with_capacity(wire.data_gaps.len());
    for g in &wire.data_gaps {
        if !g.trim().is_empty() {
            data_gaps.push(check_and_bind(g)?);
        }
    }
    ensure!(
        !used.is_empty() || bundle.placeholders.is_empty(),
        "schema_mismatch: synthesis referenced no verified placeholders"
    );
    Ok(ValidatedSynthesis {
        headline,
        facts,
        analysis,
        analysis_has_token: wire.analysis.contains("{{"),
        hypotheses,
        recommendations,
        data_gaps,
        referenced_tokens: used.into_iter().collect(),
    })
}

pub(crate) fn mock_plan_response(req: &SafeSemanticRequest) -> String {
    let order: Vec<usize> = (0..req.candidates.len()).collect();
    let focus = if req.candidates.contains(&Operation::Debt) {
        "CreditRisk"
    } else if req.has_cost_counterfactual || req.has_unit_ratio || req.has_cost_price_audit {
        "CostStructure"
    } else if req.candidates.contains(&Operation::Stock)
        || req.candidates.contains(&Operation::Shortage)
    {
        "InventoryRisk"
    } else if matches!(
        req.period_relation,
        PeriodRelation::TwoPeriodsCompare
            | PeriodRelation::SequentialShift
            | PeriodRelation::CounterfactualTwoPeriod
    ) {
        "ComparativeDynamics"
    } else {
        "FinancialPerformance"
    };
    let table_preference = if req.wants_no_table {
        "SummaryOnly"
    } else if matches!(req.period_relation, PeriodRelation::TwoPeriodsCompare)
        && req.candidates.len() > 1
    {
        "TransposedComparison"
    } else if req.wants_compact || req.candidates.contains(&Operation::Debt) {
        "Compact"
    } else {
        "Detailed"
    };
    serde_json::json!({
        "ordered_indices": order,
        "focus": focus,
        "table_preference": table_preference,
        "join_customer_orders_debt": req.candidates.contains(&Operation::Orders) && req.candidates.contains(&Operation::Debt),
        "include_cost_audit": req.has_cost_price_audit || req.candidates.contains(&Operation::Profit),
        "include_counterfactual": req.has_cost_counterfactual,
        "extra_checks": []
    })
    .to_string()
}

pub(crate) fn mock_synthesis_response(bundle: &SafeEvidenceBundle) -> String {
    let tokens: Vec<&str> = bundle
        .placeholders
        .iter()
        .map(|p| p.token.as_str())
        .collect();
    let primary_spec = bundle
        .placeholders
        .iter()
        .find(|p| {
            !matches!(
                p.role,
                EvidenceRole::PeriodTarget
                    | EvidenceRole::PeriodReference
                    | EvidenceRole::NullCostCount
                    | EvidenceRole::ZeroCostCount
            )
        })
        .or_else(|| bundle.placeholders.first());
    let primary = primary_spec.map_or("{{F0}}", |p| p.token.as_str());
    let only_audit_counts = primary_spec.is_some_and(|p| {
        matches!(
            p.role,
            EvidenceRole::NullCostCount | EvidenceRole::ZeroCostCount
        )
    });
    let joined = tokens.join(", ");
    let headline = format!("Итоговый расчёт по подтверждённым показателям: {joined}.");
    let facts: Vec<String> = bundle
        .placeholders
        .iter()
        .take(5)
        .map(|p| format!("Подтверждён показатель ({:?}): {}.", p.role, p.token))
        .collect();
    let analysis = if only_audit_counts {
        format!(
            "Аналитический разбор зафиксировал ограничения полноты по служебным проверкам цен ({primary}); часть итоговых показателей не может быть подтверждена до устранения пробелов."
        )
    } else {
        format!(
            "Аналитический разбор опирается строго на проверенные агрегаты ({primary}); различия показателей отражают структуру операций без смешения знаменателей."
        )
    };
    let hypotheses = vec![if only_audit_counts {
        format!(
            "Гипотеза для проверки: проверьте заполнение закупочных цен и связей строк заказов (счётчик проверки: {primary})."
        )
    } else {
        format!(
            "Гипотеза для проверки: проверьте вклад ключевых позиций и структуру ассортимента, формирующих {primary}."
        )
    }];
    let recommendations = if bundle.wants_recommendation || bundle.wants_risks {
        vec![format!(
            "Рекомендация: детализируйте драйверы {primary} и выполните дополнительную проверку качества исходных цен и оплат."
        )]
    } else {
        vec![]
    };
    let data_gaps: Vec<String> = bundle
        .data_gaps
        .iter()
        .map(|g| match g {
            DataGapKind::MissingPurchasePrices => "Обнаружены строки без заполненной закупочной цены (NULL).".into(),
            DataGapKind::ZeroPurchasePrices => "Обнаружены номенклатурные позиции с нулевой закупочной ценой.".into(),
            DataGapKind::IndirectExpensesExcluded => "Косвенные и внереализационные расходы в расчёт валовой прибыли не включены.".into(),
            DataGapKind::CancelledOrdersPresent => "В выборке присутствуют отменённые заказы; учитывайте отличие заказов от реализаций.".into(),
            DataGapKind::CustomerAdvancesPresent => "Авансовые оплаты без реализации учтены отдельно от дебиторской задолженности.".into(),
            DataGapKind::SinglePeriodBaselineMissing => "Для сравнения требуется второй сопоставимый период.".into(),
            DataGapKind::UnitCostDenominatorZero => "База деления равна нулю для части периода.".into(),
        })
        .collect();
    serde_json::json!({
        "headline": headline,
        "facts": facts,
        "analysis": analysis,
        "hypotheses": hypotheses,
        "recommendations": recommendations,
        "data_gaps": data_gaps
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_payload_blocks_raw_text_numbers_and_pii() {
        let req = SafeSemanticRequest {
            candidates: vec![Operation::Orders, Operation::Debt],
            period_relation: PeriodRelation::TwoPeriodsCompare,
            grouping: SafeGrouping::Customer,
            independent_filters: 2,
            has_limit: true,
            has_repayment_scenario: false,
            has_cost_counterfactual: false,
            has_unit_ratio: false,
            has_cost_price_audit: false,
            has_dialogue_context: false,
            wants_explanation: true,
            wants_recommendation: true,
            wants_risks: true,
            wants_compact: true,
            wants_no_table: false,
        };
        let opts = PayloadOptions {
            model: "gpt-4.1-mini",
            store_false: true,
            temperature_zero: true,
            token_param: crate::privacy::TokenParam::MaxCompletionTokens(768),
            reasoning_param: crate::privacy::ReasoningParam::None,
            polza: None,
            use_json_schema: true,
            goals: &[crate::Goal::Analyze],
            signals: Default::default(),
        };
        let payload = build_plan_payload(opts, &req).unwrap();
        let text = payload.text();
        assert!(text.is_ascii());
        assert!(!text.contains("2026"));
        assert!(!text.contains("Ромашка"));

        let bundle = SafeEvidenceBundle {
            domain: Some(Operation::Debt),
            placeholders: vec![
                PlaceholderSpec {
                    token: "{{F0}}".into(),
                    role: EvidenceRole::ExpectedRepayment,
                    trend: EvidenceTrend::Positive,
                },
                PlaceholderSpec {
                    token: "{{F1}}".into(),
                    role: EvidenceRole::RepaymentSharePct,
                    trend: EvidenceTrend::ModerateConcentration,
                },
            ],
            data_gaps: vec![DataGapKind::MissingPurchasePrices],
            wants_explanation: true,
            wants_recommendation: true,
            wants_risks: true,
            wants_no_table: false,
            is_partial: false,
            allowed_literals: vec!["100".into()],
        };
        let synth_payload = build_synthesis_payload(opts, &bundle).unwrap();
        assert!(
            synth_payload
                .text()
                .contains("{{F0}}:ExpectedRepayment:Positive")
        );

        let mut values = LocalPlaceholderValues::default();
        values.0.insert("{{F0}}".into(), "350 000,00 ₽".into());
        values.0.insert("{{F1}}".into(), "28,40 %".into());
        let ok_json = mock_synthesis_response(&bundle);
        let bound = validate_and_bind_synthesis(&ok_json, &bundle, &values).unwrap();
        assert!(bound.analysis_has_token);
        let mut qualitative: serde_json::Value = serde_json::from_str(&ok_json).unwrap();
        qualitative["analysis"] = "Оценка зависит от своевременности оплаты.".into();
        let bound_text =
            validate_and_bind_synthesis(&qualitative.to_string(), &bundle, &values).unwrap();
        assert!(!bound_text.analysis_has_token && !bound_text.referenced_tokens.is_empty());
        assert!(bound.headline.contains("350 000,00 ₽"));
        assert!(bound.headline.contains("28,40 %"));

        // Reject hallucinated numbers or currencies
        let hallucinated = ok_json.replace("{{F0}}", "999999 ₽");
        assert!(validate_and_bind_synthesis(&hallucinated, &bundle, &values).is_err());

        // Reject unknown placeholder
        let bad_tok = ok_json.replace("{{F1}}", "{{SECRET_0}}");
        assert!(validate_and_bind_synthesis(&bad_tok, &bundle, &values).is_err());

        let mut bad = bundle.clone();
        bad.domain = None;
        assert!(build_synthesis_payload(opts, &bad).is_err());
        bad = bundle.clone();
        bad.placeholders[0].token = "{{PrivateCanary}}".into();
        assert!(build_synthesis_payload(opts, &bad).is_err());
        for fake in ["7", "７", "{F0}"] {
            let raw = ok_json.replace("{{F0}}", fake);
            assert!(validate_and_bind_synthesis(&raw, &bundle, &values).is_err());
        }
    }
}

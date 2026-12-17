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
    pub has_alternative_scenarios: bool,
    pub has_unit_ratio: bool,
    pub has_cost_price_audit: bool,
    pub has_dialogue_context: bool,
    pub asks_cost: bool,
    pub asks_efficiency: bool,
    pub asks_financial_result: bool,
    pub asks_divergence: bool,
    pub wants_explanation: bool,
    pub wants_recommendation: bool,
    pub wants_risks: bool,
    pub wants_compact: bool,
    pub wants_no_table: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DagSource {
    pub id: String,
    pub metric: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum DagStepKind {
    Select,
    ComparePeriods,
    ComputeCostBreakdown,
    ComputeMarginEfficiency,
    DetectDivergence,
    JoinOrdersDebt,
    AuditPurchasePrices,
    CounterfactualScenario,
    EvaluateRisks,
    FormulateRecommendations,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DagStep {
    pub id: String,
    pub kind: DagStepKind,
    pub inputs: Vec<String>,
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
    pub sources: Vec<DagSource>,
    pub steps: Vec<DagStep>,
    pub ordered_ops: Vec<Operation>,
    pub focus: AnalyticalFocus,
    pub table_preference: TablePreference,
    pub extra_checks: Vec<RecommendedCheck>,
    pub join_customer_orders_debt: bool,
    pub include_cost_breakdown: bool,
    pub include_cost_audit: bool,
    pub include_counterfactual: bool,
    pub requests_efficiency_analysis: bool,
    pub requests_divergence: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceRole {
    PeriodTarget,
    PeriodReference,
    ReferenceRevenue,
    ReferenceCost,
    ReferenceProfit,
    ReferenceMarginPct,
    Revenue,
    Cost,
    Profit,
    MarginPct,
    CostPerUnit,
    CostRatioPct,
    BaselineRevenue,
    BaselineCost,
    BaselineProfit,
    BaselineMarginPct,
    ProjectedCost,
    ProjectedProfit,
    ProjectedRevenue,
    ProjectedMarginPct,
    ProfitDelta,
    AltProjectedRevenue,
    AltProjectedCost,
    AltProjectedProfit,
    AltProjectedMarginPct,
    AltProfitDelta,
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
    pub wants_efficiency: bool,
    pub wants_divergence: bool,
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

pub const MINIMAL_VALID_DAG_EXAMPLE: &str = r#"{"sources":[{"id":"s0","metric":"Revenue"}],"steps":[{"id":"n0","kind":"Select","inputs":["s0"]}],"focus":"FinancialPerformance","table_preference":"Compact","extra_checks":[]}"#;

const PLAN_SYS: &str = concat!(
    "You are the PrivacyGate analytical DAG planner. Never output free text, SQL, entity names, dates, or corporate business numbers (amounts, counts, or rates). ",
    "Output ONE valid double-quoted JSON object with EXACT typed fields: ",
    "sources (non-empty array of objects {id:string, metric:string}), ",
    "steps (non-empty acyclic topological array of objects {id:string, kind:string, inputs:array of strings}), ",
    "focus (string), table_preference (string), extra_checks (array of strings, max 4). ",
    "ID format: 1 to 16 ASCII letters, digits, or underscore (e.g. s0, s1, n0). ",
    "Cover every candidate. Use CounterfactualScenario when cf=true. For Revenue with Debt use Select with both source IDs, never invent Orders. Use only permitted metrics. ",
    "Valid step kind: Select, ComparePeriods, ComputeCostBreakdown, ComputeMarginEfficiency, DetectDivergence, JoinOrdersDebt (only if Orders and Debt both in sources), AuditPurchasePrices, CounterfactualScenario, EvaluateRisks, FormulateRecommendations. ",
    "Valid focus: FinancialPerformance, CreditRisk, CostStructure, InventoryRisk, ComparativeDynamics, DialogueDrilldown. ",
    "Valid table_preference: Compact, Detailed, SummaryOnly, TransposedComparison. ",
    "Valid extra_checks: CheckZeroCostPrices, CheckMissingCostPrices, CheckCancelledOrders, CheckPopulationDenominator, CheckPaymentAdvances, CheckStockCoverage. ",
    "Minimal valid structure (emit standard double quotes): {'sources':[{'id':'s0','metric':'Revenue'}],'steps':[{'id':'n0','kind':'Select','inputs':['s0']}],'focus':'FinancialPerformance','table_preference':'Compact','extra_checks':[]}"
);

const SYNTH_SYS: &str = "ALL prose in every value MUST be Russian in Cyrillic. Latin letters only in JSON keys and supplied tokens. For each token:role:trend entry copy ONLY the token through its closing braces, e.g. {{F0}}. Never echo role, trend or colon suffixes. Output ONE JSON object with EXACT keys: headline (string), facts (array of 1 to 6 strings), analysis (string), hypotheses (array of 0 to 4 strings), recommendations (array of 0 to 4 strings), data_gaps (array of 0 to 4 strings). No extra keys, nulls or nested objects. In analysis explain business implications using supplied tokens verbatim. Cite EACH supplied BaselineProfit, ProjectedProfit and AltProjectedProfit token. Label alternatives in words only. If div=true explain how costs can outpace revenue. If risk=true explicitly discuss risk in analysis or hypotheses. If rec=true include a concrete recommendation. Tokens already include units. No digits outside tokens, formulas, currency or percent signs, dates, names or IDs. Do not invent causes or gaps. Use only supplied tokens in facts.";

pub fn op_dag_name(op: Operation) -> Option<&'static str> {
    Some(match op {
        Operation::Revenue => "Revenue",
        Operation::Profit => "Profit",
        Operation::Margin => "Margin",
        Operation::Average => "Average",
        Operation::Trend => "Trend",
        Operation::Markup => "Markup",
        Operation::Sales => "Sales",
        Operation::Orders => "Orders",
        Operation::Debt => "Debt",
        Operation::Stock => "Stock",
        Operation::Shortage => "Shortage",
        Operation::Largest => "Largest",
        Operation::Messages => "Messages",
        Operation::Invoice => "Invoice",
        _ => return None,
    })
}

fn dag_name_to_op(name: &str) -> Option<Operation> {
    Some(match name {
        "Revenue" => Operation::Revenue,
        "Profit" => Operation::Profit,
        "Margin" => Operation::Margin,
        "Average" => Operation::Average,
        "Trend" => Operation::Trend,
        "Markup" => Operation::Markup,
        "Sales" => Operation::Sales,
        "Orders" => Operation::Orders,
        "Debt" => Operation::Debt,
        "Stock" => Operation::Stock,
        "Shortage" => Operation::Shortage,
        "Largest" => Operation::Largest,
        "Messages" => Operation::Messages,
        "Invoice" => Operation::Invoice,
        _ => return None,
    })
}

fn valid_dag_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 16 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn strip_json_fences(raw: &str) -> &str {
    let trimmed = raw.trim();
    let Some(rest) = trimmed.strip_prefix("```") else {
        return trimmed;
    };
    let Some(nl) = rest.find('\n') else {
        return trimmed;
    };
    let inner = rest[nl + 1..].trim();
    inner.strip_suffix("```").map(str::trim).unwrap_or(trimmed)
}

impl SafeSemanticRequest {
    pub fn permitted_ops(&self) -> Vec<Operation> {
        let mut out = Vec::new();
        for &op in &self.candidates {
            if op_dag_name(op).is_some() && !out.contains(&op) {
                out.push(op);
            }
        }
        let pure_commercial = !out.is_empty()
            && out.iter().all(|op| {
                matches!(
                    op,
                    Operation::Revenue
                        | Operation::Profit
                        | Operation::Margin
                        | Operation::Average
                        | Operation::Markup
                        | Operation::Sales
                        | Operation::Trend
                )
            });
        if pure_commercial {
            for companion in [
                Operation::Revenue,
                Operation::Profit,
                Operation::Margin,
                Operation::Average,
                Operation::Markup,
            ] {
                if !out.contains(&companion) {
                    out.push(companion);
                }
            }
        }
        out
    }

    pub(crate) fn context_ascii(&self) -> String {
        let mut s = String::with_capacity(640);
        let _ = write!(
            s,
            "period={:?};group={:?};filters={};limit={};scen={};cf={};alt={};ratio={};audit={};cost={};eff={};fin={};div={};ctx={};explain={};rec={};risk={};compact={};notable={};candidates=",
            self.period_relation,
            self.grouping,
            self.independent_filters,
            self.has_limit,
            self.has_repayment_scenario || self.has_cost_counterfactual,
            self.has_cost_counterfactual,
            self.has_alternative_scenarios,
            self.has_unit_ratio,
            self.has_cost_price_audit,
            self.asks_cost,
            self.asks_efficiency,
            self.asks_financial_result,
            self.asks_divergence,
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
            let _ = write!(
                s,
                "{}:{}",
                op_dag_name(op).unwrap_or("Unknown"),
                tool_label(op)
            );
        }
        s.push_str(";permitted=");
        for (i, op) in self.permitted_ops().into_iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            if let Some(name) = op_dag_name(op) {
                s.push_str(name);
            }
        }
        s.push(';');
        s
    }

    fn schema_end(&self) -> String {
        let permitted_names: Vec<&str> = self
            .permitted_ops()
            .into_iter()
            .filter_map(op_dag_name)
            .collect();
        let mut kinds = vec![
            "Select",
            "ComparePeriods",
            "ComputeCostBreakdown",
            "ComputeMarginEfficiency",
            "DetectDivergence",
            "AuditPurchasePrices",
            "CounterfactualScenario",
            "EvaluateRisks",
            "FormulateRecommendations",
        ];
        if permitted_names.contains(&"Orders") && permitted_names.contains(&"Debt") {
            kinds.push("JoinOrdersDebt");
        }
        serde_json::json!({
            "type": "object",
            "properties": {
                "sources": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": permitted_names.len().clamp(1, 8),
                    "items": {
                        "type": "object",
                        "properties": {
                            "id": {"type": "string"},
                            "metric": {"type": "string", "enum": permitted_names}
                        },
                        "required": ["id", "metric"],
                        "additionalProperties": false
                    }
                },
                "steps": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": 10,
                    "items": {
                        "type": "object",
                        "properties": {
                            "id": {"type": "string"},
                            "kind": {"type": "string", "enum": kinds},
                            "inputs": {
                                "type": "array",
                                "items": {"type": "string"},
                                "minItems": 1,
                                "maxItems": 6
                            }
                        },
                        "required": ["id", "kind", "inputs"],
                        "additionalProperties": false
                    }
                },
                "focus": {"type": "string", "enum": ["FinancialPerformance", "CreditRisk", "CostStructure", "InventoryRisk", "ComparativeDynamics", "DialogueDrilldown"]},
                "table_preference": {"type": "string", "enum": ["Compact", "Detailed", "SummaryOnly", "TransposedComparison"]},
                "extra_checks": {
                    "type": "array",
                    "items": {"type": "string", "enum": ["CheckZeroCostPrices", "CheckMissingCostPrices", "CheckCancelledOrders", "CheckPopulationDenominator", "CheckPaymentAdvances", "CheckStockCoverage"]},
                    "maxItems": 4
                }
            },
            "required": ["sources", "steps", "focus", "table_preference", "extra_checks"],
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
            "domain={};partial={};explain={};rec={};risk={};eff={};div={};notable={};gaps=",
            domain.split_ascii_whitespace().next().unwrap(),
            self.is_partial,
            self.wants_explanation,
            self.wants_recommendation,
            self.wants_risks,
            self.wants_efficiency,
            self.wants_divergence,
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
        sources: Vec<DagSource>,
        steps: Vec<DagStep>,
        focus: AnalyticalFocus,
        table_preference: TablePreference,
        extra_checks: Vec<RecommendedCheck>,
    }
    let trimmed = strip_json_fences(raw_json);
    if trimmed.is_empty() {
        bail!("INVALID_JSON: empty cloud plan");
    }
    ensure!(
        trimmed.starts_with('{'),
        "INVALID_JSON: expected JSON object"
    );
    let wire: WirePlan = serde_json::from_str(trimmed).map_err(|e| {
        if e.is_eof() {
            anyhow!("TRUNCATED: incomplete JSON cloud plan")
        } else if e.is_syntax() {
            anyhow!("INVALID_JSON: malformed JSON cloud plan")
        } else {
            anyhow!("SCHEMA_MISMATCH: invalid cloud plan")
        }
    })?;
    ensure!(
        !wire.sources.is_empty() && wire.sources.len() <= 8,
        "SCHEMA_MISMATCH: invalid DAG sources count"
    );
    ensure!(
        !wire.steps.is_empty() && wire.steps.len() <= 10,
        "SCHEMA_MISMATCH: invalid DAG steps count"
    );
    ensure!(
        wire.extra_checks.len() <= 4,
        "SCHEMA_MISMATCH: too many checks"
    );

    let permitted = req.permitted_ops();
    let mut defined_ids = BTreeSet::new();
    let mut ordered_ops = Vec::with_capacity(wire.sources.len());
    for src in &wire.sources {
        ensure!(
            valid_dag_id(&src.id),
            "SCHEMA_MISMATCH: invalid DAG source id"
        );
        ensure!(
            defined_ids.insert(src.id.clone()),
            "INVALID_GRAPH: duplicate DAG node id"
        );
        let op = dag_name_to_op(&src.metric)
            .ok_or_else(|| anyhow!("UNSUPPORTED_OPERATION: unsupported DAG metric"))?;
        ensure!(
            permitted.contains(&op),
            "UNSUPPORTED_OPERATION: DAG metric outside permitted domain"
        );
        ensure!(
            !ordered_ops.contains(&op),
            "INVALID_GRAPH: duplicate DAG metric source"
        );
        ordered_ops.push(op);
    }
    for cand in &req.candidates {
        ensure!(
            ordered_ops.contains(cand),
            "UNSUPPORTED_OPERATION: DAG omitted requested metric"
        );
    }

    let has_orders_and_debt =
        ordered_ops.contains(&Operation::Orders) && ordered_ops.contains(&Operation::Debt);
    let has_commercial_base = ordered_ops.iter().any(|op| {
        matches!(
            op,
            Operation::Revenue | Operation::Profit | Operation::Margin
        )
    });
    let mut join_customer_orders_debt = false;
    let mut include_cost_breakdown = false;
    let mut include_cost_audit = false;
    let mut include_counterfactual = false;
    let mut requests_efficiency_analysis = false;
    let mut requests_divergence = false;

    for step in &wire.steps {
        ensure!(
            valid_dag_id(&step.id),
            "SCHEMA_MISMATCH: invalid DAG step id"
        );
        ensure!(
            !defined_ids.contains(&step.id),
            "INVALID_GRAPH: duplicate or cyclic DAG node id"
        );
        ensure!(
            !step.inputs.is_empty() && step.inputs.len() <= 6,
            "SCHEMA_MISMATCH: invalid DAG step inputs"
        );
        for inp in &step.inputs {
            ensure!(
                defined_ids.contains(inp),
                "INVALID_GRAPH: DAG step input not previously defined"
            );
        }
        match step.kind {
            DagStepKind::JoinOrdersDebt => {
                ensure!(
                    has_orders_and_debt,
                    "UNSUPPORTED_OPERATION: JoinOrdersDebt requires Orders and Debt"
                );
                join_customer_orders_debt = true;
            }
            DagStepKind::ComparePeriods => {
                ensure!(
                    !matches!(
                        req.period_relation,
                        PeriodRelation::Unspecified | PeriodRelation::OpenBalanceAsOf
                    ),
                    "UNSUPPORTED_OPERATION: ComparePeriods requires period scope"
                );
            }
            DagStepKind::CounterfactualScenario => {
                ensure!(
                    has_commercial_base
                        && (req.has_cost_counterfactual
                            || matches!(
                                req.period_relation,
                                PeriodRelation::TwoPeriodsCompare
                                    | PeriodRelation::CounterfactualTwoPeriod
                                    | PeriodRelation::SequentialShift
                            )),
                    "UNSUPPORTED_OPERATION: CounterfactualScenario requires comparable period base or rate scenario"
                );
                include_counterfactual = true;
            }
            DagStepKind::ComputeCostBreakdown => include_cost_breakdown = true,
            DagStepKind::AuditPurchasePrices => include_cost_audit = true,
            DagStepKind::ComputeMarginEfficiency => requests_efficiency_analysis = true,
            DagStepKind::DetectDivergence => requests_divergence = true,
            DagStepKind::Select
            | DagStepKind::EvaluateRisks
            | DagStepKind::FormulateRecommendations => {}
        }
        defined_ids.insert(step.id.clone());
    }

    ensure!(
        !req.has_cost_counterfactual || include_counterfactual,
        "INVALID_GRAPH: missing counterfactual step"
    );
    Ok(ValidatedCloudPlan {
        sources: wire.sources,
        steps: wire.steps,
        ordered_ops,
        focus: wire.focus,
        table_preference: wire.table_preference,
        extra_checks: wire.extra_checks,
        join_customer_orders_debt,
        include_cost_breakdown: include_cost_breakdown || req.asks_cost || req.asks_divergence,
        include_cost_audit: include_cost_audit || req.has_cost_price_audit,
        include_counterfactual,
        requests_efficiency_analysis: requests_efficiency_analysis || req.asks_efficiency,
        requests_divergence: requests_divergence || req.asks_divergence,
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
    let trimmed = strip_json_fences(raw_json);
    if trimmed.is_empty() {
        bail!("INVALID_JSON: empty synthesis");
    }
    if !trimmed.starts_with('{') {
        if serde_json::from_str::<serde_json::Value>(trimmed).is_ok() {
            bail!("SYNTH_STRUCTURE: expected JSON object");
        }
        bail!("INVALID_JSON: invalid synthesis");
    }
    let wire: WireSynth = serde_json::from_str(trimmed).map_err(|e| {
        if e.is_eof() {
            anyhow!("TRUNCATED: incomplete JSON synthesis")
        } else if e.is_syntax() {
            anyhow!("INVALID_JSON: malformed JSON synthesis")
        } else {
            let reason = e.to_string();
            if reason.starts_with("invalid type") {
                anyhow!("SYNTH_TYPE: invalid field type")
            } else {
                anyhow!("SYNTH_STRUCTURE: unexpected, missing or duplicate field")
            }
        }
    })?;
    ensure!(
        !wire.headline.trim().is_empty()
            && !wire.analysis.trim().is_empty()
            && (1..=6).contains(&wire.facts.len())
            && wire.facts.iter().all(|f| !f.trim().is_empty())
            && wire.hypotheses.len() <= 4
            && wire.recommendations.len() <= 4
            && wire.data_gaps.len() <= 4,
        "SYNTH_SEMANTIC: empty content or list outside bounds"
    );

    let valid_tokens: BTreeSet<&str> = bundle
        .placeholders
        .iter()
        .map(|p| p.token.as_str())
        .collect();
    let allowed_lits: BTreeSet<&str> = bundle.allowed_literals.iter().map(String::as_str).collect();
    let mut used = BTreeSet::new();

    let mut check_and_bind = |text: &str| -> Result<String> {
        ensure!(text.len() <= 1600, "SYNTH_SEMANTIC: text exceeds bound");
        ensure!(
            !text.contains("http://")
                && !text.contains("https://")
                && !text.to_ascii_uppercase().contains("SELECT ")
                && !text.to_ascii_uppercase().contains("UNION "),
            "SYNTH_SEMANTIC: unsafe content"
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
                .ok_or_else(|| anyhow!("SYNTH_PLACEHOLDER: unclosed token"))?;
            let token = &rest[..close + 2];
            ensure!(
                valid_tokens.contains(token),
                "SYNTH_PLACEHOLDER: unauthorized token"
            );
            used.insert(token.to_owned());
            local_used.insert(token.to_owned());
            stripped.push(' ');
            cursor = abs_open + close + 2;
            ensure!(
                !text[cursor..]
                    .trim_start()
                    .strip_prefix(':')
                    .is_some_and(|tail| tail
                        .trim_start()
                        .starts_with(|c: char| c.is_ascii_alphabetic())),
                "SYNTH_PLACEHOLDER: metadata after token"
            );
        }
        stripped.push_str(&text[cursor..]);
        ensure!(
            !stripped.contains(['{', '}']),
            "SYNTH_PLACEHOLDER: stray token"
        );

        // Block hallucinated numbers, currencies or percentages outside placeholders.
        ensure!(
            stripped
                .chars()
                .filter(|c| c.is_alphabetic())
                .all(|c| matches!(c, 'А'..='я' | 'Ё' | 'ё')),
            "SYNTH_SEMANTIC: non-Russian prose"
        );
        if stripped.contains(['₽', '$', '€', '%']) {
            bail!("SYNTH_SEMANTIC: unverified currency or percent");
        }
        ensure!(
            !stripped.chars().any(|c| !c.is_ascii() && c.is_numeric()),
            "SYNTH_SEMANTIC: unverified numeric symbol"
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
                    bail!("SYNTH_SEMANTIC: unverified numeric figure");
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
                .ok_or_else(|| anyhow!("SYNTH_PLACEHOLDER: missing local binding"))?;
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
        "SYNTH_PLACEHOLDER: no verified placeholders"
    );
    ensure!(
        !bundle.wants_recommendation || !recommendations.is_empty(),
        "SYNTH_SEMANTIC: recommendation omitted"
    );
    ensure!(
        !bundle.wants_risks
            || std::iter::once(&analysis)
                .chain(&hypotheses)
                .any(|s| s.to_lowercase().contains("риск")),
        "SYNTH_SEMANTIC: risk omitted"
    );
    ensure!(
        !bundle.wants_explanation
            || wire.analysis.chars().filter(|c| c.is_alphabetic()).count() >= 12,
        "SYNTH_SEMANTIC: explanation omitted"
    );
    if bundle
        .placeholders
        .iter()
        .any(|p| p.role == EvidenceRole::BaselineProfit)
    {
        for p in &bundle.placeholders {
            if matches!(
                p.role,
                EvidenceRole::BaselineProfit
                    | EvidenceRole::ProjectedProfit
                    | EvidenceRole::AltProjectedProfit
            ) {
                ensure!(
                    used.contains(&p.token),
                    "SYNTH_PLACEHOLDER: missing scenario evidence"
                );
            }
        }
    }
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
    let mut ops = req.candidates.clone();
    if !req.has_cost_counterfactual
        && (req.asks_efficiency || req.asks_financial_result || req.asks_divergence)
        && req.permitted_ops().contains(&Operation::Profit)
    {
        for companion in [Operation::Revenue, Operation::Profit, Operation::Margin] {
            if req.permitted_ops().contains(&companion) && !ops.contains(&companion) {
                ops.push(companion);
            }
        }
    }
    let sources: Vec<DagSource> = ops
        .iter()
        .enumerate()
        .filter_map(|(i, &op)| {
            op_dag_name(op).map(|m| DagSource {
                id: format!("s{i}"),
                metric: m.to_owned(),
            })
        })
        .collect();
    let source_ids: Vec<String> = sources.iter().map(|s| s.id.clone()).collect();
    let mut steps = vec![DagStep {
        id: "n0".into(),
        kind: DagStepKind::Select,
        inputs: source_ids.clone(),
    }];
    let mut last_id = "n0".to_owned();
    let mut push_step = |kind: DagStepKind, custom_inputs: Option<Vec<String>>| {
        let id = format!("n{}", steps.len());
        let inputs = custom_inputs.unwrap_or_else(|| vec![last_id.clone()]);
        last_id = id.clone();
        steps.push(DagStep { id, kind, inputs });
    };
    if matches!(
        req.period_relation,
        PeriodRelation::TwoPeriodsCompare
            | PeriodRelation::SequentialShift
            | PeriodRelation::CounterfactualTwoPeriod
    ) {
        push_step(DagStepKind::ComparePeriods, None);
    }
    if req.asks_cost || req.asks_divergence || req.has_cost_price_audit || req.has_unit_ratio {
        push_step(DagStepKind::ComputeCostBreakdown, None);
    }
    if req.asks_efficiency || ops.contains(&Operation::Margin) {
        push_step(DagStepKind::ComputeMarginEfficiency, None);
    }
    if req.asks_divergence {
        push_step(DagStepKind::DetectDivergence, None);
    }
    if ops.contains(&Operation::Orders) && ops.contains(&Operation::Debt) {
        push_step(DagStepKind::JoinOrdersDebt, Some(source_ids));
    }
    if req.has_cost_price_audit {
        push_step(DagStepKind::AuditPurchasePrices, None);
    }
    if req.has_cost_counterfactual {
        push_step(DagStepKind::CounterfactualScenario, None);
    }
    if req.wants_risks {
        push_step(DagStepKind::EvaluateRisks, None);
    }
    if req.wants_recommendation {
        push_step(DagStepKind::FormulateRecommendations, None);
    }
    let focus = if ops.contains(&Operation::Debt) {
        "CreditRisk"
    } else if req.has_cost_counterfactual || req.has_unit_ratio || req.has_cost_price_audit {
        "CostStructure"
    } else if ops.contains(&Operation::Stock) || ops.contains(&Operation::Shortage) {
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
    } else if matches!(req.period_relation, PeriodRelation::TwoPeriodsCompare) && ops.len() > 1 {
        "TransposedComparison"
    } else if req.wants_compact || ops.contains(&Operation::Debt) {
        "Compact"
    } else {
        "Detailed"
    };
    serde_json::json!({
        "sources": sources,
        "steps": steps,
        "focus": focus,
        "table_preference": table_preference,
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
        .map(|p| format!("Подтверждён показатель: {}.", p.token))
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
    let hypotheses = vec![if bundle.wants_risks {
        format!(
            "Риск: без проверки сроков и полноты документов показатель {primary} может дать неверную оценку ситуации."
        )
    } else if only_audit_counts {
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
            DataGapKind::MissingPurchasePrices => "Обнаружены строки без заполненной закупочной цены.".into(),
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
            has_alternative_scenarios: false,
            has_unit_ratio: false,
            has_cost_price_audit: false,
            has_dialogue_context: false,
            asks_cost: false,
            asks_efficiency: false,
            asks_financial_result: false,
            asks_divergence: false,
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
        assert!(text.contains("sources"));
        assert!(text.contains("steps"));
        assert!(!text.contains("2026"));
        assert!(!text.contains("Ромашка"));

        // Verify JSON-object mode (without json_schema) carries explicit DAG keys & enums
        let mut json_obj_opts = opts;
        json_obj_opts.use_json_schema = false;
        let obj_payload = build_plan_payload(json_obj_opts, &req).unwrap();
        assert!(obj_payload.text().contains("ComputeMarginEfficiency"));
        assert!(obj_payload.text().contains("ComparePeriods"));

        // Verify markdown-fenced valid JSON DAG passes, while cyclic/invalid metric/unknown field fails
        let fenced_dag = format!("```json\n{}\n```", mock_plan_response(&req));
        let validated_dag = validate_cloud_plan(&fenced_dag, &req).unwrap();
        assert!(validated_dag.join_customer_orders_debt);

        let cyclic_dag = serde_json::json!({
            "sources": [{"id": "s0", "metric": "Orders"}, {"id": "s1", "metric": "Debt"}],
            "steps": [{"id": "n0", "kind": "Select", "inputs": ["n0"]}],
            "focus": "CreditRisk",
            "table_preference": "Compact",
            "extra_checks": []
        })
        .to_string();
        assert!(validate_cloud_plan(&cyclic_dag, &req).is_err());

        let scope_escape = serde_json::json!({
            "sources": [{"id": "s0", "metric": "Orders"}, {"id": "s1", "metric": "Debt"}, {"id": "s2", "metric": "Contacts"}],
            "steps": [{"id": "n0", "kind": "Select", "inputs": ["s0", "s1", "s2"]}],
            "focus": "CreditRisk",
            "table_preference": "Compact",
            "extra_checks": []
        })
        .to_string();
        assert!(validate_cloud_plan(&scope_escape, &req).is_err());

        // Minimal example from PLAN_SYS must pass real validator on single-metric Revenue request
        let min_req = SafeSemanticRequest {
            candidates: vec![Operation::Revenue],
            period_relation: PeriodRelation::SinglePeriod,
            grouping: SafeGrouping::Period,
            independent_filters: 0,
            has_limit: false,
            has_repayment_scenario: false,
            has_cost_counterfactual: false,
            has_alternative_scenarios: false,
            has_unit_ratio: false,
            has_cost_price_audit: false,
            has_dialogue_context: false,
            asks_cost: false,
            asks_efficiency: false,
            asks_financial_result: false,
            asks_divergence: false,
            wants_explanation: false,
            wants_recommendation: false,
            wants_risks: false,
            wants_compact: false,
            wants_no_table: false,
        };
        assert!(validate_cloud_plan(MINIMAL_VALID_DAG_EXAMPLE, &min_req).is_ok());
        let mut linked = min_req.clone();
        linked.grouping = SafeGrouping::Customer;
        linked.candidates.push(Operation::Debt);
        assert_eq!(linked.permitted_ops(), linked.candidates);
        assert!(!linked.schema_end().contains("JoinOrdersDebt"));
        let linked_plan = mock_plan_response(&linked);
        assert!(validate_cloud_plan(&linked_plan, &linked).is_ok());
        assert!(
            validate_cloud_plan(&linked_plan.replace("Select", "JoinOrdersDebt"), &linked).is_err()
        );
        assert!(
            validate_cloud_plan(&linked_plan.replace("\"Debt\"", "\"Orders\""), &linked).is_err()
        );
        assert!(validate_cloud_plan(&linked_plan, &min_req).is_err());
        let mut scenario = min_req.clone();
        scenario.has_cost_counterfactual = true;
        assert!(validate_cloud_plan(MINIMAL_VALID_DAG_EXAMPLE, &scenario).is_err());
        assert_eq!(
            crate::safe_rejection_code(
                &validate_cloud_plan("{\"sources\":[{\"id\":\"s0\"", &min_req).unwrap_err()
            ),
            "TRUNCATED"
        );
        assert_eq!(
            crate::safe_rejection_code(&validate_cloud_plan("{bad json", &min_req).unwrap_err()),
            "INVALID_JSON"
        );
        assert_eq!(
            crate::safe_rejection_code(
                &validate_cloud_plan(r#"{"ordered_indices":[0]}"#, &min_req).unwrap_err()
            ),
            "SCHEMA_MISMATCH"
        );
        assert_eq!(
            crate::safe_rejection_code(&validate_cloud_plan(&cyclic_dag, &req).unwrap_err()),
            "INVALID_GRAPH"
        );
        assert_eq!(
            crate::safe_rejection_code(&validate_cloud_plan(&scope_escape, &req).unwrap_err()),
            "UNSUPPORTED_OPERATION"
        );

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
            wants_efficiency: false,
            wants_divergence: false,
            is_partial: false,
            allowed_literals: vec!["100".into()],
        };
        let synth_payload = build_synthesis_payload(opts, &bundle).unwrap();
        assert!(
            synth_payload
                .text()
                .contains("{{F0}}:ExpectedRepayment:Positive")
        );
        let obj_synth_payload = build_synthesis_payload(json_obj_opts, &bundle).unwrap();
        assert!(obj_synth_payload.text().contains("headline"));
        assert!(obj_synth_payload.text().contains("recommendations"));

        let mut values = LocalPlaceholderValues::default();
        values.0.insert("{{F0}}".into(), "350 000,00 ₽".into());
        values.0.insert("{{F1}}".into(), "28,40 %".into());
        let ok_json = mock_synthesis_response(&bundle);
        for invalid in [
            "Revenue increased {{F0}}",
            "Рост {{F0}}:Revenue:Growth",
            "Итог {{F0}}:Neutral",
        ] {
            let mut reply: serde_json::Value = serde_json::from_str(&ok_json).unwrap();
            reply["headline"] = invalid.into();
            assert!(
                validate_and_bind_synthesis(&reply.to_string(), &bundle, &values).is_err(),
                "D01"
            );
        }
        for (field, value, code) in [
            ("extra", serde_json::json!(true), "SYNTH_STRUCTURE"),
            ("facts", serde_json::json!("text"), "SYNTH_TYPE"),
            (
                "headline",
                serde_json::json!("{{F99}}"),
                "SYNTH_PLACEHOLDER",
            ),
            ("analysis", serde_json::json!("Рост 70%"), "SYNTH_SEMANTIC"),
            ("recommendations", serde_json::json!([]), "SYNTH_SEMANTIC"),
            ("hypotheses", serde_json::json!([]), "SYNTH_SEMANTIC"),
        ] {
            let mut invalid: serde_json::Value = serde_json::from_str(&ok_json).unwrap();
            invalid[field] = value;
            let error = validate_and_bind_synthesis(&invalid.to_string(), &bundle, &values)
                .err()
                .unwrap();
            assert_eq!(crate::safe_rejection_code(&error), code);
        }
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
        let mut alternatives = bundle.clone();
        alternatives.placeholders[0].role = EvidenceRole::BaselineProfit;
        alternatives.placeholders[1].role = EvidenceRole::AltProjectedProfit;
        let missing = ok_json.replace("{{F1}}", "{{F0}}");
        assert!(validate_and_bind_synthesis(&missing, &alternatives, &values).is_err());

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

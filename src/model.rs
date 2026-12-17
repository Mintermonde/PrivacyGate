use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub question: String,
}

#[derive(Default, Serialize, Deserialize, ToSchema)]
pub struct Grid {
    pub columns: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub column_units: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub detail_columns: Vec<usize>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_table: bool,
    pub rows: Vec<Vec<String>>,
}

#[derive(Default, Serialize, Deserialize, ToSchema)]
pub struct Trace {
    #[serde(default)]
    pub execution: String,
    #[serde(default)]
    pub validation: String,
    #[serde(default)]
    pub security: String,
    #[serde(default)]
    pub obligations: Vec<ObligationCheck>,
    #[serde(default)]
    pub coverage: String,
    pub categories: Vec<String>,
    pub intent: String,
    pub plan: Vec<String>,
    pub operations: Vec<String>,
    pub decision: String,
    pub audit_ids: Vec<String>,
    pub binding: String,
    #[serde(default)]
    pub focus: String,
    #[serde(default)]
    pub goals: Vec<String>,
    #[serde(default)]
    pub relation: String,
    #[serde(default)]
    pub unsupported: Vec<String>,
    #[serde(default)]
    pub failure_stage: Option<String>,
    #[serde(default)]
    pub http_status: Option<u16>,
    #[serde(default)]
    pub rejection_reason: Option<String>,
    #[serde(default)]
    pub fallback_used: bool,
    #[serde(default)]
    pub claims: Vec<BoundClaim>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct ObligationCheck {
    pub branch: usize,
    pub operation: String,
    pub requirement: String,
    pub satisfied: bool,
}

#[derive(Default, Serialize, Deserialize, ToSchema)]
pub struct Section {
    pub title: String,
    pub summary: String,
    pub grid: Grid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scenarios: Option<Grid>,
    pub metrics: Vec<Measure>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Measure {
    pub kind: String,
    pub value: String,
    pub unit: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct BoundClaim {
    pub fact: usize,
    pub predicate: String,
    pub metric: Option<usize>,
    pub statement: String,
}

#[derive(Serialize, Deserialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Clarify,
    Unsupported,
    Blocked,
    Partial,
}

#[derive(Default, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct LlmMetrics {
    pub costs_rub: Vec<f64>,
    pub provider: String,
    pub model: String,
    pub latency_ms: u64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    pub network_calls: u64,
    pub payload_verified: bool,
    pub source: String,
    pub fallback: bool,
    pub attempts: u64,
    pub responses: u64,
    pub validated: u64,
    pub failures: u64,
    pub plan_valid: bool,
    pub answer_valid: bool,
    pub mode_label: String,
    pub model_contribution: String,
}

// Only this projection crosses the authenticated local HTTP boundary.
#[derive(Serialize, Deserialize, ToSchema)]
pub struct LocalAnswer {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<Section>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed: Option<f64>,
    pub request_id: String,
    pub question: String,
    pub status: Status,
    pub answer: String,
    pub structured_data: Grid,
    pub local_sources: Vec<String>,
    pub warnings: Vec<String>,
    pub clarification_required: bool,
    pub privacy_summary: String,
    pub trace_id: String,
    pub trace: Trace,
    #[serde(default)]
    pub llm: LlmMetrics,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct AuditEntry {
    pub audit_id: String,
    pub request_id: String,
    pub timestamp: String,
    pub provider: String,
    pub destination: String,
    pub delivery_status: String,
    pub payload_sha256: String,
    pub request_body: serde_json::Value,
    #[serde(flatten)]
    pub extra: std::collections::BTreeMap<String, serde_json::Value>,
}

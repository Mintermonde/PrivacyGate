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
    pub rows: Vec<Vec<String>>,
}

#[derive(Default, Serialize, Deserialize, ToSchema)]
pub struct Trace {
    pub categories: Vec<String>,
    pub intent: String,
    pub plan: Vec<String>,
    pub operations: Vec<String>,
    pub decision: String,
    pub audit_ids: Vec<String>,
    pub binding: String,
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
pub struct LlmMetrics {
    pub provider: String,
    pub model: String,
    pub latency_ms: u64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    pub network_calls: u64,
    pub payload_verified: bool,
}

// Only this projection crosses the authenticated local HTTP boundary.
#[derive(Serialize, Deserialize, ToSchema)]
pub struct LocalAnswer {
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

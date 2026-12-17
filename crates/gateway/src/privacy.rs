use crate::{Claim, Focus, Goal, registry::ReasoningControl};
use anyhow::{Result, ensure};
use engine::Operation;
use std::fmt::Write;

#[derive(Clone, Copy)]
pub(super) enum Phase {
    Plan,
    Compose(Focus, [u8; 12]),
}

#[derive(Clone, Copy)]
pub(super) struct PayloadOptions<'a> {
    pub model: &'a str,
    pub reasoning_control: ReasoningControl,
    pub use_json_schema: bool,
    pub temperature_zero: bool,
    pub goals: &'a [Goal],
}

pub(super) fn valid_model_id(name: &str) -> bool {
    (1..=128).contains(&name.len())
        && name.bytes().any(|b| b.is_ascii_alphabetic())
        && !name.contains("..")
        && !name
            .as_bytes()
            .windows(10)
            .any(|s| s.iter().all(u8::is_ascii_digit))
        && !name.to_ascii_lowercase().ends_with("-cloud")
        && !name.to_ascii_lowercase().ends_with(":cloud")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'/' | b'-'))
}

// No serialization of engine objects, not even their Debug or serde names.
fn tool(op: Operation) -> &'static str {
    use Operation::*;
    match op {
        Revenue => "Revenue (realized sales)",
        Profit => "Profit (sales less linked costs)",
        Margin => "Margin (profit over sales)",
        Markup => "Markup (profit over costs)",
        Average => "Average (mean transaction)",
        Trend => "Trend (period comparison)",
        Orders => "Orders (order list)",
        Largest => "Largest (rank transactions)",
        Stock => "Stock (inventory balance)",
        Shortage => "Shortage (inventory deficit)",
        Sales => "Sales (sales breakdown)",
        Debt => "Debt (net unpaid balance)",
        Reconciliation => "Reconciliation (ledger comparison)",
        Reminder => "Reminder (payment follow-up draft)",
        Payroll => "Payroll (accruals)",
        Contacts => "Contacts (directory lookup)",
        Birthdays => "Birthdays (calendar lookup)",
        Duplicates => "Duplicates (possible matches)",
        Messages => "Messages (local event extraction)",
        Invoice => "Invoice (document details)",
    }
}

const START: &str = r#"{"model":""#;
const STORE_FALSE: &str = r#"","store":false"#;
const TEMP_ZERO: &str = r#","temperature":0"#;
const REASONING_NONE: &str = r#","reasoning_effort":"none""#;
const MAX_TOKENS: &str = r#","max_completion_tokens":960,"messages":[{"role":"system","content":""#;
const POLZA_FLASH: &str = r#","reasoning":{"effort":"minimal"},"provider":{"only":["google-vertex/global/flex"],"allow_fallbacks":false,"max_price":{"prompt":20,"completion":120,"request":0}},"max_tokens":256,"messages":[{"role":"system","content":""#;

fn limits(control: ReasoningControl) -> &'static str {
    if control == ReasoningControl::PolzaFlashMinimal {
        POLZA_FLASH
    } else {
        MAX_TOKENS
    }
}
const USER: &str = r#""},{"role":"user","content":""#;
const FORMAT_SCHEMA: &str = r#""}],"response_format":{"type":"json_schema","json_schema":{"name":"result","strict":true,"schema":"#;
const FORMAT_JSON_OBJECT: &str = r#""}],"response_format":{"type":"json_object"}}"#;

impl Phase {
    pub fn compose(focus: Focus) -> Self {
        let bytes = uuid::Uuid::new_v4().into_bytes();
        Self::Compose(focus, std::array::from_fn(|i| b'a' + bytes[i] % 26))
    }

    pub fn options(self, ops: &[Operation]) -> Vec<(String, usize, Claim)> {
        let Self::Compose(focus, nonce) = self else {
            return vec![];
        };
        let tag = std::str::from_utf8(&nonce).unwrap();
        let mut options = Vec::new();
        for (i, &op) in ops.iter().enumerate() {
            for claim in focus.allowed(op) {
                options.push((format!("{tag}{i}:{claim:?}"), i, claim));
            }
        }
        options
    }

    fn instructions(self) -> &'static str {
        match self {
            Self::Plan => {
                "Plan all local tools as JSON: order is an array of every zero-based index once, inputs before derived metrics and drafts. Choose focus: Evidence for breakdown and range or source verification; Highlights for extrema, key records and next steps. Use the goals and tool semantics."
            }
            Self::Compose(..) => {
                "Compose the answer as JSON. order is an array of every zero-based fact index once, most relevant first. For each fact_i choose ONE exact ref:predicate from its allowed enum. Peak and Low select extreme values, Range compares bounds, Breakdown cites components, First cites a record, Coverage counts rows, Sources cites evidence, Check recommends verification, DueDate and Proof request payment follow-up. Choose presentation (SummaryFirst, TableFirst or Steps) and relation (SingleSummary, CompareMetrics, OrderVsRealization, PeriodDynamics or Verification) from goals and semantics. No free text."
            }
        }
    }

    fn schema_and_end(self, ops: &[Operation]) -> String {
        let n = ops.len();
        match self {
            Self::Plan => serde_json::json!({
                "type": "object",
                "properties": {
                    "order": {"type": "array", "items": {"type": "integer", "minimum": 0, "maximum": n - 1}, "minItems": n, "maxItems": n},
                    "focus": {"type": "string", "enum": ["Evidence", "Highlights"]}
                },
                "required": ["order", "focus"],
                "additionalProperties": false
            })
            .to_string()
                + "}}}",
            Self::Compose(..) => {
                let options = self.options(ops);
                let mut props = serde_json::Map::new();
                props.insert(
                    "order".into(),
                    serde_json::json!({
                        "type": "array",
                        "items": {"type": "integer", "minimum": 0, "maximum": n - 1},
                        "minItems": n,
                        "maxItems": n
                    }),
                );
                let mut required = vec!["order".to_owned()];
                for i in 0..n {
                    let key = format!("fact_{i}");
                    let choices: Vec<_> = options
                        .iter()
                        .filter(|x| x.1 == i)
                        .map(|x| x.0.as_str())
                        .collect();
                    props.insert(key.clone(), serde_json::json!({"type": "string", "enum": choices}));
                    required.push(key);
                }
                props.insert(
                    "presentation".into(),
                    serde_json::json!({"type": "string", "enum": ["SummaryFirst", "TableFirst", "Steps"]}),
                );
                props.insert(
                    "relation".into(),
                    serde_json::json!({
                        "type": "string",
                        "enum": ["SingleSummary", "CompareMetrics", "OrderVsRealization", "PeriodDynamics", "Verification"]
                    }),
                );
                required.push("presentation".into());
                required.push("relation".into());
                serde_json::json!({
                    "type": "object",
                    "properties": props,
                    "required": required,
                    "additionalProperties": false
                })
                .to_string()
                    + "}}}"
            }
        }
    }

    fn context(self, goals: &[Goal], ops: &[Operation]) -> String {
        let mut text = if goals.len() == 1 {
            format!("goal={:?};", goals[0])
        } else {
            let goals_str = goals
                .iter()
                .map(|g| format!("{g:?}"))
                .collect::<Vec<_>>()
                .join(",");
            format!("goals={goals_str};")
        };
        if let Self::Compose(focus, ..) = self {
            write!(text, "focus={focus:?};").unwrap();
        }
        let options = self.options(ops);
        for (i, &op) in ops.iter().enumerate() {
            write!(text, "{i}:{}", tool(op)).unwrap();
            for (choice, _, _) in options.iter().filter(|x| x.1 == i) {
                write!(text, " {choice}").unwrap();
            }
            text.push(';');
        }
        text
    }
}

pub(super) struct ValidatedPayload(String);

fn encode(opts: PayloadOptions<'_>, phase: Phase, ops: &[Operation]) -> String {
    let mut body = String::with_capacity(512);
    body.push_str(START);
    body.push_str(opts.model);
    body.push_str(STORE_FALSE);
    if opts.temperature_zero {
        body.push_str(TEMP_ZERO);
    }
    if opts.reasoning_control == ReasoningControl::ReasoningEffortNone {
        body.push_str(REASONING_NONE);
    }
    body.push_str(limits(opts.reasoning_control));
    body.push_str(phase.instructions());
    body.push_str(USER);
    body.push_str(&phase.context(opts.goals, ops));
    if opts.use_json_schema {
        body.push_str(FORMAT_SCHEMA);
        body.push_str(&phase.schema_and_end(ops));
    } else {
        body.push_str(FORMAT_JSON_OBJECT);
    }
    body
}

impl ValidatedPayload {
    pub fn new(opts: PayloadOptions<'_>, phase: Phase, ops: &[Operation]) -> Result<Self> {
        ensure!(valid_model_id(opts.model), "model not allowed");
        ensure!((1..=20).contains(&ops.len()), "invalid operation count");
        ensure!(
            !opts.goals.is_empty() && opts.goals.len() <= 4,
            "invalid goal count"
        );
        ensure!(
            ops.iter().enumerate().all(|(i, op)| !ops[..i].contains(op)),
            "duplicate operation"
        );
        Self::check(encode(opts, phase, ops), opts, phase, ops)
    }

    // Exact byte grammar: reject even equivalent JSON, extra keys, escapes or whitespace.
    fn check(
        text: String,
        opts: PayloadOptions<'_>,
        phase: Phase,
        ops: &[Operation],
    ) -> Result<Self> {
        ensure!(valid_model_id(opts.model), "model not allowed");
        ensure!(
            text.len() <= 4096 && text.is_ascii() && !text.contains(['\\', '@', '+', '%']),
            "forbidden payload pattern"
        );
        let rest = text
            .strip_prefix(START)
            .and_then(|s| s.strip_prefix(opts.model))
            .and_then(|s| s.strip_prefix(STORE_FALSE))
            .and_then(|s| {
                if opts.temperature_zero {
                    s.strip_prefix(TEMP_ZERO)
                } else {
                    Some(s)
                }
            })
            .and_then(|s| {
                if opts.reasoning_control == ReasoningControl::ReasoningEffortNone {
                    s.strip_prefix(REASONING_NONE)
                } else {
                    Some(s)
                }
            })
            .and_then(|s| s.strip_prefix(limits(opts.reasoning_control)))
            .and_then(|s| s.strip_prefix(phase.instructions()))
            .and_then(|s| s.strip_prefix(USER))
            .ok_or_else(|| anyhow::anyhow!("invalid payload envelope"))?;
        let content = if opts.use_json_schema {
            rest.strip_suffix(&phase.schema_and_end(ops))
                .and_then(|s| s.strip_suffix(FORMAT_SCHEMA))
        } else {
            rest.strip_suffix(FORMAT_JSON_OBJECT)
        }
        .ok_or_else(|| anyhow::anyhow!("invalid payload envelope"))?;
        ensure!(
            !content.contains(['\\', '@', '+', '%', '/'])
                && !content
                    .as_bytes()
                    .windows(4)
                    .any(|s| s.iter().all(u8::is_ascii_digit)),
            "forbidden payload content"
        );
        ensure!(
            content == phase.context(opts.goals, ops),
            "invalid typed fact context"
        );
        Ok(Self(text))
    }

    pub fn text(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
#[path = "privacy_tests.rs"]
mod tests;

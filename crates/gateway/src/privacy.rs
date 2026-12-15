use crate::registry::ReasoningControl;
use anyhow::{Result, ensure};
use engine::Operation;
use std::fmt::Write;

#[derive(Clone, Copy)]
pub(super) enum Phase {
    Plan,
    Compose,
}

#[derive(Clone, Copy)]
pub(super) struct PayloadOptions<'a> {
    pub model: &'a str,
    pub reasoning_control: ReasoningControl,
    pub use_json_schema: bool,
    pub temperature_zero: bool,
    pub context_flags: &'a str,
}

pub(super) fn valid_model_id(name: &str) -> bool {
    (1..=128).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'/' | b'-'))
}

pub(super) fn valid_context_flags(flags: &str) -> bool {
    flags.len() <= 128
        && flags
            .bytes()
            .all(|b| b.is_ascii_lowercase() || matches!(b, b'=' | b';' | b'_' | b'0'..=b'9'))
        && !flags
            .as_bytes()
            .windows(4)
            .any(|s| s.iter().all(u8::is_ascii_digit))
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
const USER: &str = r#""},{"role":"user","content":""#;
const FORMAT_SCHEMA: &str = r#""}],"response_format":{"type":"json_schema","json_schema":{"name":"result","strict":true,"schema":"#;
const FORMAT_JSON_OBJECT: &str = r#""}],"response_format":{"type":"json_object"}}"#;

impl Phase {
    fn instructions(self) -> &'static str {
        match self {
            Self::Plan => {
                "Plan execution of all numbered local tools. Return every zero-based index once. Order inputs before derived metrics, lookups before comparisons, balances before drafts. Group related work."
            }
            Self::Compose => {
                "Design an answer from numbered local facts. Return every zero-based index once, most relevant first. Choose SummaryFirst for key metrics, TableFirst for lists and comparisons, Steps for workflows. Group related facts and put follow-up actions last. No values are available."
            }
        }
    }

    fn schema_and_end(self) -> &'static str {
        match self {
            Self::Plan => {
                r#"{"type":"object","properties":{"order":{"type":"array","items":{"type":"integer"}}},"required":["order"],"additionalProperties":false}}}}"#
            }
            Self::Compose => {
                r#"{"type":"object","properties":{"order":{"type":"array","items":{"type":"integer"}},"presentation":{"type":"string","enum":["SummaryFirst","TableFirst","Steps"]}},"required":["order","presentation"],"additionalProperties":false}}}}"#
            }
        }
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
    body.push_str(MAX_TOKENS);
    body.push_str(phase.instructions());
    body.push_str(USER);
    if !opts.context_flags.is_empty() {
        body.push_str("ctx:");
        body.push_str(opts.context_flags);
        body.push('|');
    }
    for (i, &op) in ops.iter().enumerate() {
        write!(body, "{i}:{};", tool(op)).unwrap();
    }
    if opts.use_json_schema {
        body.push_str(FORMAT_SCHEMA);
        body.push_str(phase.schema_and_end());
    } else {
        body.push_str(FORMAT_JSON_OBJECT);
    }
    body
}

impl ValidatedPayload {
    pub fn new(opts: PayloadOptions<'_>, phase: Phase, ops: &[Operation]) -> Result<Self> {
        ensure!(valid_model_id(opts.model), "model not allowed");
        ensure!(
            valid_context_flags(opts.context_flags),
            "invalid context flags"
        );
        ensure!((1..=20).contains(&ops.len()), "invalid operation count");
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
            .and_then(|s| s.strip_prefix(MAX_TOKENS))
            .and_then(|s| s.strip_prefix(phase.instructions()))
            .and_then(|s| s.strip_prefix(USER))
            .ok_or_else(|| anyhow::anyhow!("invalid payload envelope"))?;
        let content = if opts.use_json_schema {
            rest.strip_suffix(phase.schema_and_end())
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
        let ops_part = if opts.context_flags.is_empty() {
            content
        } else {
            content
                .strip_prefix("ctx:")
                .and_then(|s| s.strip_prefix(opts.context_flags))
                .and_then(|s| s.strip_prefix('|'))
                .ok_or_else(|| anyhow::anyhow!("invalid payload context"))?
        };
        let mut entries = ops_part.split(';');
        for (i, &op) in ops.iter().enumerate() {
            let entry = entries.next().and_then(|s| s.split_once(':'));
            ensure!(
                entry == Some((i.to_string().as_str(), tool(op))),
                "invalid payload entry"
            );
        }
        ensure!(
            entries.next() == Some("") && entries.next().is_none(),
            "invalid payload tail"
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

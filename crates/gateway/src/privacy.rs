use anyhow::{Result, bail, ensure};
use engine::Operation;
use std::fmt::Write;

#[derive(Clone, Copy)]
pub(super) enum Phase {
    Plan,
    Compose,
}

#[derive(Clone, Copy)]
pub(super) enum Model {
    Mini,
    Full,
    OmniMini,
}

impl Model {
    pub fn parse(name: &str) -> Result<Self> {
        match name {
            "gpt-4.1-mini" => Ok(Self::Mini),
            "gpt-4.1" => Ok(Self::Full),
            "gpt-4o-mini" => Ok(Self::OmniMini),
            _ => bail!("model not allowed"),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Mini => "gpt-4.1-mini",
            Self::Full => "gpt-4.1",
            Self::OmniMini => "gpt-4o-mini",
        }
    }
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
const SYSTEM: &str =
    r#"","store":false,"max_completion_tokens":960,"messages":[{"role":"system","content":""#;
const USER: &str = r#""},{"role":"user","content":""#;
const FORMAT: &str = r#""}],"response_format":{"type":"json_schema","json_schema":{"name":"result","strict":true,"schema":"#;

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

fn encode(model: Model, phase: Phase, ops: &[Operation]) -> String {
    let mut body = [START, model.name(), SYSTEM, phase.instructions(), USER].concat();
    for (i, &op) in ops.iter().enumerate() {
        write!(body, "{i}:{};", tool(op)).unwrap();
    }
    body.push_str(FORMAT);
    body.push_str(phase.schema_and_end());
    body
}

impl ValidatedPayload {
    pub fn new(model: Model, phase: Phase, ops: &[Operation]) -> Result<Self> {
        ensure!((1..=20).contains(&ops.len()), "invalid operation count");
        ensure!(
            ops.iter().enumerate().all(|(i, op)| !ops[..i].contains(op)),
            "duplicate operation"
        );
        Self::check(encode(model, phase, ops), model, phase, ops)
    }

    // Exact byte grammar: reject even equivalent JSON, extra keys, escapes or whitespace.
    fn check(text: String, model: Model, phase: Phase, ops: &[Operation]) -> Result<Self> {
        ensure!(
            text.len() <= 4096
                && text.is_ascii()
                && !text.contains(['\\', '@', '+', '%', '/'])
                && !text
                    .as_bytes()
                    .windows(4)
                    .any(|s| s.iter().all(u8::is_ascii_digit)),
            "forbidden payload pattern"
        );
        let content = text
            .strip_prefix(START)
            .and_then(|s| s.strip_prefix(model.name()))
            .and_then(|s| s.strip_prefix(SYSTEM))
            .and_then(|s| s.strip_prefix(phase.instructions()))
            .and_then(|s| s.strip_prefix(USER))
            .and_then(|s| s.strip_suffix(phase.schema_and_end()))
            .and_then(|s| s.strip_suffix(FORMAT))
            .ok_or_else(|| anyhow::anyhow!("invalid payload envelope"))?;
        let mut entries = content.split(';');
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

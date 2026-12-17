use crate::{Claim, Focus, Goal};
use anyhow::{Result, ensure};
use engine::Operation;
use std::fmt::Write;

#[derive(Clone, Copy)]
pub(super) enum Phase {
    Plan,
    Compose(Focus, [u8; 12], Option<Goal>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TokenParam {
    MaxTokens(u16),
    MaxCompletionTokens(u16),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ReasoningParam<'a> {
    None,
    Effort(&'a str),
    PolzaEffort(&'a str),
}

#[derive(Clone, Copy)]
pub(super) struct PolzaPayload<'a> {
    pub only: &'a [String],
    pub allow_fallbacks: bool,
    pub require_parameters: bool,
    pub max_prompt_rub: Option<u32>,
    pub max_completion_rub: Option<u32>,
    pub max_request_rub: Option<u32>,
    pub data_residency_ru: bool,
}

#[derive(Clone, Copy)]
pub(super) struct PayloadOptions<'a> {
    pub model: &'a str,
    pub store_false: bool,
    pub temperature_zero: bool,
    pub token_param: TokenParam,
    pub reasoning_param: ReasoningParam<'a>,
    pub polza: Option<PolzaPayload<'a>>,
    pub use_json_schema: bool,
    pub goals: &'a [Goal],
}

pub fn valid_route_id(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && !name.contains("..")
        && !name.starts_with('/')
        && !name.ends_with('/')
        && name.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'/' | b'-' | b'_')
        })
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
const CLOSE_QUOTE: &str = r#"""#;
const STORE_FALSE: &str = r#","store":false"#;
const TEMP_ZERO: &str = r#","temperature":0"#;
const MESSAGES_START: &str = r#","messages":[{"role":"system","content":""#;
const USER: &str = r#""},{"role":"user","content":""#;
const FORMAT_SCHEMA: &str = r#""}],"response_format":{"type":"json_schema","json_schema":{"name":"result","strict":true,"schema":"#;
const FORMAT_JSON_OBJECT: &str = r#""}],"response_format":{"type":"json_object"}}"#;

fn encode_options_prefix(opts: PayloadOptions<'_>) -> Result<String> {
    let mut prefix = String::with_capacity(256);
    prefix.push_str(START);
    prefix.push_str(opts.model);
    prefix.push_str(CLOSE_QUOTE);
    if opts.store_false {
        prefix.push_str(STORE_FALSE);
    }
    if opts.temperature_zero {
        prefix.push_str(TEMP_ZERO);
    }
    match opts.reasoning_param {
        ReasoningParam::None => {}
        ReasoningParam::Effort(effort) => {
            ensure!(
                matches!(
                    effort,
                    "none" | "minimal" | "low" | "medium" | "high" | "max"
                ),
                "invalid reasoning effort"
            );
            write!(prefix, r#","reasoning_effort":"{effort}""#).unwrap();
        }
        ReasoningParam::PolzaEffort(effort) => {
            ensure!(
                matches!(
                    effort,
                    "none" | "minimal" | "low" | "medium" | "high" | "max"
                ),
                "invalid polza reasoning effort"
            );
            write!(prefix, r#","reasoning":{{"effort":"{effort}"}}"#).unwrap();
        }
    }
    if let Some(polza) = opts.polza {
        prefix.push_str(r#","provider":{"#);
        let mut first = true;
        let sep = |s: &mut String, first: &mut bool| {
            if !*first {
                s.push(',');
            }
            *first = false;
        };
        if !polza.only.is_empty() {
            ensure!(polza.only.len() <= 8, "too many routes");
            sep(&mut prefix, &mut first);
            prefix.push_str(r#""only":["#);
            for (idx, r) in polza.only.iter().enumerate() {
                ensure!(valid_route_id(r), "invalid route id");
                if idx > 0 {
                    prefix.push(',');
                }
                write!(prefix, r#""{r}""#).unwrap();
            }
            prefix.push(']');
        }
        sep(&mut prefix, &mut first);
        write!(prefix, r#""allow_fallbacks":{}"#, polza.allow_fallbacks).unwrap();
        if polza.require_parameters {
            sep(&mut prefix, &mut first);
            prefix.push_str(r#""require_parameters":true"#);
        }
        if polza.data_residency_ru {
            sep(&mut prefix, &mut first);
            prefix.push_str(r#""data_residency":"ru""#);
        }
        if polza.max_prompt_rub.is_some()
            || polza.max_completion_rub.is_some()
            || polza.max_request_rub.is_some()
        {
            sep(&mut prefix, &mut first);
            prefix.push_str(r#""max_price":{"#);
            let mut pf = true;
            if let Some(p) = polza.max_prompt_rub {
                write!(prefix, r#""prompt":{p}"#).unwrap();
                pf = false;
            }
            if let Some(c) = polza.max_completion_rub {
                if !pf {
                    prefix.push(',');
                }
                write!(prefix, r#""completion":{c}"#).unwrap();
                pf = false;
            }
            if let Some(r) = polza.max_request_rub {
                if !pf {
                    prefix.push(',');
                }
                write!(prefix, r#""request":{r}"#).unwrap();
            }
            prefix.push('}');
        }
        prefix.push('}');
    }
    match opts.token_param {
        TokenParam::MaxTokens(n) => {
            ensure!((1..=4096).contains(&n), "invalid max_tokens");
            write!(prefix, r#","max_tokens":{n}"#).unwrap();
        }
        TokenParam::MaxCompletionTokens(n) => {
            ensure!((1..=4096).contains(&n), "invalid max_completion_tokens");
            write!(prefix, r#","max_completion_tokens":{n}"#).unwrap();
        }
    }
    prefix.push_str(MESSAGES_START);
    Ok(prefix)
}

impl Phase {
    pub fn compose(focus: Focus) -> Self {
        Self::for_goals(focus, &[])
    }

    pub fn for_goals(focus: Focus, goals: &[Goal]) -> Self {
        let bytes = uuid::Uuid::new_v4().into_bytes();
        let purpose = goals
            .iter()
            .copied()
            .find(|g| matches!(g, Goal::Recommend | Goal::ExplainMargin | Goal::Review));
        Self::Compose(
            focus,
            std::array::from_fn(|i| b'a' + bytes[i] % 26),
            purpose,
        )
    }

    pub fn options(self, ops: &[Operation]) -> Vec<(String, usize, Claim)> {
        let Self::Compose(focus, nonce, purpose) = self else {
            return vec![];
        };
        let tag = std::str::from_utf8(&nonce).unwrap();
        let mut options = Vec::new();
        for (i, &op) in ops.iter().enumerate() {
            let choices = match (op, purpose) {
                (Operation::Debt, Some(Goal::Review)) => [Claim::Aging, Claim::StressTest],
                (Operation::Margin, Some(Goal::Review)) => [Claim::PriceMix, Claim::UnitCost],
                (Operation::Messages, Some(Goal::Review)) => [Claim::Prevention, Claim::FollowUp],
                (_, Some(Goal::Review)) => return vec![],
                (Operation::Messages, Some(Goal::Recommend)) => {
                    [Claim::Prevention, Claim::FollowUp]
                }
                (Operation::Margin, Some(Goal::ExplainMargin)) => {
                    [Claim::Efficiency, Claim::EfficiencyBasis]
                }
                _ => focus.allowed(op),
            };
            for claim in choices {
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
            Self::Compose(_, _, Some(Goal::Review)) => {
                "Choose a verification method for the abstract financial or service review. Prefer a test that can be performed with the indicated measure alone. Aging requires due dates; StressTest estimates delayed cash. PriceMix compares like products; UnitCost checks input prices. Prevention measures recurrence; FollowUp checks resolution. Return JSON with order [0], fact_0 one exact supplied ref:method, presentation Steps and relation Verification. No assertions or free text."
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
                if matches!(self,Self::Compose(_,_,Some(Goal::Review))){
                    props.insert("presentation".into(),serde_json::json!({"type":"string","enum":["Steps"]}));
                    props.insert("relation".into(),serde_json::json!({"type":"string","enum":["Verification"]}));
                }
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

fn encode(opts: PayloadOptions<'_>, phase: Phase, ops: &[Operation]) -> Result<String> {
    let mut body = encode_options_prefix(opts)?;
    body.push_str(phase.instructions());
    body.push_str(USER);
    body.push_str(&phase.context(opts.goals, ops));
    if opts.use_json_schema {
        body.push_str(FORMAT_SCHEMA);
        body.push_str(&phase.schema_and_end(ops));
    } else {
        body.push_str(FORMAT_JSON_OBJECT);
    }
    Ok(body)
}

impl ValidatedPayload {
    pub fn new(opts: PayloadOptions<'_>, phase: Phase, ops: &[Operation]) -> Result<Self> {
        ensure!(valid_model_id(opts.model), "model not allowed");
        ensure!((1..=20).contains(&ops.len()), "invalid operation count");
        if matches!(phase, Phase::Compose(_, _, Some(Goal::Review))) {
            ensure!(
                ops.len() == 1 && phase.options(ops).len() == 2,
                "invalid review scope"
            );
        }
        ensure!(
            !opts.goals.is_empty() && opts.goals.len() <= 4,
            "invalid goal count"
        );
        ensure!(
            ops.iter().enumerate().all(|(i, op)| !ops[..i].contains(op)),
            "duplicate operation"
        );
        Self::check(encode(opts, phase, ops)?, opts, phase, ops)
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
        let expected_prefix = encode_options_prefix(opts)?;
        let rest = text
            .strip_prefix(&expected_prefix)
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

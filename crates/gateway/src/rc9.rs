//! Synthetic stage-one experiment. No production entry point.
use crate::{Journal, ValidatedPayload};
#[cfg(feature = "test-utils")]
mod polza;
use anyhow::{Context, Result, bail, ensure};
use engine::expr::{Expr, ExprEnv, eval, round2};
#[cfg(feature = "test-utils")]
pub use polza::run_polza;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
    time::Instant,
};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "lowercase")]
enum Measure {
    Revenue,
    Cost,
    Profit,
    Margin,
}
use Measure::*;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Direction {
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
enum Rate {
    X,
    Y,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Change {
    measure: Measure,
    direction: Direction,
    rate: Rate,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
enum Period {
    A,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Fragments {
    goals: Vec<Measure>,
    changes: Vec<Change>,
    period: Period,
}

struct Local {
    masked: String,
    evidence: Fragments,
    month: usize,
    rates: Vec<Decimal>,
}

// Independent, deliberately narrow coverage check. Consume every token.
fn inspect(question: &str) -> Result<Local> {
    const MONTHS: [(&str, &str); 12] = [
        ("январь", "январе"),
        ("февраль", "феврале"),
        ("март", "марте"),
        ("апрель", "апреле"),
        ("май", "мае"),
        ("июнь", "июне"),
        ("июль", "июле"),
        ("август", "августе"),
        ("сентябрь", "сентябре"),
        ("октябрь", "октябре"),
        ("ноябрь", "ноябре"),
        ("декабрь", "декабре"),
    ];
    let text = question.to_lowercase().replace([',', '.', '?'], " ");
    let mut parts = text.split_whitespace().peekable();
    let mut masked = vec![];
    let mut goals = vec![];
    let mut changes = vec![];
    let mut rates = vec![];
    let mut month = None;
    while let Some(word) = parts.next() {
        if let Some(i) = MONTHS.iter().position(|&(a, b)| word == a || word == b) {
            ensure!(month.replace(i).is_none(), "multiple periods");
            masked.push("A");
            continue;
        }
        masked.push(word);
        let measure = match word {
            "покажи" | "рассчитай" | "вычисли" | "пересчитай" | "за" | "в" | "и" | "а" =>
            {
                continue;
            }
            "выручка" | "выручку" => Revenue,
            "себестоимость" => Cost,
            "прибыль" => Profit,
            "маржинальность" | "маржу" => Margin,
            _ => bail!("uncovered token"),
        };
        let direction = match parts.peek() {
            Some(&("ниже" | "снизится" | "уменьшится")) => Direction::Down,
            Some(&("выше" | "вырастет" | "увеличится")) => Direction::Up,
            _ => {
                ensure!(!goals.contains(&measure), "duplicate goal");
                goals.push(measure);
                continue;
            }
        };
        ensure!(
            matches!(measure, Revenue | Cost)
                && !changes.iter().any(|c: &Change| c.measure == measure),
            "invalid change"
        );
        masked.push(parts.next().unwrap());
        ensure!(parts.next() == Some("на"), "relative change required");
        let literal = parts
            .next()
            .and_then(|s| s.strip_suffix('%'))
            .context("rate missing")?;
        ensure!(literal.bytes().all(|c| c.is_ascii_digit()), "rate syntax");
        let value: u8 = literal
            .parse()
            .map_err(|_| anyhow::anyhow!("invalid rate"))?;
        ensure!((1..=100).contains(&value), "rate range");
        let rate = if rates.is_empty() { Rate::X } else { Rate::Y };
        masked.extend(["на", if rate == Rate::X { "X" } else { "Y" }, "процентов"]);
        rates.push(Decimal::new(value.into(), 2));
        changes.push(Change {
            measure,
            direction,
            rate,
        });
    }
    goals.sort();
    changes.sort_by_key(|c| c.measure);
    ensure!(!goals.is_empty(), "goal missing");
    Ok(Local {
        masked: masked.join(" "),
        month: month.context("period missing")?,
        rates,
        evidence: Fragments {
            goals,
            changes,
            period: Period::A,
        },
    })
}

#[derive(PartialEq, Eq)]
struct Verified {
    task: Fragments,
    month: usize,
    rates: Vec<Decimal>,
}

impl Local {
    fn verify(self, answer: &str) -> Result<Verified> {
        let mut task: Fragments =
            serde_json::from_str(answer).map_err(|_| anyhow::anyhow!("fragment schema"))?;
        task.goals.sort();
        task.changes.sort_by_key(|c| c.measure);
        ensure!(
            task.changes.len() >= self.evidence.changes.len(),
            "missing change"
        );
        ensure!(
            task.changes.len() <= self.evidence.changes.len(),
            "extra change"
        );
        for (c, expected) in task.changes.iter().zip(&self.evidence.changes) {
            ensure!(c.measure == expected.measure, "change measure mismatch");
            ensure!(
                c.direction == expected.direction,
                "change direction mismatch"
            );
            ensure!(c.rate == expected.rate, "rate binding mismatch");
        }
        ensure!(task.goals == self.evidence.goals, "goal mismatch");
        ensure!(task.period == self.evidence.period, "period mismatch");
        Ok(canonicalize(task, self.month, &self.rates))
    }
}

// Canonicalize both the roles and their secret bindings, regardless of mention order.
fn canonicalize(mut task: Fragments, month: usize, literals: &[Decimal]) -> Verified {
    let mut rates = vec![];
    for change in &mut task.changes {
        rates.push(literals[change.rate as usize]);
        change.rate = if rates.len() == 1 { Rate::X } else { Rate::Y };
    }
    Verified { task, month, rates }
}

const CATALOG: &str = "Design a minimal financial computation DAG. Derive intermediate quantities yourself. \
Return JSON with nodes (array, zero-based indices) and outputs (array of [goal,index] pairs). \
Each node is an object with op and, only for non-reads, params array. Use strictly earlier indices. \
Full catalog: revenue or cost reads period A money (no params); up or down [moneyIndex,rateLetter] \
changes a base by that relative rate; sub [leftIndex,rightIndex] subtracts money; \
percent [numeratorIndex,denominatorIndex] yields percentage; complement [percentageIndex] yields 100 minus it. \
Every reference is the position of a node, counting from zero, independent of the order of goals. \
Each base can be read only once and reused by several operations. Use the resulting money amount \
after a change everywhere that measure is needed. Profit means sales proceeds net of cost. \
Margin is gross profitability relative to sales, expressed as a percentage. \
Return exactly requested goals. Check units, operands and output positions before submitting. \
No extra keys, constants, duplicate or unused nodes.";

#[cfg(test)]
const ENDPOINT: &str = "http://127.0.0.1:11434/api/chat";

fn graph_schema() -> Value {
    let index = json!({"type":"integer","minimum":0,"maximum":11});
    let pair = |a: &Value, b: &Value| json!({"type":"array","prefixItems":[a,b],"minItems":2,"maxItems":2});
    // Keep the opcode before the operands even when schema keys are sorted.
    let operator = |ops: &[&str], params: Value| {
        json!({"type":"object","additionalProperties":false,
        "properties":{"op":{"type":"string","enum":ops},"params":params},"required":["op","params"]})
    };
    let read = json!({"type":"object","properties":{"op":{"type":"string","enum":["revenue","cost"]}},
        "required":["op"],"additionalProperties":false});
    let rate = json!({"type":"string","enum":["X","Y"]});
    let goal = json!({"type":"string","enum":["revenue","cost","profit","margin"]});
    json!({"type":"object","additionalProperties":false,"required":["nodes","outputs"],"properties":{
        "nodes":{"type":"array","minItems":1,"maxItems":12,"items":{"oneOf":[read,
            operator(&["up","down"],pair(&index,&rate)),
            operator(&["sub","percent"],pair(&index,&index)),
            operator(&["complement"],json!({"type":"array","items":index,"minItems":1,"maxItems":1}))
        ]}},
        "outputs":{"type":"array","minItems":1,"maxItems":4,"items":pair(&goal,&index)}
    }})
}

#[cfg(test)]
fn payload(task: &Fragments) -> Result<String> {
    let message = serde_json::to_string(task)?;
    ensure!(
        message.is_ascii() && !message.bytes().any(|b| b.is_ascii_digit()),
        "open vocabulary"
    );
    Ok(json!({
        "model":"qwen3:8b","stream":false,"think":false,"format":graph_schema(),
        "options":{"num_ctx":4096,"num_predict":768,"temperature":0,"seed":42},
        "messages":[{"role":"system","content":CATALOG},{"role":"user","content":message}]
    })
    .to_string())
}

#[cfg(test)]
fn checked_body(input: &Verified, bytes: &[u8]) -> Result<ValidatedPayload> {
    let canonical = payload(&input.task)?;
    ensure!(bytes == canonical.as_bytes(), "altered planner bytes");
    Ok(ValidatedPayload::from_checked(canonical))
}

#[cfg(test)]
async fn plan(
    input: &Verified,
    journal: &Journal,
    sent: &mut Vec<Vec<u8>>,
    receiver: Option<&wiremock::MockServer>,
) -> Result<String> {
    let endpoint =
        receiver.map_or_else(|| ENDPOINT.to_owned(), |s| format!("{}/api/chat", s.uri()));
    let client = reqwest::Client::builder()
        .no_proxy()
        .http1_only()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(std::time::Duration::from_secs(120))
        .build()?;
    let req = client
        .post(&endpoint)
        .header("content-type", "application/json")
        .body(payload(&input.task)?)
        .build()?;
    let buf = req.body().and_then(|b| b.as_bytes()).context("no buffer")?;
    let body = checked_body(input, buf)?;
    ensure!(
        req.url().as_str() == endpoint
            && req.url().host_str() == Some("127.0.0.1")
            && req.headers().len() == 1
            && req.headers()["content-type"] == "application/json",
        "unexpected destination or headers"
    );
    let id = Uuid::new_v4();
    let audit = journal.record(id, "ollama", &endpoint, Some(&body)).await?;
    sent.push(buf.to_vec());
    let mut status = None;
    let result: Result<Vec<u8>> = async {
        let mut reply = client.execute(req).await?;
        status = Some(reply.status().as_u16());
        ensure!(
            status == Some(200),
            "planner HTTP {}",
            reply.status().as_u16()
        );
        let mut bytes = vec![];
        while let Some(chunk) = reply.chunk().await? {
            ensure!(bytes.len() + chunk.len() <= 16384, "oversize reply");
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }
    .await;
    journal
        .finish(
            id,
            audit,
            "ollama",
            &endpoint,
            status,
            result.as_ref().map(|_| ()).map_err(|_| "transport"),
        )
        .await?;
    let response: Value = serde_json::from_slice(&result?)?;
    ensure!(
        response["done"] == true
            && response["model"] == "qwen3:8b"
            && response["done_reason"] == "stop"
            && response["message"]["tool_calls"].is_null(),
        "unfinished reply"
    );
    Ok(response["message"]["content"]
        .as_str()
        .context("missing response")?
        .to_owned())
}

#[cfg(test)]
fn pairs(log: &str, sent: &[Vec<u8>], endpoint: &str) -> Result<usize> {
    let events: Vec<Value> = log
        .lines()
        .map(serde_json::from_str)
        .collect::<std::result::Result<_, _>>()?;
    ensure!(events.len() == sent.len() * 2, "audit count");
    let mut ids = std::collections::BTreeSet::new();
    let mut failures = 0;
    for (p, bytes) in events.as_chunks::<2>().0.iter().zip(sent) {
        for field in ["audit_id", "request_id"] {
            let id = Uuid::parse_str(p[0][field].as_str().context("missing id")?)?;
            ensure!(
                !id.is_nil() && ids.insert(id) && p[0][field] == p[1][field],
                "pair identifier"
            );
        }
        match p[1]["delivery_status"].as_str() {
            Some("received") => ensure!(p[1]["http_status"] == 200, "unexpected status"),
            Some("failed") => {
                ensure!(p[1]["error_code"] == "transport", "failure classification");
                failures += 1;
            }
            _ => bail!("missing outcome"),
        }
        ensure!(
            p.iter()
                .all(|v| v["provider"] == "ollama" && v["destination"] == endpoint)
                && p[0]["method"] == "POST"
                && p[0]["delivery_status"] == "attempted"
                && p[0]["http_status"].is_null()
                && p[1]["request_body"].is_null()
                && p[0]["payload_sha256"] == format!("{:x}", Sha256::digest(bytes))
                && p[0]["request_body"] == serde_json::from_slice::<Value>(bytes)?,
            "audit mismatch"
        );
    }
    Ok(failures)
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "op",
    content = "params",
    rename_all = "lowercase",
    deny_unknown_fields
)]
enum Node {
    Revenue,
    Cost,
    Up(usize, Rate),
    Down(usize, Rate),
    Sub(usize, usize),
    Percent(usize, usize),
    Complement([usize; 1]),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Graph {
    nodes: Vec<Node>,
    outputs: Vec<(Measure, usize)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Money(Measure),
    Percent(Measure),
    CostShare,
}

struct Checked<'a> {
    graph: Graph,
    input: &'a Verified,
}

impl Verified {
    fn validate(&self, response: &str) -> Result<Checked<'_>> {
        let graph: Graph =
            serde_json::from_str(response).map_err(|_| anyhow::anyhow!("graph schema"))?;
        ensure!((1..=12).contains(&graph.nodes.len()), "size");
        let mut types = vec![];
        let mut used = vec![false; graph.nodes.len()];
        for (i, node) in graph.nodes.iter().enumerate() {
            if graph.nodes[..i].contains(node) {
                bail!(
                    "duplicate {} at node {i}",
                    match node {
                        Node::Revenue | Node::Cost => "read",
                        Node::Up(..) | Node::Down(..) => "change",
                        _ => "derived operation",
                    }
                );
            }
            let mut input = |j: usize| -> Result<Kind> {
                ensure!(j < i, "non-ancestor");
                used[j] = true;
                Ok(types[j])
            };
            // Only adjusted operands or unchanged facts may enter financial expressions.
            let ready = |j: usize, kind: Kind, measure| {
                kind == Kind::Money(measure)
                    && (!self.task.changes.iter().any(|c| c.measure == measure)
                        || matches!(graph.nodes[j], Node::Up(..) | Node::Down(..)))
            };
            let kind = match *node {
                Node::Revenue => Kind::Money(Revenue),
                Node::Cost => Kind::Money(Cost),
                Node::Up(a, rate) | Node::Down(a, rate) => {
                    let Kind::Money(measure) = input(a)? else {
                        bail!("rate unit")
                    };
                    ensure!(
                        matches!(graph.nodes[a], Node::Revenue | Node::Cost),
                        "rate base"
                    );
                    let direction = if matches!(node, Node::Up(..)) {
                        Direction::Up
                    } else {
                        Direction::Down
                    };
                    ensure!(
                        self.task.changes.contains(&Change {
                            measure,
                            direction,
                            rate
                        }),
                        "rate binding"
                    );
                    Kind::Money(measure)
                }
                Node::Sub(a, b) => {
                    ensure!(
                        ready(a, input(a)?, Revenue) && ready(b, input(b)?, Cost),
                        "profit basis"
                    );
                    Kind::Money(Profit)
                }
                Node::Percent(a, b) => {
                    ensure!(ready(b, input(b)?, Revenue), "denominator");
                    let num = input(a)?;
                    if num == Kind::Money(Profit) {
                        Kind::Percent(Margin)
                    } else {
                        ensure!(ready(a, num, Cost), "numerator");
                        Kind::CostShare
                    }
                }
                Node::Complement([a]) => {
                    ensure!(input(a)? == Kind::CostShare, "complement basis");
                    Kind::Percent(Margin)
                }
            };
            types.push(kind);
        }
        let mut goals = vec![];
        for &(measure, i) in &graph.outputs {
            let kind = types.get(i).context("output reference")?;
            ensure!(
                *kind
                    == if measure == Margin {
                        Kind::Percent(Margin)
                    } else {
                        Kind::Money(measure)
                    },
                "output unit or role"
            );
            ensure!(
                !self.task.changes.iter().any(|c| c.measure == measure)
                    || matches!(graph.nodes[i], Node::Up(..) | Node::Down(..)),
                "fact instead of projection"
            );
            used[i] = true;
            goals.push(measure);
        }
        goals.sort();
        ensure!(goals == self.task.goals, "goal coverage");
        ensure!(used.iter().all(|v| *v), "unused node");
        ensure!(
            self.task.changes.iter().all(|c| graph
                .nodes
                .iter()
                .any(|n| matches!(n, Node::Up(_,r) | Node::Down(_,r) if *r == c.rate))),
            "unused rate"
        );
        Ok(Checked { graph, input: self })
    }
}

impl Checked<'_> {
    #[cfg(test)]
    fn execute(
        &self,
        read: impl FnMut(usize, Measure) -> Result<Decimal>,
        trace: &mut Vec<&'static str>,
    ) -> Result<Vec<(Measure, Decimal)>> {
        self.evaluate(read, trace, &mut vec![])
    }

    fn evaluate(
        &self,
        mut read: impl FnMut(usize, Measure) -> Result<Decimal>,
        trace: &mut Vec<&'static str>,
        values: &mut Vec<Decimal>,
    ) -> Result<Vec<(Measure, Decimal)>> {
        ensure!(values.is_empty(), "stale graph values");
        for node in &self.graph.nodes {
            let arg = |i: usize| Box::new(Expr::Const(values[i]));
            let (op, expr) = match *node {
                Node::Revenue => ("revenue", Expr::Const(read(self.input.month, Revenue)?)),
                Node::Cost => ("cost", Expr::Const(read(self.input.month, Cost)?)),
                Node::Up(a, r) | Node::Down(a, r) => {
                    let rate = self.input.rates[r as usize];
                    let (op, factor) = if matches!(node, Node::Up(..)) {
                        ("up", Decimal::ONE + rate)
                    } else {
                        ("down", Decimal::ONE - rate)
                    };
                    (op, Expr::Mul(arg(a), Box::new(Expr::Const(factor))))
                }
                Node::Sub(a, b) => ("sub", Expr::Sub(arg(a), arg(b))),
                Node::Percent(a, b) => (
                    "percent",
                    Expr::Ratio {
                        num: arg(a),
                        den: arg(b),
                        per: Decimal::from(100),
                    },
                ),
                Node::Complement([a]) => (
                    "complement",
                    Expr::Sub(Box::new(Expr::Const(Decimal::from(100))), arg(a)),
                ),
            };
            values.push(eval(&expr, &ExprEnv::default())?);
            trace.push(op);
        }
        let mut rows: Vec<_> = self
            .graph
            .outputs
            .iter()
            .map(|&(m, i)| (m, round2(values[i])))
            .collect();
        rows.sort();
        Ok(rows)
    }
}

const FACT: &str = "Покажи выручку, себестоимость, прибыль и маржинальность за ноябрь";
const SCENARIO: &str =
    "В ноябре выручка ниже на 8%, себестоимость ниже на 12%. Пересчитай прибыль и маржинальность";
#[cfg(test)]
const SUBSTITUTE: &str =
    "В марте выручка ниже на 17%, себестоимость ниже на 4%. Пересчитай прибыль и маржинальность";
#[cfg(test)]
const REORDER: &str = "Рассчитай маржинальность и прибыль за ноябрь. Себестоимость снизится на 12%, а выручка уменьшится на 8%";
#[cfg(test)]
const SINGLE: &str = "В марте выручка вырастет на 15%. Вычисли маржинальность";
const MIXED: &str = "В ноябре себестоимость увеличится на 5%, выручка снизится на 10%. Покажи прибыль и маржинальность";
const IMPLICIT: &str = "Покажи маржинальность за ноябрь";

#[cfg(test)]
fn baseline(q: &str) -> Result<Verified> {
    let local = inspect(q)?;
    let fragments = serde_json::to_string(&local.evidence)?;
    local.verify(&fragments)
}

#[test]
fn contrast_and_coverage() -> Result<()> {
    let body = |s| payload(&baseline(s)?.task);
    let bytes = body(SCENARIO)?;
    assert_eq!(bytes, body(SUBSTITUTE)?);
    assert_eq!(bytes, body(REORDER)?);
    assert_ne!(bytes, body(FACT)?);
    assert_ne!(bytes, body(MIXED)?);
    assert_ne!(bytes, body("Покажи прибыль и маржинальность за ноябрь")?);
    assert!(checked_body(&baseline(SCENARIO)?, format!("{bytes} ").as_bytes()).is_err());
    assert!(inspect("Покажи прибыль не за январь").is_err());
    assert!(inspect("Покажи прибыль за май по клиенту Альфа").is_err());
    assert!(inspect("Покажи прибыль за март и апрель").is_err());
    let mut missing = inspect(SCENARIO)?.evidence;
    missing.changes.pop();
    assert!(
        inspect(SCENARIO)?
            .verify(&serde_json::to_string(&missing)?)
            .is_err()
    );
    Ok(())
}

#[test]
fn execution_follows_graph() -> Result<()> {
    let task = baseline(IMPLICIT)?;
    let mut paths = vec![];
    for nodes in [
        r#"[{"op":"revenue"},{"op":"cost"},{"op":"sub","params":[0,1]},{"op":"percent","params":[2,0]}]"#,
        r#"[{"op":"revenue"},{"op":"cost"},{"op":"percent","params":[1,0]},{"op":"complement","params":[2]}]"#,
    ] {
        let response = format!(r#"{{"nodes":{nodes},"outputs":[["margin",3]]}}"#);
        let plan = task.validate(&response)?;
        let mut path = vec![];
        let rows = plan.execute(source, &mut path)?;
        assert_eq!(rows, reference(1250000, 740000, &[Margin]));
        assert!(plan.execute(|_, _| Ok(Decimal::ZERO), &mut vec![]).is_err());
        paths.push(path);
    }
    assert_eq!(paths[0], ["revenue", "cost", "sub", "percent"]);
    assert_eq!(paths[1], ["revenue", "cost", "percent", "complement"]);
    Ok(())
}

#[test]
fn invalid_graph_never_reads() -> Result<()> {
    let response = r#"{"nodes":[{"op":"revenue"},{"op":"cost"},{"op":"down","params":[0,"X"]},{"op":"down","params":[1,"Y"]},{"op":"sub","params":[2,3]},{"op":"percent","params":[4,2]}],"outputs":[["profit",4],["margin",5]]}"#;
    for q in [SCENARIO, REORDER, SUBSTITUTE] {
        let task = baseline(q)?;
        let rows = task.validate(response)?.execute(source, &mut vec![])?;
        let (r, c) = if q == SUBSTITUTE {
            (9300 * 83, 3580 * 96)
        } else {
            (12500 * 92, 7400 * 88)
        };
        assert_eq!(rows, reference(r, c, &[Profit, Margin]));
    }
    let task = baseline(SCENARIO)?;
    for (old, new) in [
        (r#"["profit",4],"#, ""),
        ("[4,2]", "[4,3]"),
        ("[2,3]", "[0,3]"),
        ("[2,3]", "[2,12]"),
        ("[2,3]", "[2,4]"),
        ("\"X\"", "\"Y\""),
        ("\"down\"", "\"up\""),
        ("\"cost\"", "\"debt\""),
        ("\"cost\"", "\"cost\",\"sql\":\"read\""),
        ("\"nodes\":[", "\"nodes\":[{\"op\":\"cost\"},"),
    ] {
        assert!(response.contains(old));
        let result = task
            .validate(&response.replace(old, new))
            .and_then(|plan| plan.execute(|_, _| panic!("unauthorized read"), &mut vec![]));
        assert!(result.is_err());
    }
    assert!(
        baseline("Покажи выручку за март")?
            .validate(r#"{"nodes":[{"op":"revenue"},{"op":"cost"}],"outputs":[["revenue",0]]}"#)
            .is_err()
    );
    Ok(())
}

fn source(month: usize, m: Measure) -> Result<Decimal> {
    Ok(Decimal::from(match (month, m) {
        (10, Revenue) => 12500,
        (10, Cost) => 7400,
        (2, Revenue) => 9300,
        (2, Cost) => 3580,
        _ => bail!("no data"),
    }))
}

// The open cases have positive revenue. Zero denominators are tested as errors separately.
fn reference(r: i64, c: i64, goals: &[Measure]) -> Vec<(Measure, Decimal)> {
    assert!(r > 0);
    goals
        .iter()
        .map(|&m| {
            (
                m,
                Decimal::new(
                    match m {
                        Revenue => r,
                        Cost => c,
                        Profit => r - c,
                        Margin => (r - c).signum() * (((r - c).abs() * 10000 + r / 2) / r),
                    },
                    2,
                ),
            )
        })
        .collect()
}

struct Extractor {
    child: std::process::Child,
    pipe: std::process::ChildStdin,
    lines: std::io::Lines<BufReader<std::process::ChildStdout>>,
}

impl Extractor {
    fn start() -> Result<(Self, Journal)> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()?;
        let run = std::path::PathBuf::from(std::env::var("RC9_RUN")?).canonicalize()?;
        ensure!(
            run.parent() == Some(root.join(".private").as_path())
                && !run.join("audit.jsonl").exists(),
            "fresh run required"
        );
        let journal = Journal(run.clone());
        let cold = Instant::now();
        let mut child = Command::new(root.join("target/rc9-launch.exe"))
            .arg(run)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let pipe = child.stdin.take().context("stdin")?;
        let mut lines = BufReader::new(child.stdout.take().context("stdout")?).lines();
        for expected in ["ISOLATED", "READY"] {
            if lines.next().transpose()?.as_deref() != Some(expected) {
                drop(pipe);
                bail!("worker refused: {}", child.wait()?);
            }
        }
        eprintln!("isolation and load ms={}", cold.elapsed().as_millis());
        Ok((Self { child, pipe, lines }, journal))
    }
    fn extract(&mut self, q: &str) -> Result<Verified> {
        let local = inspect(q)?;
        writeln!(self.pipe, "{}", local.masked)?;
        self.pipe.flush()?;
        let answer = self.lines.next().context("extractor stopped")??;
        local.verify(&answer)
    }
    fn finish(mut self) -> Result<()> {
        drop(self.pipe);
        ensure!(self.child.wait()?.success(), "worker exit");
        Ok(())
    }
}

#[cfg(test)]
#[tokio::test]
#[ignore = "scripts/rc9/prototype.ps1 only: isolated extractor + local Ollama planner"]
async fn experiment() -> Result<()> {
    let (mut extractor, journal) = Extractor::start()?;
    let pm = &[Profit, Margin];
    let cases = [
        (
            FACT,
            reference(1250000, 740000, &[Revenue, Cost, Profit, Margin]),
        ),
        (SCENARIO, reference(12500 * 92, 7400 * 88, pm)),
        (SUBSTITUTE, reference(9300 * 83, 3580 * 96, pm)),
        (REORDER, reference(12500 * 92, 7400 * 88, pm)),
        (SINGLE, reference(9300 * 115, 358000, &[Margin])),
        (MIXED, reference(12500 * 90, 7400 * 105, pm)),
        (IMPLICIT, reference(1250000, 740000, &[Margin])),
    ];
    let mut sent = vec![];
    let mut complete = 0;
    let mut by_case = vec![None; cases.len()];
    for (i, (q, expected)) in cases.iter().enumerate() {
        let start = Instant::now();
        let extracted = extractor.extract(q);
        let ms = start.elapsed().as_millis();
        let task = match extracted {
            Ok(task) => task,
            Err(reason) => {
                eprintln!("case={i} extract_ms={ms} REJECT {reason}");
                continue;
            }
        };
        let start = Instant::now();
        by_case[i] = Some(sent.len());
        let response = plan(&task, &journal, &mut sent, None).await;
        let elapsed = start.elapsed().as_millis();
        let response = match response {
            Ok(response) => response,
            Err(error) => {
                extractor.finish()?;
                let failures = pairs(&journal.read().await?, &sent, ENDPOINT)?;
                eprintln!(
                    "case={i} extract_ms={ms} plan_ms={elapsed} paired={} failed={failures}",
                    sent.len()
                );
                return Err(error);
            }
        };
        let mut trace = vec![];
        let result = task
            .validate(&response)
            .and_then(|checked| checked.execute(source, &mut trace));
        match result {
            Ok(rows) => {
                ensure!(&rows == expected, "incorrect calculation");
                if *q == IMPLICIT {
                    ensure!(trace.contains(&"sub"), "profit dependency not observed");
                }
                eprintln!("case={i} extract_ms={ms} plan_ms={elapsed} COMPLETE path={trace:?}");
                complete += 1;
            }
            Err(reason) => eprintln!("case={i} extract_ms={ms} plan_ms={elapsed} REJECT {reason}"),
        }
    }
    extractor.finish()?;
    ensure!(
        pairs(&journal.read().await?, &sent, ENDPOINT)? == 0,
        "failed calls"
    );
    for (a, b, equal) in [(1, 2, true), (1, 3, true), (0, 1, false), (1, 5, false)] {
        if let (Some(left), Some(right)) = (by_case[a], by_case[b]) {
            ensure!((sent[left] == sent[right]) == equal, "contrast");
            eprintln!("contrast {a}/{b} verified");
        }
    }
    eprintln!("complete={complete}/{} paired={}", cases.len(), sent.len());
    ensure!(complete == cases.len(), "prototype incomplete");
    Ok(())
}

#[cfg(test)]
#[tokio::test]
async fn receiver_checks_bytes_and_audit_before_post() -> Result<()> {
    use wiremock::{Mock, MockServer, ResponseTemplate, matchers::method};
    let server = MockServer::start().await;
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.private")
        .join(Uuid::new_v4().to_string());
    let log = dir.join("audit.jsonl");
    let journal = Journal(dir.clone());
    Mock::given(method("POST"))
        .respond_with(move |req: &wiremock::Request| {
            let attempted = std::fs::read_to_string(&log).unwrap();
            let last: Value = serde_json::from_str(attempted.lines().last().unwrap()).unwrap();
            assert_eq!(last["delivery_status"], "attempted");
            assert_eq!(
                last["payload_sha256"],
                format!("{:x}", Sha256::digest(&req.body))
            );
            ResponseTemplate::new(200).set_body_json(json!({
                "done":true,"done_reason":"stop","model":"qwen3:8b","message":{"content":"{}"}
            }))
        })
        .mount(&server)
        .await;
    let mut sent = vec![];
    for q in [FACT, SCENARIO, SUBSTITUTE, REORDER, MIXED] {
        plan(&baseline(q)?, &journal, &mut sent, Some(&server)).await?;
    }
    let broken = Journal(dir.join("audit.jsonl"));
    assert!(
        plan(&baseline(FACT)?, &broken, &mut sent, Some(&server))
            .await
            .is_err()
    );
    let wire = server.received_requests().await.unwrap();
    assert_eq!(wire.len(), 5);
    for (req, buf) in wire.iter().zip(&sent) {
        assert_eq!(req.url.path(), "/api/chat");
        assert!(req.url.query().is_none());
        assert_eq!(req.headers.len(), 4);
        assert_eq!(req.headers["host"], server.address().to_string());
        assert_eq!(req.headers["accept"], "*/*");
        assert_eq!(req.headers["content-length"], buf.len().to_string());
        assert_eq!(req.headers["content-type"], "application/json");
        assert_eq!(&req.body, buf);
    }
    assert!(sent[1] == sent[2] && sent[1] == sent[3] && sent[0] != sent[1] && sent[1] != sent[4]);
    let body: Value = serde_json::from_slice(&wire[1].body)?;
    assert_eq!(
        body["messages"][1]["content"],
        r#"{"goals":["profit","margin"],"changes":[{"measure":"revenue","direction":"down","rate":"X"},{"measure":"cost","direction":"down","rate":"Y"}],"period":"A"}"#
    );
    assert_eq!(
        pairs(
            &journal.read().await?,
            &sent,
            &format!("{}/api/chat", server.uri()),
        )?,
        0
    );
    server.reset().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    assert!(
        plan(&baseline(FACT)?, &journal, &mut sent, Some(&server))
            .await
            .is_err()
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
    let audit = journal.read().await?;
    assert_eq!(
        pairs(&audit, &sent, &format!("{}/api/chat", server.uri()))?,
        1
    );
    let last: Value = serde_json::from_str(audit.lines().last().unwrap())?;
    assert_eq!(last["http_status"], 503);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

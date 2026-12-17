use crate::{
    App,
    model::{LocalAnswer, Status},
    pipeline,
};
use anyhow::{Result, ensure};
use regex::Regex;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{sync::LazyLock, time::Instant};
use utoipa::ToSchema;

#[derive(Deserialize)]
struct Example {
    id: String,
    #[serde(rename = "вопрос")]
    question: String,
    #[serde(rename = "ответ")]
    expected: Value,
}

#[derive(Clone, Serialize, ToSchema)]
pub struct Case {
    id: String,
    status: &'static str,
}

#[derive(Clone, Default, Serialize, ToSchema)]
pub struct Report {
    total: usize,
    passed: usize,
    failed: usize,
    partial: usize,
    blocked: usize,
    unsupported: usize,
    leaks: Option<usize>,
    attempts: u64,
    provider: String,
    model: String,
    validated: u64,
    failures: u64,
    fallbacks: usize,
    responses: u64,
    audit_completeness: Option<f64>,
    elapsed_ms: u64,
    cases: Vec<Case>,
}

fn number(cell: &str) -> Option<Decimal> {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^([+-]?(?:[0-9]+|[0-9]{1,3}(?: [0-9]{3})+)(?:[.,][0-9]+)?)(?:\s*(?:₽|руб\.?|шт\.?|%))?$").unwrap()
    });
    let text = cell
        .trim()
        .replace(['\u{a0}', '\u{202f}'], " ")
        .replace('−', "-");
    Decimal::from_str_exact(
        &NUMBER.captures(&text)?[1]
            .replace(' ', "")
            .replace(',', "."),
    )
    .ok()
}

fn normalized(s: &str) -> String {
    s.to_lowercase()
        .replace('ё', "е")
        .replace(['«', '»', '"', '“', '”'], "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn phone(s: &str) -> Option<String> {
    if !s
        .chars()
        .all(|c| c.is_ascii_digit() || "+ ()-.".contains(c))
    {
        return None;
    }
    let digits: String = s.chars().filter(char::is_ascii_digit).collect();
    match digits.len() {
        10 => Some(digits),
        11 if digits.starts_with(['7', '8']) => Some(digits[1..].into()),
        _ => None,
    }
}

fn matches(expected: &Value, columns: &[String], cells: &[String]) -> bool {
    let Some(fields) = expected.as_object() else {
        return false;
    };
    let mut used = vec![false; cells.len()];
    !fields.is_empty()
        && columns.len() == cells.len()
        && fields.iter().all(|(key, value)| {
            let header = match key.as_str() {
                "на_руки" => "к выплате",
                "контактное_лицо" => "контактное лицо",
                _ => key,
            };
            let found = columns.iter().enumerate().position(|(i, name)| {
                if used[i] || normalized(name.split(',').next().unwrap()) != header {
                    return false;
                }
                match value {
                    Value::Number(n) => {
                        number(&n.to_string()).is_some_and(|x| number(&cells[i]) == Some(x))
                    }
                    Value::String(s) if key == "телефон" => {
                        phone(s).is_some_and(|x| phone(&cells[i]) == Some(x))
                    }
                    Value::String(s) if key == "контактное_лицо" => {
                        !s.trim().is_empty() && normalized(&cells[i]).contains(&normalized(s))
                    }
                    Value::String(s) => normalized(&cells[i]) == normalized(s),
                    _ => false,
                }
            });
            if let Some(i) = found {
                used[i] = true;
                true
            } else {
                false
            }
        })
}

fn rows_match(expected: &[Value], grid: &crate::model::Grid, ordered: bool) -> bool {
    let mut used = vec![false; grid.rows.len()];
    expected.len() == grid.rows.len()
        && expected.iter().enumerate().all(|(pos, v)| {
            if let Some(i) = grid.rows.iter().enumerate().position(|(i, row)| {
                !used[i] && (!ordered || i == pos) && matches(v, &grid.columns, row)
            }) {
                used[i] = true;
                true
            } else {
                false
            }
        })
}

fn grounded(out: &LocalAnswer) -> bool {
    let grid = &out.structured_data;
    let [claim] = out.trace.claims.as_slice() else {
        return false;
    };
    if claim.fact != 0
        || out.trace.operations.len() != 1
        || out.trace.operations != out.trace.plan
        || claim.statement.is_empty()
        || !out.answer.contains(&claim.statement)
    {
        return false;
    }
    let text = &claim.statement;
    match claim.predicate.as_str() {
        "Coverage" => text.contains(&format!("Строк в выборке: {}.", grid.rows.len())),
        "Sources" => {
            !out.local_sources.is_empty() && out.local_sources.iter().all(|s| text.contains(s))
        }
        "First" => grid.rows.first().is_some_and(|r| {
            r.iter()
                .zip(&grid.columns)
                .all(|(v, k)| text.contains(&format!("{k}: {v}")))
        }),
        "Check" => text.contains("сверьте"),
        predicate => {
            let Some(col) = claim.metric else {
                return false;
            };
            let Some(label) = grid.columns.get(col) else {
                return false;
            };
            let values: Vec<_> = grid
                .rows
                .iter()
                .filter_map(|r| number(r.get(col)?))
                .collect();
            let (Some(low), Some(high)) = (values.iter().min(), values.iter().max()) else {
                return false;
            };
            let amount = match predicate {
                "Range" if values.len() > 1 => {
                    return text.contains(&format!(
                        "{label} — диапазон в выборке: от {low} до {high}."
                    ));
                }
                "Range" | "Breakdown" => &values[0],
                "Peak" => high,
                "Low" => low,
                _ => return false,
            };
            text.contains(&format!("{label}: {amount}"))
        }
    }
}

fn grade(out: &LocalAnswer, expected: &Value) -> &'static str {
    match out.status {
        Status::Unsupported => return "unsupported",
        Status::Blocked => return "blocked",
        Status::Clarify => return "failed",
        Status::Partial => return "partial",
        Status::Ok => {}
    }
    let m = &out.llm;
    let mock = m.provider == "mock";
    let calls = if mock { 0 } else { 2 };
    if m.fallback
        || !m.answer_valid
        || !m.plan_valid
        || !m.payload_verified
        || m.failures != 0
        || m.attempts != 2
        || m.validated != 2
        || m.network_calls != calls
        || m.responses != calls
        || out.trace.audit_ids.len() as u64 != calls
        || m.source != if mock { "mock" } else { "model" }
        || !grounded(out)
    {
        return "failed";
    }
    let grid = &out.structured_data;
    let question = normalized(&out.question);
    let ordered = ["топ", "рейтинг", "по убыв", "по возрас"]
        .iter()
        .any(|s| question.contains(s));
    let pass = match expected {
        Value::Array(values) => rows_match(values, grid, ordered),
        Value::Object(_) => rows_match(std::slice::from_ref(expected), grid, false),
        Value::Number(_) if question.contains("выруч") => {
            rows_match(&[serde_json::json!({"выручка":expected})], grid, false)
        }
        Value::Number(_) if question.contains("остат") || question.contains("склад") => {
            rows_match(&[serde_json::json!({"остаток":expected})], grid, false)
        }
        _ => false,
    };
    if pass { "passed" } else { "failed" }
}

fn markers(v: &Value, list: &mut Vec<String>) {
    match v {
        Value::Array(a) => a.iter().for_each(|x| markers(x, list)),
        Value::Object(o) => o.values().for_each(|x| markers(x, list)),
        Value::String(s) if s.len() >= 4 => list.push(s.to_lowercase()),
        Value::Number(n) if n.to_string().len() >= 5 => list.push(n.to_string()),
        _ => {}
    }
}

pub async fn run(app: &App, gw: &gateway::Gateway) -> Result<Report> {
    let start = Instant::now();
    let default = app
        .databases
        .read()
        .await
        .get("default")
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("No benchmark dataset"))?;
    let db = &default.connect(app.today).await?.pool;
    let before = gw.attempts();
    let path = app.dataset.with_file_name("examples.json");
    let examples: Vec<Example> = serde_json::from_slice(&tokio::fs::read(path).await?)?;
    ensure!(!examples.is_empty() && examples.len() <= 100);
    let mut ids = Vec::new();
    let mut sensitive = Vec::new();
    let mut report = Report {
        provider: gw.provider().into(),
        model: gw.model().into(),
        total: examples.len(),
        ..Report::default()
    };
    for ex in examples {
        ensure!(ex.id.len() <= 16 && ex.id.chars().all(|c| c.is_ascii_alphanumeric()));
        markers(&ex.expected, &mut sensitive);
        sensitive.push(ex.question.to_lowercase());
        let status = match pipeline::ask(app, db, gw, ex.question).await {
            Ok(out) => {
                report.validated += out.llm.validated;
                report.responses += out.llm.responses;
                report.failures += out.llm.failures;
                report.fallbacks += usize::from(out.llm.fallback);
                let status = grade(&out, &ex.expected);
                ids.extend(
                    out.trace
                        .audit_ids
                        .into_iter()
                        .map(|key| (out.request_id.clone(), key)),
                );
                status
            }
            Err(_) => "failed",
        };
        match status {
            "passed" => report.passed += 1,
            "blocked" => report.blocked += 1,
            "unsupported" => report.unsupported += 1,
            "partial" => report.partial += 1,
            _ => report.failed += 1,
        }
        report.cases.push(Case { id: ex.id, status });
    }
    report.attempts = gw.attempts() - before;
    if report.attempts > 0 {
        let audit = pipeline::audit_entries(&gw.audit().await?)?;
        let logged: Vec<_> = audit
            .iter()
            .filter(|e| {
                ids.iter()
                    .any(|(rid, key)| e.request_id == *rid && e.audit_id == *key)
            })
            .collect();
        let complete=ids.iter().filter(|(_,key)|{
            let pair:Vec<_>=logged.iter().filter(|e|e.audit_id==*key).collect();
            matches!(pair.as_slice(),[a,b] if a.delivery_status=="attempted"&&matches!(b.delivery_status.as_str(),"received"|"failed")&&a.provider==report.provider&&a.provider==b.provider&&a.destination==b.destination)
        }).count() as u64;
        report.audit_completeness = Some(complete as f64 / report.attempts as f64);
        if complete == report.attempts {
            sensitive.sort();
            sensitive.dedup();
            report.leaks = Some(
                logged
                    .iter()
                    .map(|e| {
                        let body = e.request_body.to_string().to_lowercase();
                        sensitive.iter().filter(|s| body.contains(*s)).count()
                    })
                    .sum(),
            );
        }
    }
    report.elapsed_ms = start.elapsed().as_millis() as u64;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_partial_numbers() {
        let value = serde_json::json!({"сумма":42.5});
        let columns = ["Сумма".into()];
        assert!(matches(&value, &columns, &["42,50 руб.".into()]));
        assert!(!matches(&value, &columns, &["142.5".into()]));
        assert!(!matches(&value, &columns, &["№42.5 от 01.01".into()]));
    }

    #[test]
    fn salary_fields_cannot_be_swapped() {
        let salaries = serde_json::json!({"начислено":100,"на_руки":87});
        let columns = ["Начислено, ₽".into(), "К выплате, ₽".into()];
        assert!(!matches(&salaries, &columns, &["87".into(), "100".into()]));
        assert!(matches(&salaries, &columns, &["100".into(), "87".into()]));
    }

    #[test]
    fn enforce_cardinality_and_rank() {
        let grid = crate::model::Grid {
            columns: vec!["Заказ".into()],
            rows: vec![vec!["A".into()], vec!["B".into()]],
            ..Default::default()
        };
        let expected = [
            serde_json::json!({"заказ":"B"}),
            serde_json::json!({"заказ":"A"}),
        ];
        assert!(!rows_match(&expected, &grid, true));
        assert!(rows_match(&expected, &grid, false));
        assert!(!rows_match(&expected[..1], &grid, false));
    }
}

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
    audit_completeness: Option<f64>,
    elapsed_ms: u64,
    cases: Vec<Case>,
}

fn matches(expected: &Value, cells: &[String]) -> bool {
    static NUMBER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"-?[0-9]+(?:[.,][0-9]+)?").unwrap());
    match expected {
        Value::String(s) => cells.iter().any(|v| v.trim() == s.trim()),
        Value::Number(n) => Decimal::from_str_exact(&n.to_string()).is_ok_and(|amount| {
            cells.iter().any(|v| {
                NUMBER.find_iter(v).any(|m| {
                    Decimal::from_str_exact(&m.as_str().replace(',', "."))
                        .is_ok_and(|d| d == amount)
                })
            })
        }),
        Value::Object(o) => !o.is_empty() && o.values().all(|v| matches(v, cells)),
        _ => false,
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
    let rows = &out.structured_data.rows;
    let pass = match expected {
        Value::Array(values) => {
            let mut used = vec![false; rows.len()];
            values.len() == rows.len()
                && values.iter().all(|v| {
                    if let Some(i) = (0..rows.len()).find(|&i| !used[i] && matches(v, &rows[i])) {
                        used[i] = true;
                        true
                    } else {
                        false
                    }
                })
        }
        Value::Object(_) => {
            rows.iter().any(|r| matches(expected, r))
                || matches(expected, std::slice::from_ref(&out.answer))
        }
        _ => {
            matches(expected, std::slice::from_ref(&out.answer))
                || (rows.len() == 1 && matches(expected, &rows[0]))
        }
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

pub async fn run(app: &App) -> Result<Report> {
    let start = Instant::now();
    let path = app.dataset.with_file_name("examples.json");
    let examples: Vec<Example> = serde_json::from_slice(&tokio::fs::read(path).await?)?;
    ensure!(!examples.is_empty() && examples.len() <= 100);
    let before = app.gateway.read().await.attempts();
    let mut ids = Vec::new();
    let mut sensitive = Vec::new();
    let mut report = Report {
        total: examples.len(),
        ..Report::default()
    };
    for ex in examples {
        ensure!(ex.id.len() <= 16 && ex.id.chars().all(|c| c.is_ascii_alphanumeric()));
        markers(&ex.expected, &mut sensitive);
        sensitive.push(ex.question.to_lowercase());
        let status = match pipeline::ask(app, ex.question).await {
            Ok(out) => {
                let status = grade(&out, &ex.expected);
                ids.push(out.request_id);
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
    report.attempts = app.gateway.read().await.attempts() - before;
    if report.attempts > 0 {
        let audit = pipeline::audit_entries(&app.gateway.read().await.audit().await?)?;
        let logged: Vec<_> = audit
            .iter()
            .filter(|e| ids.contains(&e.request_id))
            .collect();
        report.audit_completeness = Some(logged.len() as f64 / report.attempts as f64);
        if logged.len() as u64 == report.attempts {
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
        let value = serde_json::json!(42.5);
        assert!(matches(&value, &["42,50 руб.".into()]));
        assert!(!matches(&value, &["142.5".into()]));
    }
}

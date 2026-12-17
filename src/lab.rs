//! Experimental path. No access to the selected source, credentials, history or HTTP provider.
mod graph;
mod intent;
mod model;

use anyhow::{Context, Result, ensure};
use axum::{Json, http::HeaderMap};
use intent::{Goal, Intent};
use model::{Run, Worker};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    question: String,
}

#[derive(Default, Serialize)]
pub struct Report {
    status: &'static str,
    answer: String,
    columns: Vec<String>,
    rows: Vec<Vec<String>>,
    trace: Vec<String>,
    count: Option<usize>,
    total: Option<String>,
    #[serde(skip)]
    note: String,
}

fn stop(status: &'static str, reason: &str) -> Report {
    Report {
        status,
        answer: reason.into(),
        ..Default::default()
    }
}

fn synthesize(worker: &mut Worker, task: &Intent, report: &Report) -> Result<String> {
    let mut facts = Vec::new();
    let (metric, relation) = match task.goal {
        Goal::Customers { .. } => {
            let count = report.count.context("count")?;
            if let Some(first) = report.rows.first() {
                facts.push(if first[3].parse::<Decimal>()? > Decimal::ONE_HUNDRED {
                    "У лидера долг превышает сумму заказов месяца".to_owned()
                } else {
                    "В показанной группе долг каждого клиента не превышает его заказы за месяц"
                        .to_owned()
                });
            }
            (
                "Список клиентов",
                if count > report.rows.len() {
                    "ограничен"
                } else {
                    "полный"
                },
            )
        }
        Goal::Margin => {
            let v = report.rows[0][1].parse::<Decimal>()?;
            (
                "Маржинальность",
                if v > Decimal::ZERO {
                    "положительная"
                } else if v.is_zero() {
                    "нулевая"
                } else {
                    "отрицательная"
                },
            )
        }
        _ => {
            let measures: &[(&str, usize)] = if matches!(task.goal, Goal::Unit { .. }) {
                &[("Целевая себестоимость", 2)]
            } else {
                &[("Выручка", 1), ("Себестоимость", 2), ("Маржинальность", 4)]
            };
            for &(label, j) in measures {
                let a = report.rows[0][j].parse::<Decimal>()?;
                let b = report.rows[1][j].parse::<Decimal>()?;
                let direction = if b > a {
                    "выросла"
                } else if b < a {
                    "снизилась"
                } else {
                    "не изменилась"
                };
                facts.push(format!("{label} {direction}"));
            }
            let (metric, col) = if matches!(task.goal, Goal::Unit { .. }) {
                ("Удельная прибыль", 1)
            } else {
                ("Валовая прибыль", 3)
            };
            let a = report.rows[0][col].parse::<Decimal>()?;
            let b = report.rows[1][col].parse::<Decimal>()?;
            (
                metric,
                if b > a {
                    "выросла"
                } else if b < a {
                    "снизилась"
                } else {
                    "не изменилась"
                },
            )
        }
    };
    facts.push(format!("{metric} {relation}"));
    let checks = if matches!(task.goal, Goal::Customers { .. }) {
        r#""сроки оплаты по договорам" | "платежи после даты среза" | "остатки по актам сверки""#
    } else {
        r#""динамику закупочных цен" | "долю скидок в продажах" | "объём продаж по товарным группам" | "структуру себестоимости""#
    };
    let options = facts
        .iter()
        .map(|f| format!("\"{f}\""))
        .collect::<Vec<_>>()
        .join(" | ");
    let grammar = format!("root ::= ({options}) \". Проверьте \" ({checks}) \".\"");
    let answer=worker.ask("Выбери наиболее важное для вопроса наблюдение и связанную с ним диагностическую проверку. Не утверждай причину.",
        &format!("{} Подтверждено: {}.",task.masked, facts.join("; ")),&grammar)?;
    ensure!(
        facts
            .iter()
            .any(|f| answer.starts_with(&format!("{f}. Проверьте "))),
        "unsupported conclusion"
    );
    Ok(answer)
}

#[cfg(feature = "lab")]
fn fixture() -> Result<&'static [u8]> {
    use sha2::{Digest, Sha256};
    let bytes = include_bytes!("../.private/rc11-synthetic.sqlite");
    ensure!(
        format!("{:X}", Sha256::digest(bytes))
            == "64EA081D80BE17E120A65EE0D2D4C1D5B8193C7E2194EFF50AB34E8D7E6176D9",
        "fixture"
    );
    Ok(bytes)
}

#[cfg(not(feature = "lab"))]
fn fixture() -> Result<&'static [u8]> {
    anyhow::bail!("disabled")
}

struct Cancel(Arc<AtomicBool>);
impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

fn run(task: Intent, today: String, cancel: Arc<AtomicBool>) -> Result<Report> {
    let check = || -> Result<()> {
        ensure!(!cancel.load(Ordering::Acquire), "cancelled");
        Ok(())
    };
    let bytes = fixture()?;
    let path = std::env::current_dir()?
        .join(".private")
        .join(format!("lab-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&path)?;
    let dir = Run(path);
    let mut worker = match Worker::start(&dir) {
        Ok(w) => w,
        Err(_) => {
            return Ok(stop(
                "error",
                "Не удалось запустить изолированную модель. Проверьте брандмауэр, локальные файлы Ollama и qwen3:8b.",
            ));
        }
    };
    check()?;
    let Ok(meaning) = task.extract(&mut worker) else {
        return Ok(stop(
            "clarify",
            "Извлечённый смысл не подтверждён. Уточните цель и условия.",
        ));
    };
    check()?;
    let Ok(graph) = graph::Graph::plan(&task, &meaning, &mut worker) else {
        return Ok(stop(
            "error",
            "Граф модели отклонён до чтения данных: проверьте состав операций.",
        ));
    };
    check()?;
    let db_path = dir.0.join("fixture.sqlite");
    fs::write(&db_path, bytes)?;
    let mut report = tokio::runtime::Handle::current().block_on(async {
        let (db, _) = crate::data::open(&db_path, today.parse()?).await?;
        let result = graph.execute(&task, &db, &today).await;
        db.close().await;
        result
    })?;
    check()?;
    let conclusion = synthesize(&mut worker, &task, &report)?;
    report.answer = format!("{} {}", report.note, conclusion).trim().into();
    report.status = "ok";
    Ok(report)
}

#[cfg(all(test, feature = "lab"))]
#[test]
#[ignore]
fn diagnose_lab() -> Result<()> {
    let path = std::env::current_dir()?
        .join(".private")
        .join(format!("lab-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&path)?;
    let dir = Run(path);
    let mut worker = Worker::start(&dir)?;
    for q in include_str!("../frontend/src/Lab.tsx")
        .split("<li>")
        .skip(1)
    {
        let task = intent::inspect(q.split("</li>").next().unwrap())?;
        if let Ok(meaning) = task.extract(&mut worker) {
            if let Err(e) = graph::Graph::plan(&task, &meaning, &mut worker) {
                eprintln!(
                    "validation={:?}",
                    [
                        "duplicate",
                        "wrong operands",
                        "missing or unused dependency"
                    ]
                    .iter()
                    .position(|v| *v == e.to_string())
                );
            }
        }
    }
    Ok(())
}

#[cfg(all(test, feature = "lab"))]
#[test]
#[ignore]
fn live_contrast_lab() -> Result<()> {
    let bytes = fixture()?;
    let path = std::env::current_dir()?
        .join(".private")
        .join(format!("lab-contrast-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&path)?;
    let dir = Run(path);
    let mut worker = Worker::start(&dir)?;
    let db_path = dir.0.join("fixture.sqlite");
    fs::write(&db_path, bytes)?;
    let rt = tokio::runtime::Runtime::new()?;
    let (db, _) = rt.block_on(crate::data::open(&db_path, "2026-12-01".parse()?))?;

    let contrast_cases = [
        (
            "C1_unit_500",
            "Сопоставь прибыль на 500 рублей выручки за март и август. Вычисли себестоимость при маржинальности 25% для обоих месяцев.",
        ),
        (
            "C3_scenario_cost_up_rev_down",
            "В мае себестоимость выше на 15%, а выручка ниже на 7%. Покажи прибыль и маржинальность.",
        ),
        ("C6_margin_single", "Вычисли маржинальность за июнь"),
    ];
    let mut passed = 0usize;
    for (id, q) in contrast_cases {
        let task = intent::inspect(q)?;
        let meaning = task.extract(&mut worker)?;
        let dag = graph::Graph::plan(&task, &meaning, &mut worker)?;
        let mut rep = rt.block_on(dag.execute(&task, &db, "2026-12-01"))?;
        let concl = synthesize(&mut worker, &task, &rep)?;
        rep.answer = format!("{} {}", rep.note, concl).trim().into();
        rep.status = "ok";
        assert!(
            !rep.rows.is_empty() && !rep.answer.is_empty(),
            "{id} empty output"
        );
        eprintln!(
            "CONTRAST {id}: rows={} cols={:?}",
            rep.rows.len(),
            rep.columns
        );
        passed += 1;
    }
    rt.block_on(db.close());
    assert_eq!(passed, contrast_cases.len());
    Ok(())
}

pub async fn query(
    axum::extract::State(app): axum::extract::State<crate::Shared>,
    headers: HeaderMap,
    Json(q): Json<Question>,
) -> Json<Report> {
    if headers
        .get("X-PrivacyGate-Lab")
        .and_then(|v| v.to_str().ok())
        != Some("synthetic")
        || ["X-Database-Id", "X-Chat-Id", "X-Provider-Revision"]
            .iter()
            .any(|k| headers.contains_key(*k))
    {
        return Json(stop(
            "blocked",
            "Лаборатория работает только с отдельной синтетической базой.",
        ));
    }
    let Ok(task) = intent::inspect(&q.question) else {
        return Json(stop(
            "blocked",
            "Вопрос вне поддерживаемой области или содержит непроверенные условия. Сверьте формат и периоды. Данные не переданы.",
        ));
    };
    static BUSY: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let Ok(permit) = BUSY.try_acquire() else {
        return Json(stop("error", "Предыдущий расчёт ещё выполняется."));
    };
    let cancel = Cancel(Arc::new(AtomicBool::new(false)));
    let flag = cancel.0.clone();
    let today = app.today.to_string();
    let job = tokio::task::spawn_blocking(move || {
        let _guard = permit;
        run(task, today, flag)
    });
    match tokio::time::timeout(std::time::Duration::from_secs(240), job).await {
        Ok(Ok(Ok(result))) => Json(result),
        _ => Json(stop(
            "error",
            "Расчёт или проверка вывода не завершены. Результат не подтверждён.",
        )),
    }
}

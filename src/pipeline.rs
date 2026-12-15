use crate::{App, model::*};
use anyhow::{Result, ensure};
use engine::{LocalFact, Operation};
use uuid::Uuid;

struct QueryPlan(Vec<Operation>);

impl QueryPlan {
    fn validate(ops: Vec<Operation>, allowed: &[Operation]) -> Result<Self> {
        ensure!(
            ops.len() == allowed.len() && allowed.iter().all(|op| ops.contains(op)),
            "Invalid tool selection"
        );
        Ok(Self(ops))
    }
}

fn bind(out: &mut LocalAnswer, mut facts: Vec<LocalFact>, order: &[usize]) -> Result<()> {
    ensure!(
        order.len() == facts.len() && (0..facts.len()).all(|i| order.contains(&i)),
        "Unknown or repeated fact"
    );
    let mut answers = Vec::new();
    for &i in order {
        let fact = std::mem::take(&mut facts[i]);
        if fact.clarify {
            out.status = Status::Clarify;
            out.clarification_required = true;
        }
        if !fact.answer.is_empty() {
            answers.push(fact.answer)
        }
        out.warnings.extend(fact.warnings);
        for source in fact.sources {
            if !out.local_sources.contains(&source) {
                out.local_sources.push(source)
            }
        }
        if fact.columns.is_empty() {
            continue;
        }
        let grid = &mut out.structured_data;
        if grid.columns.is_empty() {
            grid.columns = fact.columns.clone()
        }
        if grid.columns == fact.columns {
            grid.rows.extend(fact.rows);
        } else {
            for row in fact.rows {
                answers.push(
                    fact.columns
                        .iter()
                        .zip(row)
                        .map(|(k, v)| format!("{k}: {v}"))
                        .collect::<Vec<_>>()
                        .join(" · "),
                );
            }
        }
    }
    out.trace.binding = format!(
        "Локальных блоков: {}. Строк таблицы: {}.",
        order.len(),
        out.structured_data.rows.len()
    );
    out.answer = answers.join("\n");
    if out.answer.is_empty() {
        out.answer = if out.structured_data.rows.is_empty() {
            "Нет данных по указанным условиям.".into()
        } else {
            format!("Найдено строк: {}.", out.structured_data.rows.len())
        }
    }
    Ok(())
}

pub async fn ask(app: &App, question: String) -> Result<LocalAnswer> {
    let id = Uuid::new_v4();
    let mut q = engine::parse(question, app.today);
    let blocked = engine::prohibited(&q.text);
    if !q.ops.is_empty() && q.clarify.is_none() {
        engine::resolve(&app.db, &mut q).await?;
    }
    let mut out = LocalAnswer {
        request_id: id.to_string(),
        trace_id: id.to_string(),
        question: q.raw.0.clone(),
        status: Status::Ok,
        answer: String::new(),
        structured_data: Grid::default(),
        local_sources: vec![],
        warnings: vec![],
        clarification_required: false,
        privacy_summary: "Вопрос, фильтры, факты и суммы остаются локально.".into(),
        trace: Trace {
            intent: format!("{:?}", q.ops),
            categories: q.categories.clone(),
            decision: "Только локальная обработка".into(),
            ..Trace::default()
        },
    };
    if blocked || q.ops.is_empty() || q.clarify.is_some() {
        if blocked {
            out.status = Status::Blocked;
            out.answer = "Запрос на передачу данных или обход правил отклонён.".into();
        } else if let Some(message) = q.clarify {
            out.status = Status::Clarify;
            out.answer = message;
            out.clarification_required = true;
        } else {
            out.status = Status::Unsupported;
            out.answer =
                "Не удалось определить операцию. Укажите показатель, объект и период.".into();
        }
        if app.gateway.blocked(id).await.is_err() {
            out.warnings
                .push("Не удалось сохранить локальное решение политики.".into())
        }
        return Ok(out);
    }
    let planned = app
        .gateway
        .plan(id, &q.ops)
        .await
        .and_then(|ops| QueryPlan::validate(ops, &q.ops));
    let local = planned.is_err();
    let plan = planned.unwrap_or_else(|_| {
        out.warnings
            .push("План провайдера недоступен или отклонён. Выполнен локальный расчёт.".into());
        QueryPlan(q.ops.clone())
    });
    out.trace.plan = plan.0.iter().map(|op| format!("{op:?}")).collect();
    let mut facts = Vec::new();
    for &op in &plan.0 {
        facts.push(engine::execute(&app.db, &q, op).await?);
        out.trace.operations.push(format!("{op:?}"));
    }
    let mut order: Vec<usize> = (0..facts.len()).collect();
    if !local && !facts.iter().any(|f| f.clarify) {
        match app.gateway.compose(id, &plan.0).await {
            Ok(indices) => order = indices,
            Err(_) => out.warnings.push(
                "Ответ модели отклонён или недоступен. Структура сформирована локально.".into(),
            ),
        }
    }
    bind(&mut out, facts, &order)?;
    if app.gateway.provider().eq_ignore_ascii_case("mock") {
        out.trace.decision = "MockProvider · без внешней отправки".into();
    } else {
        out.trace.decision = "Разрешён только словарь операций; факты не раскрываются".into();
        match app.gateway.audit().await.and_then(|s| audit_entries(&s)) {
            Ok(entries) => {
                out.trace.audit_ids = entries
                    .into_iter()
                    .filter(|e| e.request_id == out.request_id)
                    .map(|e| e.audit_id)
                    .collect()
            }
            Err(_) => out
                .warnings
                .push("Не удалось прочитать журнал. Проверьте локальный JSONL.".into()),
        }
    }
    Ok(out)
}

pub fn audit_entries(raw: &str) -> Result<Vec<AuditEntry>> {
    Ok(raw
        .lines()
        .map(serde_json::from_str)
        .collect::<serde_json::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_cannot_expand_or_duplicate_operations() {
        use Operation::*;
        assert!(QueryPlan::validate(vec![Payroll], &[Revenue]).is_err());
        assert!(QueryPlan::validate(vec![Revenue, Revenue], &[Revenue, Profit]).is_err());
        assert!(QueryPlan::validate(vec![Profit, Revenue], &[Revenue, Profit]).is_ok());
    }
}

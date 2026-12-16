use crate::{App, model::*};
use anyhow::{Result, ensure};
use engine::{DisclosureGuard, DisclosureRisk, LocalFact, Operation, RequestScopedRef, SafeIntent};
use gateway::{Claim, Composition, Focus, GatewayCallStats, Goal, Presentation};
use rust_decimal::Decimal;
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

struct ValidatedResponse {
    order: Vec<usize>,
    claims: Vec<Claim>,
    presentation: Presentation,
}

impl ValidatedResponse {
    fn local_default(count: usize) -> Self {
        Self {
            order: (0..count).collect(),
            claims: vec![],
            presentation: Presentation::SummaryFirst,
        }
    }

    fn validate(composition: Composition, count: usize) -> Result<Self> {
        ensure!(
            composition.claims.len() == count
                && composition.order.len() == count
                && (0..count).all(|i| composition.order.contains(&i)),
            "Unknown or repeated fact"
        );
        Ok(Self {
            order: composition.order,
            claims: composition.claims,
            presentation: composition.presentation,
        })
    }
}

fn statement(fact: &LocalFact, claim: Claim) -> Result<String> {
    use Claim::*;
    let describe = |row: &Vec<String>| {
        fact.columns
            .iter()
            .zip(row)
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join("; ")
    };
    let text = match claim {
        Range | Peak | Low | Breakdown => {
            let col = fact
                .metric
                .ok_or_else(|| anyhow::anyhow!("missing metric"))?;
            let label = &fact.columns[col];
            let mut values = Vec::new();
            for row in &fact.rows {
                if row[col] != "не определено" {
                    values.push((row[col].parse::<Decimal>()?, row));
                }
            }
            if values.is_empty() {
                return Ok(fact.answer.clone());
            }
            let low = values.iter().min_by_key(|x| x.0).unwrap();
            let high = values.iter().max_by_key(|x| x.0).unwrap();
            let basis = fact.answer.lines().next().unwrap_or_default();
            let analysis = match claim {
                Range if values.len() > 1 => format!(
                    "{label} — диапазон в выборке: от {} до {}.",
                    low.1[col], high.1[col]
                ),
                Peak => format!("Максимум в выборке ({label}): {}.", describe(high.1)),
                Low => format!("Минимум в выборке ({label}): {}.", describe(low.1)),
                _ => fact
                    .rows
                    .iter()
                    .take(5)
                    .map(describe)
                    .collect::<Vec<_>>()
                    .join("\n"),
            };
            format!("{analysis}\n{basis}")
        }
        DueDate | Proof => match &fact.reminder {
            Some(opening) if claim == Proof => format!(
                "{opening} Просим оплатить долг или прислать подтверждение оплаты. Спасибо!"
            ),
            Some(opening) => {
                format!("{opening} Пожалуйста, сообщите планируемую дату оплаты. Спасибо!")
            }
            None => fact.answer.clone(),
        },
        First => match fact.rows.first() {
            Some(row) => format!("Первая запись: {}.\n{}", describe(row), fact.answer),
            None => fact.answer.clone(),
        },
        Coverage => format!("{}\nСтрок в выборке: {}.", fact.answer, fact.rows.len()),
        Sources => format!("{}\nОснование: {}.", fact.answer, fact.sources.join(", ")),
        Check => format!(
            "{}\nПеред использованием сверьте результат с исходными записями.",
            fact.answer
        ),
    };
    Ok(text)
}

fn bind(out: &mut LocalAnswer, mut facts: Vec<LocalFact>, plan: &ValidatedResponse) -> Result<()> {
    let mut answers = Vec::new();
    for (position, &i) in plan.order.iter().enumerate() {
        let fact = std::mem::take(&mut facts[i]);
        if fact.clarify {
            out.status = Status::Clarify;
            out.clarification_required = true;
        }
        if let Some(&claim) = plan.claims.get(position) {
            let text = statement(&fact, claim)?;
            out.trace.claims.push(BoundClaim {
                fact: i,
                predicate: format!("{claim:?}"),
                metric: fact.metric,
                statement: text.clone(),
            });
            answers.push(text);
        } else if !fact.answer.is_empty() {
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
        "Подача: {:?}. Локальных блоков: {}. Строк таблицы: {}.",
        plan.presentation,
        plan.order.len(),
        out.structured_data.rows.len()
    );
    let body = match plan.presentation {
        Presentation::SummaryFirst => answers.join("\n"),
        Presentation::TableFirst => {
            if out.structured_data.rows.is_empty() || answers.is_empty() {
                answers.join("\n")
            } else {
                format!(
                    "Таблица ({}; строк: {}).\n{}",
                    out.structured_data.columns.join(", "),
                    out.structured_data.rows.len(),
                    answers.join("\n")
                )
            }
        }
        Presentation::Steps => {
            if answers.len() > 1 {
                answers
                    .iter()
                    .enumerate()
                    .map(|(idx, line)| format!("{}. {line}", idx + 1))
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                answers.join("\n")
            }
        }
    };
    out.answer = if body.is_empty() {
        if out.structured_data.rows.is_empty() {
            "Нет данных по указанным условиям.".into()
        } else {
            format!("Найдено строк: {}.", out.structured_data.rows.len())
        }
    } else {
        body
    };
    Ok(())
}

pub async fn ask(
    app: &App,
    db: &sqlx::SqlitePool,
    gw: &gateway::Gateway,
    question: String,
) -> Result<LocalAnswer> {
    let id = Uuid::new_v4();
    let scoped_ref = RequestScopedRef::from_nonce(id.as_u128());
    let mut q = engine::parse(question, app.today);
    let blocked = engine::prohibited(&q.text);
    if !blocked && !q.ops.is_empty() && q.clarify.is_none() {
        engine::resolve(db, &mut q).await?;
    }
    let mut out = LocalAnswer {
        completed_at: None,
        elapsed: None,
        request_id: id.to_string(),
        trace_id: id.to_string(),
        question: q.raw.expose_local().clone(),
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
        llm: LlmMetrics {
            source: "local".into(),
            ..Default::default()
        },
    };
    let (provider_name, model_name, min_group) = {
        (
            gw.provider().to_owned(),
            gw.model().to_owned(),
            gw.min_group(),
        )
    };
    out.llm.provider = provider_name.clone();
    out.llm.model = model_name;
    let is_mock = provider_name.eq_ignore_ascii_case("mock");
    let intent = if blocked || q.ops.is_empty() || q.clarify.is_some() || q.missing_entity {
        None
    } else {
        SafeIntent::try_from_request(&q, scoped_ref).ok()
    };
    let Some(intent) = intent else {
        if blocked {
            out.status = Status::Blocked;
            out.answer = "Запрос на передачу данных или обход правил отклонён.".into();
        } else if q.missing_entity {
            out.status = Status::Ok;
            out.answer =
                "Контрагент с указанными данными в базе не найден; данные отсутствуют.".into();
            out.clarification_required = false;
            out.privacy_summary =
                "Поиск выполнен строго локально; во внешний шлюз ничего не передано.".into();
        } else if let Some(message) = q.clarify {
            out.status = Status::Clarify;
            out.answer = message;
            out.clarification_required = true;
        } else {
            out.status = Status::Unsupported;
            out.answer =
                "Не удалось определить операцию. Укажите показатель, объект и период.".into();
        }
        if gw.blocked(id).await.is_err() {
            out.warnings
                .push("Не удалось сохранить локальное решение политики.".into())
        }
        return Ok(out);
    };
    let goal = if q.count {
        Goal::Count
    } else if q.limit.is_some() {
        Goal::Rank
    } else if q.periods.len() > 1 {
        Goal::Compare
    } else {
        Goal::Result
    };
    let mut stats = GatewayCallStats::default();
    let planned = {
        gw.plan_with_context(id, intent.ops(), goal, &mut stats)
            .await
            .and_then(|(ops, focus)| Ok((QueryPlan::validate(ops, intent.ops())?, focus)))
    };
    let local = planned.is_err();
    let (plan, focus) = planned.unwrap_or_else(|_| {
        out.warnings
            .push("План провайдера недоступен или отклонён. Выполнен локальный расчёт.".into());
        (QueryPlan(intent.ops().to_vec()), Focus::Evidence)
    });
    if !local {
        out.trace.focus = format!("{focus:?}");
    }
    out.trace.plan = plan.0.iter().map(|op| format!("{op:?}")).collect();
    let mut facts = Vec::new();
    for &op in &plan.0 {
        facts.push(engine::execute(db, &q, &intent, op).await?);
        out.trace.operations.push(format!("{op:?}"));
    }
    let disclosure = {
        let mut scopes = app.scopes.lock().await;
        let outcome = DisclosureGuard::evaluate(&intent, &facts, &scopes, min_group);
        for scope in facts.iter().filter_map(|f| f.disclosure.scope_key.clone()) {
            scopes.push(scope);
        }
        if scopes.len() > 25 {
            let extra = scopes.len() - 25;
            scopes.drain(..extra);
        }
        outcome
    };
    match &disclosure {
        Ok(approved) => {
            out.privacy_summary = format!(
                "Вопрос, фильтры и значения остаются локально. Агрегат соответствует политике min_group>={} ({} участников).",
                approved.configured_min_group(),
                approved.min_group_size()
            );
        }
        Err(risk) => {
            out.privacy_summary = format!(
                "{} Во внешний шлюз передаётся только закрытый словарь операций.",
                risk.summary()
            );
        }
    }
    let mut response = ValidatedResponse::local_default(facts.len());
    let clarify = facts.iter().any(|f| f.clarify);
    if !local && !clarify {
        match gw
            .compose_with_context(id, &plan.0, goal, focus, &mut stats)
            .await
            .and_then(|c| ValidatedResponse::validate(c, facts.len()))
        {
            Ok(validated) => response = validated,
            Err(_) => out.warnings.push(
                "Ответ модели отклонён или недоступен. Структура сформирована локально.".into(),
            ),
        }
    }
    bind(&mut out, facts, &response)?;
    let answer_valid = !out.trace.claims.is_empty();
    let fallback = local || (!clarify && !answer_valid);
    let validated = u64::from(!local) + u64::from(answer_valid);
    let attempts = stats.attempts;
    out.llm = LlmMetrics {
        provider: provider_name.clone(),
        model: out.llm.model,
        latency_ms: stats.latency_ms,
        prompt_tokens: stats.prompt_tokens,
        completion_tokens: stats.completion_tokens,
        total_tokens: stats.total_tokens,
        network_calls: stats.network_calls,
        payload_verified: !local && answer_valid,
        source: if fallback {
            "fallback"
        } else if clarify {
            "local"
        } else if is_mock {
            "mock"
        } else {
            "model"
        }
        .into(),
        fallback,
        attempts,
        responses: stats.responses,
        validated,
        failures: attempts - validated,
        plan_valid: !local,
        answer_valid,
    };
    let policy_note = match disclosure {
        Ok(_) => "агрегат прошёл min_group",
        Err(DisclosureRisk::SmallGroup { .. }) => "малая группа < min_group",
        Err(DisclosureRisk::Concentration { .. }) => "концентрация участников",
        Err(DisclosureRisk::IndirectIdentification) => "риск косвенной идентификации",
        Err(DisclosureRisk::DifferencingRisk) => "риск вычитания срезов",
        Err(DisclosureRisk::DirectPiiPresent | DisclosureRisk::NotAggregate) => {
            "строго локальные данные"
        }
    };
    if is_mock {
        out.trace.decision = format!("MockProvider · без внешней отправки · {policy_note}");
    } else {
        out.trace.decision =
            format!("Разрешён только словарь операций; факты не раскрываются · {policy_note}");
        out.trace.audit_ids = stats.audit_ids;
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
    fn model_predicates_change_the_conclusion_without_changing_the_evidence() {
        let mut f = LocalFact::table(&["Период", "Выручка"], &["test"]);
        f.metric = Some(1);
        f.rows = vec![
            vec!["A".into(), "9.01".into()],
            vec!["B".into(), "12.40".into()],
        ];
        assert!(
            statement(&f, Claim::Peak)
                .unwrap()
                .contains("Период: B; Выручка: 12.40")
        );
        assert!(
            statement(&f, Claim::Low)
                .unwrap()
                .contains("Период: A; Выручка: 9.01")
        );
        assert!(
            statement(&f, Claim::Range)
                .unwrap()
                .contains("от 9.01 до 12.40")
        );
        f.metric = None;
        assert!(statement(&f, Claim::Range).is_err());
    }
    #[test]
    fn model_cannot_expand_or_duplicate_operations() {
        use Operation::*;
        assert!(QueryPlan::validate(vec![Payroll], &[Revenue]).is_err());
        assert!(QueryPlan::validate(vec![Revenue, Revenue], &[Revenue, Profit]).is_err());
        assert!(QueryPlan::validate(vec![Profit, Revenue], &[Revenue, Profit]).is_ok());
    }

    #[test]
    fn composition_validation_rejects_bad_indices_and_applies_presentation() {
        assert!(
            ValidatedResponse::validate(
                Composition {
                    order: vec![0, 0],
                    claims: vec![Claim::Coverage; 2],
                    presentation: Presentation::SummaryFirst,
                },
                2
            )
            .is_err()
        );
        let valid = ValidatedResponse::validate(
            Composition {
                order: vec![1, 0],
                claims: vec![Claim::First; 2],
                presentation: Presentation::Steps,
            },
            2,
        )
        .unwrap();
        let mut out = LocalAnswer {
            completed_at: None,
            elapsed: None,
            request_id: "r".into(),
            question: "q".into(),
            status: Status::Ok,
            answer: String::new(),
            structured_data: Grid::default(),
            local_sources: vec![],
            warnings: vec![],
            clarification_required: false,
            privacy_summary: String::new(),
            trace_id: "r".into(),
            trace: Trace::default(),
            llm: LlmMetrics::default(),
        };
        let mut f1 = LocalFact::table(&["Показатель"], &["T1"]);
        f1.answer = "Первый".into();
        f1.rows = vec![vec!["1".into()]];
        let mut f2 = LocalFact::table(&["Показатель"], &["T2"]);
        f2.answer = "Второй".into();
        f2.rows = vec![vec!["2".into()]];
        bind(&mut out, vec![f1, f2], &valid).unwrap();
        assert_eq!(
            out.answer,
            "1. Первая запись: Показатель: 2.\nВторой\n2. Первая запись: Показатель: 1.\nПервый"
        );
        assert!(out.trace.binding.contains("Steps"));
    }
}

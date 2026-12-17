use crate::{
    App,
    model::*,
    pipeline::{self, ValidatedResponse},
};
use anyhow::{Result, ensure};
use engine::{
    Group, LocalFact,
    Operation::*,
    Request, RequestScopedRef,
    dialogue::{Context, resolve_turn},
    plan::{self, Branch, Obligation, Step, Unit},
};
use gateway::{Claim, Focus, Gateway, GatewayCallStats, Goal};
use rust_decimal::Decimal;
use sqlx::SqlitePool;
use uuid::Uuid;

pub async fn answer(
    app: &App,
    db: &SqlitePool,
    gw: &Gateway,
    text: &str,
    prior: Option<&Context>,
) -> (LocalAnswer, Option<Context>) {
    let id = Uuid::new_v4();
    let mut root = engine::parse(text.to_owned(), app.today);
    let mut out = pipeline::initial(&root, id, gw);
    out.trace.execution = "SKIPPED".into();
    out.trace.validation = "NOT_REQUESTED".into();
    out.trace.security = "LOCAL".into();
    if root.semantic.blocked {
        pipeline::stop(&mut out, root, id, gw).await;
        out.trace.security = "BLOCKED".into();
        return (out, None);
    }
    let requests = match resolve_turn(root.clone(), prior) {
        Ok(v) => v,
        Err(msg) => {
            root.clarify = Some(msg);
            pipeline::stop(&mut out, root, id, gw).await;
            return (out, None);
        }
    };
    match execute(app, db, gw, requests, id, &mut out).await {
        Ok(ctx) => (out, ctx),
        Err(_) => {
            out.status = Status::Partial;
            out.trace.coverage = "ERROR".into();
            out.trace.execution = "ERROR".into();
            out.answer="Не удалось проверить исходные записи. Проверьте структуру базы, уникальность ключей и заполнение числовых полей.".into();
            out.sections.clear();
            out.structured_data = Grid::default();
            (out, None)
        }
    }
}

async fn execute(
    app: &App,
    db: &SqlitePool,
    gw: &Gateway,
    requests: Vec<Request>,
    id: Uuid,
    out: &mut LocalAnswer,
) -> Result<Option<Context>> {
    let mut context = Context {
        requests: requests.clone(),
        keys: vec![],
    };
    let mut branches = vec![];
    let cost: usize = requests
        .iter()
        .map(|q| q.ops.len() * q.periods.len().max(1))
        .sum();
    if requests.len() > 8 || cost > 24 || requests.iter().any(|q| q.periods.len() > 12) {
        out.status = Status::Unsupported;
        out.trace.coverage = "UNSUPPORTED".into();
        out.answer =
            "Слишком много расчётов для одного запроса. Разделите его по периодам или показателям."
                .into();
        return Ok(None);
    }
    for mut q in requests {
        if !q.semantic.blocked && !q.ops.is_empty() && q.clarify.is_none() {
            engine::resolve(db, &mut q).await?
        }
        if q.semantic.blocked || q.clarify.is_some() || q.missing_entity || q.ops.is_empty() {
            let pending = q.semantic.ambiguous_profit && context.requests.len() == 1;
            pipeline::stop(out, q, id, gw).await;
            return Ok(pending.then_some(context));
        }
        for warning in &q.unsupported {
            if !out.trace.unsupported.contains(warning) {
                out.trace.unsupported.push(warning.clone());
            }
        }
        for category in &q.categories {
            if !out.trace.categories.contains(category) {
                out.trace.categories.push(category.clone());
            }
        }
        branches.push(Branch::authorize(
            q,
            RequestScopedRef::from_nonce(id.as_u128()),
        )?);
    }
    out.trace.plan = branches
        .iter()
        .flat_map(|b| b.steps.iter().map(|s| format!("{:?}", s.op)))
        .collect();
    out.trace.intent = out.trace.plan.join(", ");
    ensure!(plan::check_keys(db, &branches).await?);
    let mut empty = 0;
    let mut parts = vec![];
    for (index, branch) in branches.iter().enumerate() {
        let q = &branch.request;
        let mut section = Section {
            title: match q.semantic.group {
                Group::ItemWarehouse => "Складские риски",
                Group::Reason => "Обращения",
                _ if q.ops.contains(&Debt) => "Задолженность",
                _ if q.ops.contains(&Orders) && !q.ops.contains(&Revenue) => "Заказы",
                Group::Period | Group::Customer => "Продажи",
                _ => "Результат",
            }
            .into(),
            ..Default::default()
        };
        let mut facts = vec![];
        for step in &branch.steps {
            let mut fact = branch.run(db, step.op).await?;
            out.trace.operations.push(format!("{:?}", step.op));
            if fact.clarify {
                out.status = Status::Clarify;
                out.clarification_required = true;
                out.trace.coverage = "NEEDS_CLARIFICATION".into();
                out.answer = fact.answer;
                out.sections.clear();
                return Ok(None);
            }
            if fact.matched == Some(0) && !fact.incomplete {
                empty += 1;
            }
            if let Some(s) = &fact.selection
                && branches.len() == 1
                && branch.steps.len() == 1
                && s.keys.len() <= 1000
            {
                context.keys = s.keys.clone();
            }
            verify(index, q, step, &mut fact, &mut section, &mut out.trace);
            facts.push(fact);
        }
        let mut scopes = app.scopes.lock().await;
        if let Err(risk) =
            engine::DisclosureGuard::evaluate(&branch.permit, &facts, &scopes, gw.min_group())
        {
            out.privacy_summary = format!("{} Значения остаются на устройстве.", risk.summary());
        }
        scopes.extend(facts.iter().filter_map(|f| f.disclosure.scope_key.clone()));
        let excess = scopes.len().saturating_sub(25);
        scopes.drain(..excess);
        drop(scopes);
        let response = ValidatedResponse::local_default(facts.len());
        let required: Vec<_> = facts
            .iter()
            .filter(|f| !f.rows.is_empty())
            .flat_map(|f| f.columns.iter().cloned())
            .collect();
        if !section.summary.is_empty() && facts.iter().all(|f| f.answer.is_empty()) {
            facts[0].answer = std::mem::take(&mut section.summary).trim().to_owned();
        }
        pipeline::bind(out, facts, &response, &q.ops)?;
        if required
            .iter()
            .any(|c| !out.structured_data.columns.contains(c))
        {
            out.trace
                .unsupported
                .push("Не удалось совместить все поля раздела.".into());
        }
        if !section.summary.is_empty() {
            out.answer.push_str(&section.summary);
        }
        section.summary = out.answer.clone();
        if branches.len() > 1 {
            section.grid = std::mem::take(&mut out.structured_data);
            parts.push(format!("{}\n{}", section.title, section.summary));
        }
        out.sections.push(section);
    }
    if !parts.is_empty() {
        out.answer = parts.join("\n\n");
    }
    out.trace.execution = "OK".into();
    let missing = out.trace.obligations.iter().any(|o| !o.satisfied);
    out.trace.coverage = if empty == out.trace.plan.len() && out.trace.unsupported.is_empty() {
        out.answer =
            "По указанным условиям записей не найдено. Рассчитать показатели невозможно.".into();
        out.structured_data = Grid::default();
        out.sections.clear();
        "NO_DATA"
    } else if missing || empty > 0 || !out.trace.unsupported.is_empty() {
        out.status = Status::Partial;
        if empty > 0 {
            out.warnings
                .push("Для части показателей записей нет.".into());
        }
        for reason in &out.trace.unsupported {
            if !out.warnings.contains(reason) {
                out.warnings.push(reason.clone());
            }
        }
        "PARTIAL"
    } else {
        "COMPLETE"
    }
    .into();
    if out.trace.coverage == "COMPLETE" && branches.len() == 1 {
        let q = &branches[0].request;
        let op = if q.semantic.recommend && q.ops.contains(&Messages) {
            Some(Messages)
        } else if q.semantic.explain && q.ops.contains(&Margin) && q.periods.len() == 2 {
            Some(Margin)
        } else if q.semantic.goals.conclusion && q.semantic.goals.share && q.ops.contains(&Debt) {
            Some(Debt)
        } else {
            None
        };
        if let Some(op) = op {
            review(gw, id, op, out).await;
        }
        return Ok(Some(context));
    }
    Ok(None)
}

async fn review(gw: &Gateway, id: Uuid, op: engine::Operation, out: &mut LocalAnswer) {
    let mut stats = GatewayCallStats::default();
    let method=gw.compose_with_goals(id,&[op],&[Goal::Review],Focus::Evidence,&mut stats).await.and_then(|candidate|{
        let [claim]=candidate.claims.as_slice() else {anyhow::bail!("schema_mismatch")};
        let text=match (op,*claim){
            (Debt,Claim::Aging)=>"Проверка риска: сопоставьте сроки оплаты с датами платежей. Отделите просроченную часть долга от счетов, срок которых ещё не наступил.".to_owned(),
            (Debt,Claim::StressTest)=>{
                let selected=out.sections[0].metrics.iter().find(|m|m.kind=="selected_sum"&&m.unit=="₽").ok_or_else(||anyhow::anyhow!("missing measure"))?.value.parse::<Decimal>()?;
                format!("Сценарий: если все выбранные платежи задержатся, поступления до их получения будут ниже плана на {selected:.2} ₽. Это оценка риска, а не прогноз.")
            }
            (Margin,Claim::PriceMix)=>"Гипотеза для проверки: изменился состав продаж. Сравните маржу одних и тех же товаров в обоих периодах при одинаковых весах.".into(),
            (Margin,Claim::UnitCost)=>"Гипотеза для проверки: изменилась себестоимость. Сопоставьте закупочные цены одинаковых товаров на даты продаж. Текущего прайс-листа для этого недостаточно.".into(),
            (Messages,Claim::Prevention)=>"Рекомендация: начните с самой частой причины. Сравните число повторных жалоб на 100 доставок до и после изменения процесса.".into(),
            (Messages,Claim::FollowUp)=>"Рекомендация: свяжитесь с заявителями после решения проблемы и проверьте, сколько обращений пришлось открыть повторно.".into(),
            _=>anyhow::bail!("unknown_predicate"),
        };
        Ok((*claim,text))
    });
    let ok = method.is_ok();
    out.trace.validation = if ok { "VALIDATED" } else { "REJECTED" }.into();
    out.trace.security = if stats.network_calls > 0 {
        "TYPED_ONLY"
    } else {
        "LOCAL"
    }
    .into();
    out.trace.decision =
        "Проверка метода по одноразовой ссылке. Вопрос, история и показатели остаются локально."
            .into();
    out.trace.audit_ids = stats.audit_ids;
    out.trace.fallback_used = !ok;
    out.llm = LlmMetrics {
        provider: gw.provider().to_owned(),
        model: gw.model().to_owned(),
        costs_rub: stats.costs_rub.iter().filter_map(|n| n.as_f64()).collect(),
        latency_ms: stats.latency_ms,
        prompt_tokens: stats.prompt_tokens,
        completion_tokens: stats.completion_tokens,
        total_tokens: stats.total_tokens,
        network_calls: stats.network_calls,
        attempts: stats.attempts,
        responses: stats.responses,
        payload_verified: ok,
        validated: u64::from(ok),
        failures: stats.attempts - u64::from(ok),
        plan_valid: false,
        answer_valid: ok,
        fallback: !ok,
        source: if !ok {
            "fallback"
        } else if gw.provider() == "mock" {
            "mock"
        } else {
            "model"
        }
        .into(),
    };
    match method {
        Ok((claim, text)) => {
            out.trace.relation = "Verification".into();
            out.trace.claims.push(BoundClaim {
                fact: out
                    .trace
                    .operations
                    .iter()
                    .position(|v| v == &format!("{op:?}"))
                    .unwrap(),
                predicate: format!("{claim:?}"),
                metric: None,
                statement: text.clone(),
            });
            out.answer.push('\n');
            out.answer.push_str(&text);
            out.sections[0].summary = out.answer.clone();
        }
        Err(e) => {
            let code = gateway::classify_error(&e);
            out.trace.failure_stage = Some("Review".into());
            out.trace.http_status = gateway::extract_http_status(&e);
            out.trace.rejection_reason = Some(code.into());
            out.warnings.push(format!(
                "{} Показан локальный расчёт без предложения модели.",
                gateway::safe_error_message(code, out.trace.http_status)
            ));
        }
    }
}

fn verify(
    index: usize,
    q: &Request,
    step: &Step,
    f: &mut LocalFact,
    section: &mut Section,
    trace: &mut Trace,
) {
    use Obligation::*;
    use engine::Group as Dimension;
    let issue = pipeline::validate_fact(q, step.op, f);
    if let Some(reason) = issue {
        trace.unsupported.push(reason.into());
    }
    let selection = f.selection.as_ref().filter(|_| !f.incomplete);
    if issue.is_none() && !f.rows.is_empty() {
        if step.op == Stock && q.semantic.filtered() {
            f.answer = format!(
                "Найдено позиций: {}. На конец дня {}.",
                f.matched.unwrap_or(f.rows.len()),
                f.rows[0][0]
            );
        } else if q.semantic.group == Dimension::Period
            && matches!(
                step.op,
                Revenue | Average | Profit | Trend | Margin | Markup
            )
            && !(step.op == Margin && q.semantic.explain)
        {
            f.answer = if f.rows.len() == 1 {
                f.answer.lines().next().unwrap_or_default().into()
            } else {
                String::new()
            };
        } else if matches!(step.op, Margin | Revenue | Profit) && selection.is_some() {
            f.answer = format!(
                "Период: {}. Клиентов в рейтинге: {}.",
                f.rows[0][0],
                f.rows.len()
            );
        }
    }
    let mut explained = false;
    let mut ratio = false;
    let mut additive = false;
    if let Some(s) = selection {
        let unit = match s.unit {
            Unit::Rubles => "₽",
            Unit::Count => "шт.",
            Unit::Quantity => "ед.",
            Unit::Percent => "%",
        };
        additive = matches!(s.unit, Unit::Rubles | Unit::Count)
            && matches!(
                q.semantic.aggregate,
                engine::Aggregate::Sum | engine::Aggregate::Count
            );
        let mut record = |kind: &str, value: String, unit: &str| {
            section.metrics.push(Measure {
                kind: kind.into(),
                value,
                unit: unit.into(),
            })
        };
        record("matched", s.matched.to_string(), "шт.");
        if additive && s.matched > 0 {
            record("selected_sum", s.shown_sum.normalize().to_string(), unit);
            if q.semantic.goals.selected_sum && step.op != Debt {
                section.summary.push_str(&format!(
                    "\nСумма по выбранным позициям: {:.2} {unit}.",
                    s.shown_sum
                ));
            }
            if q.semantic.goals.total || q.semantic.goals.share {
                record("population_sum", s.total.normalize().to_string(), unit);
                if q.semantic.filtered() {
                    section
                        .summary
                        .push_str(&format!("\nОбщая сумма до отбора: {:.2} {unit}.", s.total));
                }
            }
            if q.semantic.goals.share
                && s.total > Decimal::ZERO
                && let Some(p) = s.share()
            {
                ratio = true;
                let rounded = p.round_dp_with_strategy(
                    2,
                    rust_decimal::RoundingStrategy::MidpointAwayFromZero,
                );
                record("share", format!("{rounded:.2}"), "%");
                section.summary.push_str(&format!(
                    "\nНа выбранные позиции приходится {rounded:.2}% общей суммы."
                ));
                if q.semantic.goals.conclusion {
                    let concentration = if p > Decimal::from(50) {
                        "больше половины"
                    } else if p == Decimal::from(50) {
                        "половина"
                    } else {
                        "меньше половины"
                    };
                    section.summary.push_str(&format!(
                        " Это {concentration} всей суммы при {} из {} участников.",
                        s.keys.len(),
                        s.population
                    ));
                    if step.op == Debt {
                        section
                            .summary
                            .push_str(" По одной доле нельзя судить о вероятности неплатежа.");
                    }
                    explained = true;
                }
            }
        }
        if q.semantic.explain && matches!(step.op, Profit | Margin) && !f.rows.is_empty() {
            section.summary.push_str(if step.op==Profit{"\nКритерий — вклад в валовую прибыль: выручка за вычетом себестоимости. Косвенные расходы не учтены."}else{"\nКритерий — валовая прибыль на рубль выручки. Высокая маржа не гарантирует большую сумму прибыли."});
            explained = true;
        }
    }
    if q.semantic.group == Dimension::Period
        && f.rows.len() == 2
        && q.periods_for(step.op).len() == 2
        && let Some(j) = f.metric
        && let (Ok(a), Ok(b)) = (
            f.rows[0][j].parse::<Decimal>(),
            f.rows[1][j].parse::<Decimal>(),
        )
    {
        let direction = if b > a {
            "рост"
        } else if b < a {
            "снижение"
        } else {
            "без изменений"
        };
        let delta = f
            .columns
            .iter()
            .position(|c| c.starts_with("Изменение"))
            .map(|k| f.rows[1][k].as_str())
            .unwrap_or("—");
        section.summary.push_str(&format!(
            "\n{}: {direction}, с {} до {}. Изменение: {delta}.",
            f.columns[j], f.rows[0][j], f.rows[1][j]
        ));
        explained = true;
    }
    for &need in &step.required {
        let has = |prefix: &str| f.columns.iter().any(|c| c.starts_with(prefix));
        let ok = issue.is_none()
            && f.matched != Some(0)
            && match need {
                Metric => !f.rows.is_empty() || !f.answer.is_empty(),
                Group => match q.semantic.group {
                    Dimension::Customer => {
                        has("Контрагент") || has("Клиент") || q.is_count(step.op)
                    }
                    Dimension::ItemWarehouse => has("Склад") && has("Товар"),
                    Dimension::Reason => has("Проблема"),
                    _ => has("Период") || has("Дата"),
                },
                Period => !f.rows.is_empty() || q.is_count(step.op),
                Having => selection.is_some(),
                Sort => f.metric.is_some() || step.op == Largest,
                Limit => f.rows.len() <= q.limit.unwrap_or(usize::MAX),
                Count => selection.is_some() || q.is_count(step.op) && !f.rows.is_empty(),
                SelectedSum | Total => additive,
                Share => ratio,
                Fields => {
                    (!q.semantic.phone || has("Телефон"))
                        && (!q.semantic.email || has("Электронная почта"))
                }
                Explanation => {
                    explained || q.semantic.group == Dimension::Reason && has("Проблема")
                }
                Recommendation => has("Рекомендация"),
                Reference => selection.is_some_and(|s| {
                    s.keys.iter().all(|k| q.semantic.selected.contains(k))
                        && s.matched == q.semantic.selected.len()
                }),
                Cost => has("Себестоимость"),
                Comparison => f.rows.len() >= 2 && has("Изменение"),
            };
        trace.obligations.push(ObligationCheck {
            branch: index,
            operation: format!("{:?}", step.op),
            requirement: format!("{need:?}"),
            satisfied: ok,
        });
        if !ok && issue.is_none() && f.matched != Some(0) {
            f.warnings.push(
                match need {
                    Share => {
                        "Невозможно подтвердить долю: нужна ненулевая база и одинаковые единицы."
                    }
                    Reference => "Исходная выборка изменилась. Выполните исходный запрос повторно.",
                    Explanation => "Данные не подтверждают запрошенное объяснение.",
                    Fields => "Не все запрошенные поля доступны для этой выборки.",
                    _ => "Часть условий запроса не подтверждена.",
                }
                .into(),
            );
        }
    }
}

use crate::{App, model::*};
use anyhow::{Result, ensure};
use engine::{DisclosureGuard, DisclosureRisk, LocalFact, Operation, RequestScopedRef, SafeIntent};
use gateway::{Claim, Composition, Focus, GatewayCallStats, Goal, Presentation, Relation};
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

pub(crate) struct ValidatedResponse {
    order: Vec<usize>,
    claims: Vec<Claim>,
    presentation: Presentation,
    relation: Relation,
}

impl ValidatedResponse {
    pub(crate) fn local_default(count: usize) -> Self {
        Self {
            order: (0..count).collect(),
            claims: vec![],
            presentation: Presentation::SummaryFirst,
            relation: if count > 1 {
                Relation::CompareMetrics
            } else {
                Relation::SingleSummary
            },
        }
    }

    pub(crate) fn validate(composition: Composition, count: usize) -> Result<Self> {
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
            relation: composition.relation,
        })
    }
}

fn statement(fact: &LocalFact, claim: Claim) -> Result<String> {
    use Claim::*;
    if fact.matched == Some(0) && !fact.incomplete && !fact.clarify {
        return Ok("По указанным условиям записей не найдено.".into());
    }
    let describe = |row: &Vec<String>| {
        fact.columns
            .iter()
            .zip(row)
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join("; ")
    };
    let text = match claim {
        Aging | StressTest | PriceMix | UnitCost => {
            anyhow::bail!("review requires a typed local measure")
        }
        Prevention | FollowUp => {
            let Some(top) = fact.rows.first() else {
                return Ok(fact.answer.clone());
            };
            let action = if claim == Prevention {
                top.get(2)
                    .ok_or_else(|| anyhow::anyhow!("missing action"))?
                    .as_str()
            } else {
                "Связаться с заявителями и проверить результат после обработки обращения."
            };
            format!("{}\n{}: {action}", fact.answer, top[0])
        }
        Efficiency => fact.answer.clone(),
        EfficiencyBasis => format!(
            "{} Критерий: валовая прибыль / выручка × 100%.",
            fact.answer
        ),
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
            if values.len() == 1 {
                // Single-row metrics already have a concise, non-repetitive summary in fact.answer.
                return Ok(if fact.answer.is_empty() {
                    describe(values[0].1)
                } else {
                    fact.answer.clone()
                });
            }
            let low = values.iter().min_by_key(|x| x.0).unwrap();
            let high = values.iter().max_by_key(|x| x.0).unwrap();
            let basis = fact.answer.lines().next().unwrap_or_default();
            let analysis = match claim {
                Range => format!(
                    "{label} — диапазон в выборке: от {} до {}.",
                    low.1[col], high.1[col]
                ),
                Peak => format!("Максимум в выборке ({label}): {}.", describe(high.1)),
                Low => format!("Минимум в выборке ({label}): {}.", describe(low.1)),
                Breakdown => fact
                    .rows
                    .iter()
                    .take(5)
                    .map(describe)
                    .collect::<Vec<_>>()
                    .join("\n"),
                _ => unreachable!(),
            };
            if basis.is_empty() || matches!(claim, Breakdown) {
                analysis
            } else {
                format!("{analysis}\n{basis}")
            }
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
        ConcentrationDriver
        | ScenarioSensitivity
        | CostStructure
        | CounterfactualVariance
        | BaselineShift
        | InventoryCoverage
        | NextStepNarrow => fact.answer.clone(),
    };
    Ok(text)
}

fn unit_tag(u: engine::ColumnUnit) -> String {
    match u {
        engine::ColumnUnit::Text => "text",
        engine::ColumnUnit::Rubles => "rubles",
        engine::ColumnUnit::Percent => "percent",
        engine::ColumnUnit::PercentPoints => "percent_points",
        engine::ColumnUnit::Count => "count",
        engine::ColumnUnit::Quantity => "quantity",
        engine::ColumnUnit::Date => "date",
    }
    .into()
}

fn merge_grid(
    grid: &mut Grid,
    fact_cols: Vec<String>,
    fact_units: Vec<engine::ColumnUnit>,
    fact_details: Vec<usize>,
    fact_rows: Vec<Vec<String>>,
) {
    if fact_cols.is_empty() || fact_rows.is_empty() {
        return;
    }
    let unit_tags: Vec<String> = fact_units.into_iter().map(unit_tag).collect();
    if grid.columns.is_empty() {
        grid.columns = fact_cols;
        grid.column_units = unit_tags;
        grid.detail_columns = fact_details;
        grid.rows.extend(fact_rows);
        return;
    }
    if grid.columns == fact_cols {
        grid.rows.extend(fact_rows);
        return;
    }
    if grid.columns.iter().chain(&fact_cols).any(|c| {
        matches!(
            c.as_str(),
            "Контрагент" | "Менеджер" | "Склад" | "Товар" | "Группа" | "Организация"
        )
    }) {
        return;
    }
    // Keep independently scoped measures on their own dates, even for one-row facts.
    let dated = grid.columns[0] == "Период" && fact_cols[0] == "Период";
    if dated && grid.rows.len() == 1 && fact_rows.len() == 1 && grid.rows[0][0] != fact_rows[0][0] {
        let mut row = vec!["—".to_owned(); grid.columns.len()];
        row[0] = fact_rows[0][0].clone();
        row.extend(fact_rows.into_iter().next().unwrap().into_iter().skip(1));
        for (idx, col) in fact_cols.into_iter().enumerate().skip(1) {
            grid.columns.push(col);
            if !grid.column_units.is_empty() {
                grid.column_units
                    .push(unit_tags.get(idx).cloned().unwrap_or_else(|| "text".into()));
            }
        }
        grid.rows[0].resize(grid.columns.len(), "—".into());
        grid.rows.push(row);
        grid.rows.sort_by(|a, b| a[0].cmp(&b[0]));
        return;
    }
    if grid.rows.len() == 1 && fact_rows.len() == 1 {
        let skip = usize::from(dated);
        for (idx, (col, val)) in fact_cols
            .into_iter()
            .zip(fact_rows.into_iter().next().unwrap())
            .enumerate()
            .skip(skip)
        {
            if !grid.columns.contains(&col) {
                grid.columns.push(col);
                if !grid.column_units.is_empty() {
                    grid.column_units
                        .push(unit_tags.get(idx).cloned().unwrap_or_else(|| "text".into()));
                }
                grid.rows[0].push(val);
            }
        }
        return;
    }
    // A period alone cannot identify rows of a grouped series.
    if dated && grid.rows.len() == fact_rows.len() {
        let by_period: std::collections::BTreeMap<_, _> =
            fact_rows.iter().map(|r| (&r[0], r)).collect();
        if by_period.len() != grid.rows.len()
            || grid
                .rows
                .iter()
                .map(|r| &r[0])
                .collect::<std::collections::BTreeSet<_>>()
                != by_period.keys().copied().collect()
        {
            return;
        }
        for (idx, col) in fact_cols.iter().enumerate().skip(1) {
            grid.columns.push(col.clone());
            if !grid.column_units.is_empty() {
                grid.column_units
                    .push(unit_tags.get(idx).cloned().unwrap_or_else(|| "text".into()));
            }
        }
        for dst in &mut grid.rows {
            dst.extend_from_slice(&by_period[&dst[0]][1..]);
        }
    }
}

pub(crate) fn bind(
    out: &mut LocalAnswer,
    mut facts: Vec<LocalFact>,
    plan: &ValidatedResponse,
    ops: &[Operation],
) -> Result<()> {
    let mut answers = Vec::new();
    for (position, &i) in plan.order.iter().enumerate() {
        let fact = std::mem::take(&mut facts[i]);
        if fact.clarify {
            out.status = Status::Clarify;
            out.clarification_required = true;
        }
        if let Some(&claim) = plan.claims.get(position) {
            let mut text = statement(&fact, claim)?;
            if matches!(claim, Claim::Breakdown)
                && (fact.answer.starts_with("Найдено позиций:")
                    || fact.answer.starts_with("Эффектив"))
            {
                text = format!("{}\n{text}", fact.answer.lines().next().unwrap_or_default());
            }
            out.trace.claims.push(BoundClaim {
                fact: i,
                predicate: format!("{claim:?}"),
                metric: fact.metric,
                statement: text.clone(),
            });
            if !text.is_empty() && !answers.contains(&text) {
                answers.push(text);
            }
        } else if !fact.answer.is_empty() && !answers.contains(&fact.answer) {
            answers.push(fact.answer.clone());
        }
        for w in fact.warnings {
            if !out.warnings.contains(&w) {
                out.warnings.push(w);
            }
        }
        for source in fact.sources {
            if !out.local_sources.contains(&source) {
                out.local_sources.push(source)
            }
        }
        merge_grid(
            &mut out.structured_data,
            fact.columns,
            fact.column_units,
            fact.detail_columns,
            fact.rows,
        );
    }
    let has_orders = ops.contains(&Operation::Orders);
    let has_realizations = ops.iter().any(|op| {
        matches!(
            op,
            Operation::Revenue | Operation::Average | Operation::Profit
        )
    });
    if has_orders && has_realizations && !out.clarification_required && answers.len() > 1 {
        answers.push(
            "Примечание: выручка и средний чек рассчитаны по проведённым реализациям, а количество заказов — по проведённым заказам клиентов за указанный период."
                .into(),
        );
    }
    out.trace.relation = format!("{:?}", plan.relation);
    out.trace.binding = format!(
        "Подача: {:?} ({:?}). Локальных блоков: {}. Строк таблицы: {}.",
        plan.presentation,
        plan.relation,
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

pub(crate) fn validate_fact(
    q: &engine::Request,
    op: Operation,
    f: &LocalFact,
) -> Option<&'static str> {
    use engine::{Group, Operation::*};
    let ir = &q.semantic;
    let has = |prefix: &str| f.columns.iter().any(|c| c.starts_with(prefix));
    if f.incomplete {
        return Some("Недостаточно данных для расчёта всех показателей.");
    }
    if f.clarify || f.matched == Some(0) && f.rows.is_empty() {
        return None;
    }
    let periods = q.periods_for(op);
    if f.rows.iter().any(|r| r.len() != f.columns.len()) {
        return Some("Не все поля заполнены.");
    }
    if op == Stock
        && !q.is_count(Stock)
        && !ir.goals.count
        && (!has("Товар")
            || !has("Склад")
            || !has("Остаток")
            || f.rows.iter().any(|r| {
                if periods.is_empty() {
                    r[0] != q.today.to_string()
                } else {
                    !periods.iter().any(|p| p.1 == r[0])
                }
            }))
    {
        return Some("Не подтверждён складской срез.");
    }
    if op == Orders
        && ir.group == Group::Customer
        && (!has("Клиент")
            || has("Заказ") && has("Дата")
            || ir.phone && !has("Телефон")
            || ir.email && !has("Электронная почта")
            || f.metric.is_none()
            || f.matched.is_none())
    {
        return Some("Не подтверждено ранжирование по клиентам или отсутствуют контактные поля.");
    }
    if op == Messages
        && ir.group == Group::Reason
        && (!has("Проблема")
            || !has("Обращений")
            || ir.recommend
                && (!has("Рекомендация")
                    || f.rows.iter().any(|r| r.last().is_none_or(String::is_empty))))
    {
        return Some("Не все причины или меры представлены.");
    }
    if matches!(op, Revenue | Profit | Average | Margin | Markup | Trend)
        && ir.group == Group::Period
    {
        let label = match op {
            Revenue => "Выручка",
            Profit => "Валовая прибыль",
            Average => "Средний чек",
            Margin => "Маржинальность",
            Markup => "Наценка",
            _ => "Период",
        };
        if !has(label)
            || op == Profit && ir.cost && !has("Себестоимость")
            || periods.len() > 1
                && (!has("Изменение")
                    || op == Margin && ir.explain && !f.answer.to_lowercase().contains("эффектив"))
        {
            return Some("Не подтверждены все финансовые показатели и выводы.");
        }
        if !q.text.contains("по месяц")
            && !q.text.contains("помесяч")
            && periods.iter().any(|(a, b)| {
                !f.rows
                    .iter()
                    .any(|r| r[0] == format!("{a} — {b}") || r[0] == a[..7] && a[..7] == b[..7])
            })
        {
            return Some("Сравнение неполное: проверьте наличие записей за каждый период.");
        }
        if f.rows.iter().flatten().any(|v| v == "не определено") {
            return Some("Часть показателей не определена: нулевой знаменатель.");
        }
        if periods.len() == 2 && f.rows.len() == 2 && f.metric == Some(1) {
            for j in 1..f.columns.len() {
                if !f.columns[j].starts_with("Изменение") {
                    continue;
                }
                let k = if f.columns[j - 1].starts_with("Количество") {
                    1
                } else {
                    j - 1
                };
                let parse = |s: &str| s.split_whitespace().next()?.parse::<Decimal>().ok();
                let (Some(a), Some(b), Some(d)) = (
                    parse(&f.rows[0][k]),
                    parse(&f.rows[1][k]),
                    parse(&f.rows[1][j]),
                ) else {
                    return Some("Не подтверждена динамика показателей.");
                };
                let delta = &f.rows[1][j];
                if (b - a - d).abs() > Decimal::new(1, 2)
                    || !delta.contains('%') && !delta.contains("не определён")
                    || op == Margin && !delta.contains("п.п.")
                {
                    return Some("Не подтверждены единицы или значения изменения.");
                }
            }
        }
    }
    if matches!(op, Stock | Orders | Debt | Messages)
        && periods.len() <= 1
        && let Some(n) = f.matched
        && !(op == Orders && q.is_count(op) && ir.group != Group::Customer)
        && !(op == Stock
            && (q.is_count(Stock) || ir.goals.count)
            && q.limit.is_none()
            && has("Количество позиций"))
        && !(op == Debt && ir.customer_orders_debt_join)
    {
        if f.rows.len() != n.min(q.limit.unwrap_or(n)) {
            return Some("Количество строк не соответствует отбору и лимиту.");
        }
        if !(ir.revenue_cohort && op == Debt)
            && (ir.filtered() || ir.sort.is_some() || q.limit.is_some())
            && let Some(j) = f.metric
        {
            let mut prior = None;
            for row in &f.rows {
                let Some(v) = row.get(j).and_then(|v| v.parse::<Decimal>().ok()) else {
                    return Some("Нет значения для отбора.");
                };
                if !ir.accepts(v)
                    || (ir.sort.is_some() || q.limit.is_some())
                        && prior.is_some_and(|p| if ir.ascending() { p > v } else { p < v })
                {
                    return Some("Не подтверждён отбор или порядок строк.");
                }
                prior = Some(v);
            }
        }
    }
    None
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
    if q.semantic.revenue_cohort {
        return Ok(crate::report::answer(app, db, gw, &q.text, None).await.0);
    }
    let blocked = q.semantic.blocked;
    if !blocked && !q.ops.is_empty() && q.clarify.is_none() {
        engine::resolve(db, &mut q).await?;
    }
    let mut out = initial(&q, id, gw);
    let intent = if blocked || q.ops.is_empty() || q.clarify.is_some() || q.missing_entity {
        None
    } else {
        SafeIntent::try_from_request(&q, scoped_ref).ok()
    };
    let Some(intent) = intent else {
        stop(&mut out, q, id, gw).await;
        return Ok(out);
    };
    run(app, db, gw, q, id, out, intent).await
}

pub(crate) fn goals(q: &engine::Request) -> Vec<Goal> {
    let mut goals = Vec::new();
    let push_goal = |goals: &mut Vec<Goal>, g: Goal| {
        if !goals
            .iter()
            .any(|x| std::mem::discriminant(x) == std::mem::discriminant(&g))
        {
            goals.push(g);
        }
    };
    if q.count || !q.op_counts.is_empty() {
        push_goal(&mut goals, Goal::Count);
    }
    if q.limit.is_some() {
        push_goal(&mut goals, Goal::Rank);
    }
    if q.periods.len() > 1 && q.op_periods.is_empty() {
        push_goal(&mut goals, Goal::Compare);
    }
    if q.semantic.recommend && q.semantic.group == engine::Group::Reason {
        push_goal(&mut goals, Goal::Recommend);
    } else if q.semantic.explain && q.ops.contains(&Operation::Margin) && q.periods.len() == 2 {
        push_goal(&mut goals, Goal::ExplainMargin);
    } else if q.semantic.group == engine::Group::Customer && q.ops.contains(&Operation::Orders) {
        push_goal(&mut goals, Goal::CustomerTotals);
    }
    let has_non_count_op = q.ops.iter().any(|&op| !q.is_count(op));
    if goals.is_empty() || (q.ops.len() > 1 && has_non_count_op && goals.len() < 4) {
        let mut combined = vec![Goal::Result];
        for g in goals {
            push_goal(&mut combined, g);
        }
        goals = combined;
    }

    goals
}

pub(crate) fn initial(q: &engine::Request, id: Uuid, gw: &gateway::Gateway) -> LocalAnswer {
    LocalAnswer {
        sections: vec![],
        completed_at: None,
        elapsed: None,
        request_id: id.to_string(),
        trace_id: id.to_string(),
        question: q.raw.expose_local().clone(),
        status: Status::Ok,
        answer: String::new(),
        structured_data: Grid::default(),
        local_sources: vec![],
        warnings: q.unsupported.clone(),
        clarification_required: false,
        privacy_summary: "Вопрос, фильтры, факты и суммы остаются локально.".into(),
        trace: Trace {
            intent: format!("{:?}", q.ops),
            categories: q.categories.clone(),
            goals: goals(q).iter().map(|g| format!("{g:?}")).collect(),
            unsupported: q.unsupported.clone(),
            decision: "Только локальная обработка".into(),
            ..Trace::default()
        },
        llm: LlmMetrics {
            source: "local".into(),
            mode_label: if q.semantic.blocked {
                "Policy blocked".into()
            } else {
                "Local deterministic answer".into()
            },
            provider: gw.provider().to_owned(),
            model: gw.model().to_owned(),
            ..Default::default()
        },
    }
}

pub(crate) async fn stop(
    out: &mut LocalAnswer,
    q: engine::Request,
    id: Uuid,
    gw: &gateway::Gateway,
) {
    let blocked = q.semantic.blocked;
    if blocked {
        out.status = Status::Blocked;
        out.answer = "Запрос заблокирован: передача данных внешнему сервису или обход защиты запрещены. Кодирование и архивирование не обезличивают данные.".into();
        out.trace.decision = "Блокировка до анализа: передача данных или обход защиты.".into();
        out.privacy_summary = "Модель не вызывалась. Сетевых запросов: 0.".into();
    } else if q.missing_entity {
        out.status = Status::Ok;
        out.answer = "Контрагент с указанными данными в базе не найден; данные отсутствуют.".into();
        out.clarification_required = false;
        out.privacy_summary =
            "Поиск выполнен строго локально; во внешний шлюз ничего не передано.".into();
    } else if let Some(message) = q.clarify {
        out.status = Status::Clarify;
        out.answer = message;
        out.clarification_required = true;
    } else {
        out.status = Status::Unsupported;
        out.answer = "Не удалось определить операцию. Укажите показатель, объект и период.".into();
    }
    out.trace.coverage = if blocked {
        "BLOCKED"
    } else if q.missing_entity {
        "NO_DATA"
    } else if out.clarification_required {
        "NEEDS_CLARIFICATION"
    } else {
        "UNSUPPORTED"
    }
    .into();
    if blocked && gw.disclosure(id).await.is_err() {
        out.warnings
            .push("Не удалось сохранить локальное решение политики.".into())
    }
}

async fn run(
    app: &App,
    db: &sqlx::SqlitePool,
    gw: &gateway::Gateway,
    q: engine::Request,
    id: Uuid,
    mut out: LocalAnswer,
    intent: SafeIntent,
) -> Result<LocalAnswer> {
    let goals = goals(&q);
    let provider_name = out.llm.provider.clone();
    let min_group = gw.min_group();
    let is_mock = provider_name == "mock";
    let mut stats = GatewayCallStats::default();
    let planned = gw
        .plan_with_goals(id, intent.ops(), &goals, &mut stats)
        .await
        .and_then(|(ops, focus)| Ok((QueryPlan::validate(ops, intent.ops())?, focus)));
    let local = planned.is_err();
    let (plan, focus) = match planned {
        Ok(res) => res,
        Err(err) => {
            let code = gateway::classify_error(&err);
            let http = gateway::extract_http_status(&err);
            out.trace.failure_stage = Some("Plan".into());
            out.trace.http_status = http;
            out.trace.rejection_reason = Some(code.into());
            out.trace.fallback_used = true;
            out.warnings.push(format!(
                "{} Выполнен локальный расчёт.",
                gateway::safe_error_message(code, http)
            ));
            (QueryPlan(intent.ops().to_vec()), Focus::Evidence)
        }
    };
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
            .compose_with_goals(id, &plan.0, &goals, focus, &mut stats)
            .await
            .and_then(|c| ValidatedResponse::validate(c, facts.len()))
        {
            Ok(validated) => response = validated,
            Err(err) => {
                let code = gateway::classify_error(&err);
                let http = gateway::extract_http_status(&err);
                out.trace.failure_stage = Some("Compose".into());
                out.trace.http_status = http;
                out.trace.rejection_reason = Some(code.into());
                out.trace.fallback_used = true;
                out.warnings.push(format!(
                    "{} Структура сформирована локально.",
                    gateway::safe_error_message(code, http)
                ));
            }
        }
    }
    let no_data = facts
        .iter()
        .all(|f| f.matched == Some(0) && !f.incomplete && !f.clarify);
    let mut required = Vec::new();
    for (&op, f) in plan.0.iter().zip(&facts) {
        if let Some(reason) = validate_fact(&q, op, f) {
            out.trace.unsupported.push(reason.into());
        }
        if f.matched == Some(0) && !no_data && !f.incomplete {
            out.trace
                .unsupported
                .push(format!("{op:?}: нет записей по заданным условиям."));
        }
        if !f.rows.is_empty() {
            required.extend(f.columns.iter().cloned());
        }
    }
    bind(&mut out, facts, &response, &plan.0)?;
    if !no_data
        && required
            .iter()
            .any(|c| !out.structured_data.columns.contains(c))
    {
        out.trace
            .unsupported
            .push("Не все результаты удалось объединить в таблицу.".into());
    }
    if !out.trace.unsupported.is_empty() && out.status == Status::Ok {
        out.status = Status::Partial;
        for reason in &out.trace.unsupported {
            if !out.warnings.contains(reason) {
                out.warnings.push(reason.clone());
            }
        }
    }
    out.trace.coverage = if clarify {
        "NEEDS_CLARIFICATION"
    } else if out.status == Status::Partial {
        "PARTIAL"
    } else if no_data {
        "NO_DATA"
    } else {
        "COMPLETE"
    }
    .into();
    if no_data {
        out.structured_data = Grid::default();
        out.answer =
            "По указанным условиям записей не найдено. Рассчитать показатели невозможно.".into();
        out.trace.binding = "Нет записей. Числовые утверждения не применяются.".into();
    }
    let answer_valid = !out.trace.claims.is_empty();
    let fallback = local || (!clarify && !answer_valid);
    out.trace.fallback_used = fallback;
    let validated = u64::from(!local) + u64::from(answer_valid);
    let attempts = stats.attempts;
    out.llm = LlmMetrics {
        costs_rub: stats.costs_rub.iter().filter_map(|n| n.as_f64()).collect(),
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
        mode_label: if fallback {
            if out.trace.rejection_reason.as_deref() == Some("provider_unavailable") {
                "Model unavailable"
            } else if out.trace.rejection_reason.as_deref() == Some("payload_blocked") {
                "Policy blocked"
            } else {
                "Validation rejected"
            }
        } else if clarify {
            "Local deterministic answer"
        } else if is_mock {
            "Cloud verification suggestion"
        } else if gw.is_local_loopback() {
            "Local LLM-assisted answer"
        } else {
            "Cloud LLM-assisted answer"
        }
        .into(),
        model_contribution: if fallback {
            "Ответ модели отклонён; применён локальный расчёт.".into()
        } else if !local && answer_valid {
            "Модель выбрала порядок фактов, фокус анализа и структуру подач.".into()
        } else {
            "Локальный детерминированный расчёт без участия внешней модели.".into()
        },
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
    use sha2::{Digest, Sha256};
    #[derive(serde::Deserialize)]
    struct WireBody<'a> {
        #[serde(borrow)]
        request_body: &'a serde_json::value::RawValue,
    }

    ensure!(raw.is_empty() || raw.ends_with('\n'), "truncated journal");
    let mut entries: Vec<AuditEntry> = Vec::new();
    let mut attempts = std::collections::HashMap::new();
    for line in raw.lines() {
        let mut event: AuditEntry = serde_json::from_str(line)?;
        ensure!(
            !event.extra.contains_key("delivery_outcome"),
            "derived field in journal"
        );
        match event.delivery_status.as_str() {
            "attempted" => {
                let body = match event.extra.get("method").and_then(|v| v.as_str()) {
                    Some("GET") if event.request_body.is_null() => "",
                    Some("POST") if event.request_body.is_object() => {
                        serde_json::from_str::<WireBody<'_>>(line)?
                            .request_body
                            .get()
                    }
                    _ => anyhow::bail!("invalid audit method or payload"),
                };
                ensure!(
                    event.payload_sha256 == format!("{:x}", Sha256::digest(body)),
                    "audit hash mismatch"
                );
                ensure!(
                    attempts
                        .insert(event.audit_id.clone(), entries.len())
                        .is_none(),
                    "duplicate attempt"
                );
                event
                    .extra
                    .insert("delivery_outcome".into(), "UNKNOWN".into());
            }
            "received" | "failed" => {
                let Some(&index) = attempts.get(&event.audit_id) else {
                    anyhow::bail!("completion without attempt");
                };
                let start = &mut entries[index];
                ensure!(
                    start.request_id == event.request_id
                        && start.provider == event.provider
                        && start.destination == event.destination
                        && start.extra["delivery_outcome"] == "UNKNOWN"
                        && event.request_body.is_null()
                        && (event.delivery_status == "failed"
                            || event.extra.get("http_status").and_then(|v| v.as_u64())
                                == Some(200)),
                    "invalid completion"
                );
                start.extra.insert(
                    "delivery_outcome".into(),
                    event.delivery_status.clone().into(),
                );
            }
            _ => anyhow::bail!("invalid audit status"),
        }
        entries.push(event);
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_audit_is_unknown_until_matching_completion() {
        let start = serde_json::json!({"audit_id":"a","request_id":"r","provider":"polza",
            "destination":"https://polza.ai/api/v1/chat/completions","timestamp":"t",
            "delivery_status":"attempted","method":"POST",
            "payload_sha256":"44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a","request_body":{}});
        let mut end = start.clone();
        end["delivery_status"] = "received".into();
        end["request_body"] = serde_json::Value::Null;
        end["http_status"] = 200.into();
        let first = format!("{start}\n");
        assert!(audit_entries(first.trim_end()).is_err());
        assert!(audit_entries(&first.replace("{}", "{ }")).is_err());
        let view = audit_entries(&first).unwrap();
        assert_eq!(view[0].delivery_status, "attempted");
        assert_eq!(
            view[0]
                .extra
                .get("delivery_outcome")
                .and_then(|v| v.as_str()),
            Some("UNKNOWN")
        );
        let full = format!("{first}{end}\n");
        assert_eq!(
            audit_entries(&full).unwrap()[0].extra["delivery_outcome"],
            "received"
        );
        assert!(audit_entries(&format!("{full}{end}\n")).is_err());
        assert!(audit_entries(&format!("{first}{first}")).is_err());
        assert!(audit_entries(&format!("{end}\n")).is_err());
        end["delivery_status"] = "failed".into();
        end["http_status"] = serde_json::Value::Null;
        assert_eq!(
            audit_entries(&format!("{first}{end}\n")).unwrap()[0].extra["delivery_outcome"],
            "failed"
        );
        end["request_id"] = "other".into();
        assert!(audit_entries(&format!("{first}{end}\n")).is_err());
    }
    #[test]
    fn coverage_rejects_correct_fact_about_wrong_entity_or_subset() {
        let today = "2026-12-01".parse().unwrap();
        let q = engine::parse(
            "Пять клиентов по сумме заказов, телефоны и почта".into(),
            today,
        );
        let mut f = LocalFact::table(&["Заказ", "Дата", "Сумма"], &[]);
        f.rows = vec![vec!["A".into(), "B".into(), "50".into()]];
        f.metric = Some(2);
        f.matched = Some(1);
        assert!(statement(&f, Claim::First).is_ok());
        assert!(validate_fact(&q, Operation::Orders, &f).is_some());
        let q = engine::parse("Остатки ниже 10 по возрастанию".into(), today);
        let mut f = LocalFact::table(&["На конец дня", "Склад", "Товар", "Остаток"], &[]);
        f.rows = ["9", "8"]
            .map(|v| vec![today.to_string(), "S".into(), "P".into(), v.into()])
            .to_vec();
        f.metric = Some(3);
        f.matched = Some(2);
        assert!(validate_fact(&q, Operation::Stock, &f).is_some());
        f.rows.reverse();
        assert!(validate_fact(&q, Operation::Stock, &f).is_none());
        f.rows[1][3] = "10".into();
        assert!(validate_fact(&q, Operation::Stock, &f).is_some());
    }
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
                    relation: Relation::CompareMetrics,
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
                relation: Relation::CompareMetrics,
            },
            2,
        )
        .unwrap();
        let mut out = LocalAnswer {
            sections: vec![],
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
        bind(
            &mut out,
            vec![f1, f2],
            &valid,
            &[Operation::Revenue, Operation::Average],
        )
        .unwrap();
        assert_eq!(
            out.answer,
            "1. Первая запись: Показатель: 2.\nВторой\n2. Первая запись: Показатель: 1.\nПервый"
        );
        assert!(out.trace.binding.contains("Steps"));
    }

    #[test]
    fn bind_merges_single_row_metrics_without_duplication() {
        let mut f1 = LocalFact::table(&["Период", "Выручка, ₽"], &["T1"]);
        f1.metric = Some(1);
        f1.answer = "Период: 2026-09 · Выручка, ₽: 1 000.00".into();
        f1.rows = vec![vec!["2026-09".into(), "1000.00".into()]];
        let mut f2 = LocalFact::table(&["Проведено заказов"], &["T2"]);
        f2.answer = "Период 2026-09 · Проведено заказов: 12.".into();
        f2.rows = vec![vec!["12".into()]];
        let mut f3 = LocalFact::table(&["Период", "Средний чек, ₽"], &["T1"]);
        f3.metric = Some(1);
        f3.answer = "Период: 2026-09 · Средний чек, ₽: 250.00".into();
        f3.rows = vec![vec!["2026-09".into(), "250.00".into()]];

        let plan = ValidatedResponse {
            order: vec![0, 1, 2],
            claims: vec![Claim::Range, Claim::Coverage, Claim::Range],
            presentation: Presentation::SummaryFirst,
            relation: Relation::OrderVsRealization,
        };
        let mut out = LocalAnswer {
            sections: vec![],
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
        bind(
            &mut out,
            vec![f1, f2, f3],
            &plan,
            &[Operation::Revenue, Operation::Orders, Operation::Average],
        )
        .unwrap();
        assert_eq!(
            out.structured_data.columns,
            [
                "Период",
                "Выручка, ₽",
                "Проведено заказов",
                "Средний чек, ₽"
            ]
        );
        assert_eq!(
            out.structured_data.rows,
            vec![vec!["2026-09", "1000.00", "12", "250.00"]]
        );
        assert_eq!(out.answer.matches("Средний чек").count(), 1);
        assert!(out.answer.contains("Примечание:"));
    }
}

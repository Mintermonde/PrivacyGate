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
use gateway::{
    Gateway, GatewayCallStats,
    cloud::{
        DataGapKind, EvidenceRole, EvidenceTrend, LocalPlaceholderValues, PeriodRelation,
        PlaceholderSpec, SafeEvidenceBundle, SafeGrouping, SafeSemanticRequest, TablePreference,
        ValidatedCloudPlan, ValidatedSynthesis,
    },
};
use rust_decimal::Decimal;
use sqlx::SqlitePool;
use std::collections::BTreeSet;
use uuid::Uuid;

fn push_unique(list: &mut Vec<String>, item: String) {
    if !item.trim().is_empty() && !list.iter().any(|x| x == &item) {
        list.push(item);
    }
}

fn has_individual_pii(requests: &[Request]) -> bool {
    requests.iter().any(|r| {
        r.semantic.blocked
            || r.customer.is_some()
            || r.employee.is_some()
            || r.semantic.phone
            || r.semantic.email
            || r.ops.iter().any(|o| {
                matches!(
                    o,
                    Contacts | Birthdays | Reminder | Reconciliation | Payroll
                )
            })
    })
}

fn is_counterfactual(r: &Request) -> bool {
    r.semantic.counterfactual_cost_structure
        || matches!(
            r.semantic.scenario.as_ref().map(|s| &s.kind),
            Some(
                engine::ScenarioKind::MarginCounterfactual { .. }
                    | engine::ScenarioKind::RateScenario { .. }
            )
        )
}

fn build_safe_semantic_request(requests: &[Request], has_ctx: bool) -> SafeSemanticRequest {
    let mut candidates = Vec::new();
    for r in requests {
        for &op in &r.ops {
            if !candidates.contains(&op) {
                candidates.push(op);
            }
        }
    }
    let period_relation = if requests.iter().any(|r| {
        r.ops.contains(&Stock) && r.periods.first().is_some_and(|(a, _)| a == "0001-01-01")
    }) {
        PeriodRelation::OpenBalanceAsOf
    } else if requests
        .iter()
        .any(|q| is_counterfactual(q) && q.periods.len() == 2)
    {
        PeriodRelation::CounterfactualTwoPeriod
    } else if requests.iter().any(|r| r.semantic.compare_baseline) {
        PeriodRelation::SequentialShift
    } else if requests.iter().any(|r| r.periods.len() == 2) {
        PeriodRelation::TwoPeriodsCompare
    } else if requests.iter().any(|r| !r.periods.is_empty()) {
        PeriodRelation::SinglePeriod
    } else {
        PeriodRelation::Unspecified
    };
    let grouping = match requests.first().map(|r| r.semantic.group) {
        Some(Group::Customer) => SafeGrouping::Customer,
        Some(Group::ItemWarehouse) => SafeGrouping::ItemWarehouse,
        Some(Group::Reason) => SafeGrouping::Reason,
        Some(Group::Period) => SafeGrouping::Period,
        _ => SafeGrouping::Detail,
    };
    let independent_filters = requests
        .iter()
        .map(|r| r.semantic.metric_filters.len() + usize::from(r.semantic.post_filter.is_some()))
        .sum::<usize>()
        .min(u8::MAX as usize) as u8;
    SafeSemanticRequest {
        candidates,
        period_relation,
        grouping,
        independent_filters,
        has_limit: requests.iter().any(|r| r.limit.is_some()),
        has_repayment_scenario: requests.iter().any(|r| {
            matches!(
                r.semantic.scenario.as_ref().map(|s| &s.kind),
                Some(engine::ScenarioKind::DebtRepayment { .. })
            )
        }),
        has_cost_counterfactual: requests.iter().any(is_counterfactual),
        has_alternative_scenarios: requests.iter().any(|r| {
            matches!(
                r.semantic.scenario.as_ref().map(|s| &s.kind),
                Some(engine::ScenarioKind::RateScenario {
                    compare_alternatives: true,
                    ..
                })
            )
        }),
        has_unit_ratio: requests.iter().any(|r| r.semantic.unit_ratio.is_some()),
        has_cost_price_audit: requests.iter().any(|r| r.semantic.cost_price_audit),
        has_dialogue_context: has_ctx,
        asks_cost: requests
            .iter()
            .any(|r| r.semantic.asks_cost || r.semantic.cost),
        asks_efficiency: requests.iter().any(|r| r.semantic.asks_efficiency),
        asks_financial_result: requests.iter().any(|r| r.semantic.asks_financial_result),
        asks_divergence: requests.iter().any(|r| r.semantic.asks_divergence),
        wants_explanation: requests.iter().any(|r| r.semantic.explain),
        wants_recommendation: requests.iter().any(|r| r.semantic.recommend),
        wants_risks: requests.iter().any(|r| r.semantic.wants_risks),
        wants_compact: requests.iter().any(|r| r.semantic.wants_compact),
        wants_no_table: requests.iter().any(|r| r.semantic.wants_no_table),
    }
}

fn apply_cloud_plan(
    requests: &mut [Request],
    plan: &ValidatedCloudPlan,
    safe_req: &SafeSemanticRequest,
) {
    if requests.len() == 1 {
        let q = &mut requests[0];
        let permitted = safe_req.permitted_ops();
        if q.semantic.group == Group::Period
            && q.op_periods.is_empty()
            && !plan.ordered_ops.is_empty()
            && plan.ordered_ops.iter().all(|op| permitted.contains(op))
            && q.ops.iter().all(|op| plan.ordered_ops.contains(op))
        {
            q.ops = plan.ordered_ops.clone();
        }
        if plan.join_customer_orders_debt && q.ops.contains(&Orders) && q.ops.contains(&Debt) {
            q.semantic.customer_orders_debt_join = true;
        }
        if !q.semantic.revenue_cohort
            && plan.include_cost_breakdown
            && q.ops.iter().any(|op| matches!(op, Revenue | Profit))
        {
            q.semantic.cost = true;
        }
        if plan.include_cost_audit && q.ops.contains(&Profit) && q.semantic.explain {
            q.semantic.cost_price_audit = true;
        }
        if plan.include_counterfactual
            && q.periods.len() == 2
            && q.ops.contains(&Profit)
            && q.semantic.scenario.is_none()
        {
            q.semantic.counterfactual_cost_structure = true;
        }
        if plan.requests_divergence || (plan.requests_efficiency_analysis && q.periods.len() >= 2) {
            q.semantic.explain = true;
        }
    }
    if matches!(plan.table_preference, TablePreference::Compact) {
        for q in requests.iter_mut() {
            q.semantic.wants_compact = true;
        }
    }
}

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
    match execute(app, db, gw, requests, prior, id, &mut out).await {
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
    mut requests: Vec<Request>,
    prior: Option<&Context>,
    id: Uuid,
    out: &mut LocalAnswer,
) -> Result<Option<Context>> {
    let is_continuation = requests.len() == 1
        && (!requests[0].semantic.selected.is_empty()
            || requests[0].semantic.compare_baseline
            || prior.is_some_and(|p| {
                p.baseline.is_some()
                    && !requests[0].text.is_empty()
                    && requests[0].ops == p.requests.first().map_or(&[][..], |r| r.ops.as_slice())
                    && requests[0].semantic.post_filter.is_some()
            }));
    let mut context = Context {
        requests: requests.clone(),
        keys: vec![],
        baseline: if is_continuation {
            prior.and_then(|p| p.baseline.clone())
        } else {
            None
        },
        current: None,
    };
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

    let mut stats = GatewayCallStats::default();
    let pii_blocked = has_individual_pii(&requests);
    let ready_for_plan = !pii_blocked
        && !requests.is_empty()
        && requests.iter().all(|q| {
            !q.semantic.blocked && q.clarify.is_none() && !q.missing_entity && !q.ops.is_empty()
        });
    let mut cloud_plan: Option<ValidatedCloudPlan> = None;
    let mut plan_err: Option<anyhow::Error> = None;
    let mut plan_attempted = false;
    if ready_for_plan {
        plan_attempted = true;
        let safe_req = build_safe_semantic_request(&requests, prior.is_some());
        match gw.interpret_semantic_plan(id, &safe_req, &mut stats).await {
            Ok(plan) => {
                apply_cloud_plan(&mut requests, &plan, &safe_req);
                out.trace.focus = format!("{:?}", plan.focus);
                cloud_plan = Some(plan);
            }
            Err(err) => {
                plan_err = Some(err);
            }
        }
        // Empty results, clarification and execution errors can return before synthesis.
        out.trace.audit_ids = stats.audit_ids.clone();
        if stats.network_calls > 0 {
            out.trace.security = "TYPED_ONLY".into();
            out.privacy_summary = "Шлюзу переданы только признаки задачи для планирования.".into();
        }
        out.trace.validation = if cloud_plan.is_some() {
            "VALIDATED"
        } else {
            "REJECTED"
        }
        .into();
        out.trace.fallback_used = plan_err.is_some();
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
            payload_verified: false,
            validated: u64::from(cloud_plan.is_some()),
            failures: stats
                .attempts
                .saturating_sub(u64::from(cloud_plan.is_some())),
            plan_valid: cloud_plan.is_some(),
            answer_valid: false,
            fallback: plan_err.is_some(),
            source: if plan_err.is_some() {
                "fallback"
            } else {
                "local"
            }
            .into(),
            mode_label: "Plan only".into(),
            model_contribution: if plan_err.is_some() {
                "План отклонён. Ответ сформирован локально."
            } else if gw.provider() == "mock" {
                "План симулирован локально. Синтез не запрашивался."
            } else {
                "Принят только план операций. Синтез не запрашивался."
            }
            .into(),
        };
    }

    let mut branches = vec![];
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
            push_unique(&mut out.trace.unsupported, warning.clone());
        }
        for category in &q.categories {
            push_unique(&mut out.trace.categories, category.clone());
        }
        branches.push(Branch::authorize(
            q,
            RequestScopedRef::from_nonce(id.as_u128()),
        )?);
    }
    context.requests = branches.iter().map(|b| b.request.clone()).collect();
    out.trace.plan = branches
        .iter()
        .flat_map(|b| b.steps.iter().map(|s| format!("{:?}", s.op)))
        .collect();
    out.trace.intent = out.trace.plan.join(", ");
    ensure!(plan::check_keys(db, &branches).await?);

    let mut empty = 0;
    let mut disclosure_ok = true;
    let mut parts = vec![];
    let mut all_facts: Vec<(Request, LocalFact)> = vec![];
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
        let mut facts: Vec<LocalFact> = vec![];
        for step in &branch.steps {
            let mut fact = if q.semantic.revenue_cohort && step.op != Revenue {
                let mut scoped = q.clone();
                scoped.semantic.selected = facts
                    .first()
                    .and_then(|f| f.selection.as_ref())
                    .map(|s| s.keys.clone())
                    .unwrap_or_default();
                if scoped.semantic.selected.is_empty() {
                    LocalFact {
                        matched: Some(0),
                        ..Default::default()
                    }
                } else {
                    scoped.limit = None;
                    scoped.semantic.sort = None;
                    let mut companion =
                        engine::execute(db, &scoped, &branch.permit, step.op).await?;
                    if !join_customers(&mut facts[0], &companion, step.op == Debt) {
                        companion.incomplete = true;
                    }
                    companion
                }
            } else {
                branch.run(db, step.op).await?
            };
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
                && (branch.steps.len() == 1 || q.semantic.revenue_cohort && step.op == Revenue)
                && s.keys.len() <= 1000
            {
                context.keys = s.keys.clone();
                let exp_sum = fact
                    .derived_values
                    .get("expected_payment_sum")
                    .and_then(|v| v.parse::<Decimal>().ok());
                let snap = engine::dialogue::BaselineSnapshot {
                    count: fact.matched.unwrap_or(s.matched),
                    base_sum: Some(s.shown_sum),
                    expected_sum: exp_sum,
                    label: format!("{:?}", step.op),
                };
                if context.baseline.is_none() {
                    context.baseline = Some(snap.clone());
                }
                context.current = Some(snap);
            }
            if q.semantic.revenue_cohort && !fact.incomplete && !fact.rows.is_empty() {
                fact.answer = if step.op == Revenue {
                    format!(
                        "Клиенты по выручке за {}: {}.",
                        fact.rows[0][0],
                        fact.rows.len()
                    )
                } else {
                    String::new()
                };
            }
            verify(
                index,
                q,
                step,
                &mut fact,
                &mut section,
                &mut out.trace,
                prior.and_then(|p| p.baseline.as_ref()),
            );
            if fact.derived_values.contains_key("rate_scenario_count") && !fact.incomplete {
                if section.scenarios.is_some() {
                    fact.answer = fact
                        .answer
                        .lines()
                        .filter(|s| {
                            !s.starts_with("Сценарий ") && !s.starts_with("Сравнение альтернатив:")
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                } else {
                    section.scenarios = scenario_grid(q, &fact);
                }
            }
            all_facts.push((q.clone(), fact.clone()));
            facts.push(fact);
        }
        if q.semantic.asks_divergence
            && q.semantic.group == Group::Period
            && q.periods.len() == 2
            && let Some(profit) = facts
                .iter()
                .find(|f| f.columns.iter().any(|c| c.starts_with("Валовая прибыль")))
            && !profit.incomplete
            && profit.rows.len() == 2
            && let Some(j) = profit.metric
            && let Some(k) = profit
                .columns
                .iter()
                .position(|c| c.starts_with("Себестоимость"))
            && let (Ok(p0), Ok(p1), Ok(c0), Ok(c1)) = (
                profit.rows[0][j].parse::<Decimal>(),
                profit.rows[1][j].parse::<Decimal>(),
                profit.rows[0][k].parse::<Decimal>(),
                profit.rows[1][k].parse::<Decimal>(),
            )
        {
            let observed = if p1 + c1 > p0 + c0 && p1 < p0 {
                "В выбранных периодах это произошло."
            } else {
                "В выбранных периодах такого расхождения нет."
            };
            section.summary.push_str(&format!("\nРост выручки может сопровождаться снижением валовой прибыли, если себестоимость в рублях выросла сильнее выручки. {observed}"));
        }
        let mut scopes = app.scopes.lock().await;
        if let Err(risk) =
            engine::DisclosureGuard::evaluate(&branch.permit, &facts, &scopes, gw.min_group())
        {
            disclosure_ok = false;
            out.privacy_summary = format!("{} Значения остаются на устройстве.", risk.summary());
        }
        scopes.extend(facts.iter().filter_map(|f| f.disclosure.scope_key.clone()));
        let excess = scopes.len().saturating_sub(25);
        scopes.drain(..excess);
        drop(scopes);
        if q.semantic.revenue_cohort {
            let complete = facts.iter().all(|f| !f.incomplete && !f.rows.is_empty());
            if complete && q.ops.contains(&Debt) && (q.semantic.wants_risks || q.semantic.recommend)
            {
                let debt = &facts[q.ops.iter().position(|op| *op == Debt).unwrap()];
                let unpaid = debt
                    .rows
                    .iter()
                    .filter(|row| row[1].parse::<Decimal>().is_ok_and(|v| v > Decimal::ZERO))
                    .count();
                section.summary.push_str(&format!("\nРиск неплатежа: положительное сальдо у {unpaid} из {} клиентов. Без сроков оплаты нельзя установить просрочку. Отрицательное сальдо означает переплату.",debt.rows.len()));
                if q.semantic.recommend {
                    section.summary.push_str(if unpaid > 0 { "\nРекомендации: сверьте сроки оплаты по открытым остаткам и согласуйте график погашения до новых отгрузок." } else { "\nРекомендации: проверьте зачёт авансов перед следующими отгрузками." });
                }
                for o in &mut out.trace.obligations {
                    if o.branch == index
                        && matches!(o.requirement.as_str(), "Risk" | "Recommendation")
                    {
                        o.satisfied = true;
                    }
                }
            }
            for f in facts.iter_mut().skip(1) {
                f.rows.clear();
            }
        }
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
            push_unique(
                &mut out.trace.unsupported,
                "Не удалось совместить все поля раздела.".into(),
            );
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
    out.structured_data.no_table = branches.iter().any(|b| b.request.semantic.wants_no_table);
    out.trace.execution = "OK".into();
    let missing_pre_synth = out
        .trace
        .obligations
        .iter()
        .any(|o| !o.satisfied && !matches!(o.requirement.as_str(), "Recommendation" | "Risk"));
    out.trace.coverage = if empty == out.trace.plan.len() && out.trace.unsupported.is_empty() {
        out.answer =
            "По указанным условиям записей не найдено. Рассчитать показатели невозможно.".into();
        out.structured_data = Grid::default();
        out.sections.clear();
        "NO_DATA"
    } else if missing_pre_synth || empty > 0 || !out.trace.unsupported.is_empty() {
        out.status = Status::Partial;
        if empty > 0 {
            push_unique(
                &mut out.warnings,
                "Для части показателей записей нет.".into(),
            );
        }
        for reason in &out.trace.unsupported {
            push_unique(&mut out.warnings, reason.clone());
        }
        "PARTIAL"
    } else {
        "COMPLETE"
    }
    .into();

    if out.trace.coverage == "NO_DATA" {
        return Ok(None);
    }

    if (pii_blocked || !disclosure_ok) && plan_err.is_none() {
        if out.trace.obligations.iter().any(|o| !o.satisfied) {
            out.status = Status::Partial;
            out.trace.coverage = "PARTIAL".into();
            push_unique(
                &mut out.warnings,
                "Часть условий запроса не подтверждена.".into(),
            );
        }
        out.llm.mode_label = "Policy blocked".into();
        if !plan_attempted {
            out.llm.model_contribution = "Ответ сформирован полностью локально.".into();
        }
        return Ok(Some(context));
    }

    let (bundle, values) = if pii_blocked || !disclosure_ok {
        (
            SafeEvidenceBundle::default(),
            LocalPlaceholderValues::default(),
        )
    } else {
        build_safe_evidence(&branches, out, &all_facts)
    };
    let can_synthesize = plan_err.is_none()
        && !bundle.placeholders.is_empty()
        && (out.trace.coverage == "COMPLETE" || out.trace.coverage == "PARTIAL");

    let mut synth_res: Option<Result<ValidatedSynthesis>> = None;
    if can_synthesize {
        synth_res = Some(
            gw.synthesize_analytical_answer(id, &bundle, &values, &mut stats)
                .await,
        );
    }

    let is_mock = gw.provider() == "mock";
    let plan_ok = cloud_plan.is_some();
    let synth_ok = synth_res.as_ref().is_some_and(Result::is_ok);
    let overall_ok = (!plan_attempted || plan_ok) && (synth_res.is_none() || synth_ok);
    let first_err = plan_err
        .as_ref()
        .or_else(|| synth_res.as_ref().and_then(|r| r.as_ref().err()));
    let err_code = first_err.map(gateway::safe_rejection_code);
    let err_http = first_err.and_then(gateway::extract_http_status);

    out.trace.audit_ids = stats.audit_ids.clone();
    if synth_ok && stats.network_calls > 0 {
        out.privacy_summary = "Шлюзу переданы признаки задачи и роли показателей без значений. Числа подставлены локально.".into();
    }
    out.trace.security = if stats.network_calls > 0 {
        "TYPED_ONLY"
    } else {
        "LOCAL"
    }
    .into();
    out.trace.validation = if !plan_attempted && synth_res.is_none() {
        "NOT_REQUESTED"
    } else if overall_ok {
        "VALIDATED"
    } else {
        "REJECTED"
    }
    .into();
    out.trace.fallback_used = !overall_ok;
    out.trace.decision = if !overall_ok {
        "Ответ модели отклонён или недоступен. Сохранён локальный расчёт."
    } else if !synth_ok {
        "Только план операций. Аналитический синтез не выполнялся."
    } else if is_mock {
        "Симуляция планирования и синтеза без сетевых вызовов."
    } else {
        "План и синтез проверены. Значения подставлены на устройстве."
    }
    .into();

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
        payload_verified: overall_ok,
        validated: u64::from(plan_ok) + u64::from(synth_ok),
        failures: stats
            .attempts
            .saturating_sub(u64::from(plan_ok) + u64::from(synth_ok)),
        plan_valid: plan_ok,
        answer_valid: synth_ok,
        fallback: !overall_ok,
        source: if !overall_ok {
            "fallback"
        } else if is_mock {
            "mock"
        } else {
            "model"
        }
        .into(),
        mode_label: if !overall_ok {
            if err_code == Some("provider_unavailable") {
                "Model unavailable"
            } else if err_code == Some("payload_blocked") {
                "Policy blocked"
            } else {
                "Validation rejected"
            }
        } else if !synth_ok {
            "Plan only"
        } else if is_mock {
            "Cloud-first typed synthesis (mock)"
        } else if gw.is_local_loopback() {
            "Local LLM-assisted answer"
        } else {
            "Cloud LLM-assisted answer"
        }
        .into(),
        model_contribution: if is_mock {
            "Детерминированная симуляция без вызова модели.".into()
        } else if synth_ok {
            "Модель предложила план и написала аналитический текст по меткам показателей. Числа рассчитаны и подставлены локально.".into()
        } else if overall_ok {
            "Принят только план операций. Синтез не запрашивался.".into()
        } else {
            "Ответ модели недоступен или отклонён проверкой; сохранён проверенный локальный расчёт."
                .into()
        },
    };

    if let Some(Ok(synth)) = synth_res {
        for o in &mut out.trace.obligations {
            if o.requirement == "Risk" {
                o.satisfied = true;
            }
        }
        if !synth.recommendations.is_empty() {
            for o in &mut out.trace.obligations {
                if o.requirement == "Recommendation" {
                    o.satisfied = true;
                }
            }
        }
        apply_synthesis(out, synth, &branches);
    } else if let Some(err) = first_err {
        let code = err_code.unwrap_or("validation_failed");
        out.trace.failure_stage = Some(if plan_err.is_some() {
            "Plan".into()
        } else {
            "Analyze".into()
        });
        out.trace.http_status = err_http;
        out.trace.rejection_reason = Some(code.into());
        push_unique(
            &mut out.warnings,
            format!(
                "{} Показан локальный расчёт без ответа модели.",
                gateway::safe_error_message(code, err_http)
            ),
        );
        let _ = err;
    }

    let cf_unfulfilled = cloud_plan
        .as_ref()
        .is_some_and(|p| p.include_counterfactual)
        && !all_facts.iter().any(|(_, f)| {
            f.derived_values.contains_key("counterfactual_profit")
                || f.derived_values.contains_key("needed_revenue")
                || f.derived_values.contains_key("expected_payment_sum")
        });

    if !overall_ok || cf_unfulfilled || out.trace.obligations.iter().any(|o| !o.satisfied) {
        out.status = Status::Partial;
        out.trace.coverage = "PARTIAL".into();
        if overall_ok {
            push_unique(
                &mut out.warnings,
                "Часть условий запроса не подтверждена.".into(),
            );
        }
    }

    Ok(Some(context))
}

fn scenario_grid(q: &Request, fact: &LocalFact) -> Option<Grid> {
    let engine::ScenarioKind::RateScenario { variants, .. } = &q.semantic.scenario.as_ref()?.kind
    else {
        return None;
    };
    let values = &fact.derived_values;
    let mut grid = Grid {
        columns: [
            "Вариант",
            "Валовая прибыль",
            "Изменение прибыли",
            "Маржинальность",
            "Выручка",
            "Себестоимость",
        ]
        .map(String::from)
        .into(),
        column_units: ["text", "rubles", "rubles", "percent", "rubles", "rubles"]
            .map(String::from)
            .into(),
        detail_columns: vec![4, 5],
        ..Default::default()
    };
    for i in 0..=variants.len() {
        let (prefix, label, delta) = if i == 0 {
            (
                "baseline".to_owned(),
                format!("База · {}", fact.rows.first()?.first()?),
                "—".into(),
            )
        } else {
            let v = &variants[i - 1];
            let prefix = format!("scenario_{}", i - 1);
            let delta = values.get(&format!("{prefix}_delta"))?.clone();
            let rates = [("выручка", v.sales_delta), ("затраты", v.cost_delta)]
                .into_iter()
                .filter(|(_, r)| !r.is_zero())
                .map(|(name, r)| format!("{name} {:+}%", (r * Decimal::ONE_HUNDRED).normalize()))
                .collect::<Vec<_>>()
                .join(", ");
            (prefix, format!("Сценарий {i} · {rates}"), delta)
        };
        let get = |key: &str| values.get(&format!("{prefix}_{key}")).cloned();
        grid.rows.push(vec![
            label,
            get("profit")?,
            delta,
            get("margin_pct")?,
            get("revenue")?,
            get("cost")?,
        ]);
    }
    Some(grid)
}

fn join_customers(base: &mut LocalFact, other: &LocalFact, balance: bool) -> bool {
    let (Some(anchor), Some(selection)) = (&base.selection, &other.selection) else {
        return false;
    };
    let metric = if balance { 1 } else { 2 };
    if anchor.keys.len() != base.rows.len()
        || selection.keys.len() != other.rows.len()
        || other.metric != Some(metric)
        || base.metric != Some(2)
        || other.columns.len() <= metric
        || other.column_units.len() != other.columns.len()
        || other.rows.iter().any(|r| r.len() != other.columns.len())
        || other.incomplete
        || base.incomplete
    {
        return false;
    }
    let mut by_key: std::collections::BTreeMap<_, _> =
        selection.keys.iter().zip(&other.rows).collect();
    if by_key.len() != selection.keys.len() {
        return false;
    }
    base.columns.extend_from_slice(&other.columns[metric..]);
    base.column_units
        .extend_from_slice(&other.column_units[metric..]);
    let mut complete = true;
    for (id, sale) in anchor.keys.iter().zip(&mut base.rows) {
        if let Some(row) = by_key
            .remove(id)
            .filter(|row| !id.is_empty() && (balance || row[0] == sale[0]))
        {
            sale.extend_from_slice(&row[metric..]);
        } else {
            complete = false;
            sale.resize(base.columns.len(), "—".into());
        }
    }
    complete && by_key.is_empty()
}

fn format_rub_or_pct(raw: &str, is_pct: bool) -> String {
    if is_pct {
        format!("{raw}%")
    } else {
        format!("{raw} ₽")
    }
}

fn trend_vs_derived(
    derived: &std::collections::BTreeMap<String, String>,
    base_key: &str,
    val: &str,
) -> EvidenceTrend {
    let Some(base) = derived
        .get(base_key)
        .and_then(|s| s.parse::<Decimal>().ok())
    else {
        return EvidenceTrend::Neutral;
    };
    let Ok(cur) = val.parse::<Decimal>() else {
        return EvidenceTrend::Neutral;
    };
    if cur > base {
        EvidenceTrend::Growth
    } else if cur < base {
        EvidenceTrend::Decline
    } else {
        EvidenceTrend::Flat
    }
}

fn push_placeholder(
    placeholders: &mut Vec<PlaceholderSpec>,
    values: &mut LocalPlaceholderValues,
    seen: &mut BTreeSet<(u8, String)>,
    role: EvidenceRole,
    trend: EvidenceTrend,
    val: String,
) {
    if val.trim().is_empty() || placeholders.len() >= 24 {
        return;
    }
    let tag = role as u8;
    if !seen.insert((tag, val.clone())) {
        return;
    }
    let token = format!("{{{{F{}}}}}", placeholders.len());
    values.0.insert(token.clone(), val);
    placeholders.push(PlaceholderSpec { token, role, trend });
}

fn build_safe_evidence(
    branches: &[Branch],
    out: &LocalAnswer,
    all_facts: &[(Request, LocalFact)],
) -> (SafeEvidenceBundle, LocalPlaceholderValues) {
    let mut bundle = SafeEvidenceBundle {
        domain: branches
            .first()
            .and_then(|b| b.request.ops.first())
            .copied(),
        wants_explanation: branches.iter().any(|b| b.request.semantic.explain),
        wants_recommendation: branches.iter().any(|b| b.request.semantic.recommend),
        wants_risks: branches.iter().any(|b| b.request.semantic.wants_risks),
        wants_no_table: branches.iter().any(|b| b.request.semantic.wants_no_table),
        wants_efficiency: branches.iter().any(|b| b.request.semantic.asks_efficiency),
        wants_divergence: branches.iter().any(|b| b.request.semantic.asks_divergence),
        is_partial: out.trace.coverage == "PARTIAL",
        ..Default::default()
    };
    let mut values = LocalPlaceholderValues::default();
    let mut seen: BTreeSet<(u8, String)> = BTreeSet::new();
    let mut gaps: BTreeSet<u8> = BTreeSet::new();

    for (q, f) in all_facts {
        if let Some(p_col) = f
            .columns
            .iter()
            .position(|c| matches!(c.as_str(), "Период" | "Дата" | "На конец дня"))
        {
            if f.rows.len() == 2 {
                push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::PeriodReference,
                    EvidenceTrend::Neutral,
                    f.rows[0][p_col].clone(),
                );
                push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::PeriodTarget,
                    EvidenceTrend::Neutral,
                    f.rows[1][p_col].clone(),
                );
            } else if let Some(last) = f.rows.last() {
                push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::PeriodTarget,
                    EvidenceTrend::Neutral,
                    last[p_col].clone(),
                );
            }
        }

        if let Some(last) = f.rows.last()
            && q.semantic.group == Group::Period
        {
            let prev = (f.rows.len() == 2).then(|| &f.rows[0]);
            if let Some(pr) = prev {
                for (idx, col) in f.columns.iter().enumerate() {
                    let raw = &pr[idx];
                    match col.as_str() {
                        "Выручка, ₽" => push_placeholder(
                            &mut bundle.placeholders,
                            &mut values,
                            &mut seen,
                            EvidenceRole::ReferenceRevenue,
                            EvidenceTrend::Neutral,
                            format_rub_or_pct(raw, false),
                        ),
                        "Себестоимость, ₽" => push_placeholder(
                            &mut bundle.placeholders,
                            &mut values,
                            &mut seen,
                            EvidenceRole::ReferenceCost,
                            EvidenceTrend::Neutral,
                            format_rub_or_pct(raw, false),
                        ),
                        "Валовая прибыль, ₽" => push_placeholder(
                            &mut bundle.placeholders,
                            &mut values,
                            &mut seen,
                            EvidenceRole::ReferenceProfit,
                            EvidenceTrend::Neutral,
                            format_rub_or_pct(raw, false),
                        ),
                        "Маржинальность, %" | "Маржа, %" => push_placeholder(
                            &mut bundle.placeholders,
                            &mut values,
                            &mut seen,
                            EvidenceRole::ReferenceMarginPct,
                            EvidenceTrend::Neutral,
                            format_rub_or_pct(raw, true),
                        ),
                        _ => {}
                    }
                }
            }
            for (idx, col) in f.columns.iter().enumerate() {
                let raw = &last[idx];
                let trend = prev
                    .and_then(|pr| {
                        let a = pr[idx].parse::<Decimal>().ok()?;
                        let b = raw.parse::<Decimal>().ok()?;
                        Some(if b > a {
                            EvidenceTrend::Growth
                        } else if b < a {
                            EvidenceTrend::Decline
                        } else {
                            EvidenceTrend::Flat
                        })
                    })
                    .unwrap_or(EvidenceTrend::Neutral);
                match col.as_str() {
                    "Выручка, ₽" => push_placeholder(
                        &mut bundle.placeholders,
                        &mut values,
                        &mut seen,
                        EvidenceRole::Revenue,
                        trend,
                        format_rub_or_pct(raw, false),
                    ),
                    "Себестоимость, ₽" => push_placeholder(
                        &mut bundle.placeholders,
                        &mut values,
                        &mut seen,
                        EvidenceRole::Cost,
                        trend,
                        format_rub_or_pct(raw, false),
                    ),
                    "Валовая прибыль, ₽" => {
                        let prof_trend = if trend == EvidenceTrend::Neutral {
                            raw.parse::<Decimal>()
                                .ok()
                                .map_or(EvidenceTrend::Neutral, |d| {
                                    if d > Decimal::ZERO {
                                        EvidenceTrend::Positive
                                    } else if d < Decimal::ZERO {
                                        EvidenceTrend::Negative
                                    } else {
                                        EvidenceTrend::Zero
                                    }
                                })
                        } else {
                            trend
                        };
                        push_placeholder(
                            &mut bundle.placeholders,
                            &mut values,
                            &mut seen,
                            EvidenceRole::Profit,
                            prof_trend,
                            format_rub_or_pct(raw, false),
                        );
                    }
                    "Маржинальность, %" | "Маржа, %" => push_placeholder(
                        &mut bundle.placeholders,
                        &mut values,
                        &mut seen,
                        EvidenceRole::MarginPct,
                        trend,
                        format_rub_or_pct(raw, true),
                    ),
                    "Заказов" | "Заказов, шт." => push_placeholder(
                        &mut bundle.placeholders,
                        &mut values,
                        &mut seen,
                        EvidenceRole::OrdersCount,
                        trend,
                        raw.clone(),
                    ),
                    "Сумма заказов, ₽" => push_placeholder(
                        &mut bundle.placeholders,
                        &mut values,
                        &mut seen,
                        EvidenceRole::OrdersSum,
                        trend,
                        format_rub_or_pct(raw, false),
                    ),
                    "Задолженность, ₽" | "Сумма задолженности, ₽" => {
                        push_placeholder(
                            &mut bundle.placeholders,
                            &mut values,
                            &mut seen,
                            EvidenceRole::DebtSelected,
                            trend,
                            format_rub_or_pct(raw, false),
                        )
                    }
                    "Количество позиций" => push_placeholder(
                        &mut bundle.placeholders,
                        &mut values,
                        &mut seen,
                        EvidenceRole::StockPositions,
                        trend,
                        raw.clone(),
                    ),
                    _ => {}
                }
            }
        }

        if let Some(s) = &f.selection {
            push_placeholder(
                &mut bundle.placeholders,
                &mut values,
                &mut seen,
                EvidenceRole::SelectedCount,
                EvidenceTrend::Neutral,
                s.keys.len().to_string(),
            );
            push_placeholder(
                &mut bundle.placeholders,
                &mut values,
                &mut seen,
                EvidenceRole::PopulationCount,
                EvidenceTrend::Neutral,
                s.population.to_string(),
            );
            if s.unit == Unit::Rubles {
                let role = if q.ops.contains(&Debt) {
                    EvidenceRole::DebtSelected
                } else {
                    EvidenceRole::OrdersSum
                };
                push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    role,
                    EvidenceTrend::Neutral,
                    format!("{:.2} ₽", s.shown_sum),
                );
                if q.ops.contains(&Debt) && s.total > Decimal::ZERO {
                    push_placeholder(
                        &mut bundle.placeholders,
                        &mut values,
                        &mut seen,
                        EvidenceRole::DebtPopulation,
                        EvidenceTrend::Neutral,
                        format!("{:.2} ₽", s.total),
                    );
                }
            }
        }

        for (k, v) in &f.derived_values {
            match k.as_str() {
                "expected_payment_sum" => push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::ExpectedRepayment,
                    EvidenceTrend::Positive,
                    format!("{v} ₽"),
                ),
                "remaining_debt_sum" => push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::RemainingDebt,
                    EvidenceTrend::Neutral,
                    format!("{v} ₽"),
                ),
                "repayment_rate_pct" | "expected_share_of_population_pct" => push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::RepaymentSharePct,
                    EvidenceTrend::Neutral,
                    format!("{v}%"),
                ),
                "unit_ratio_cost" => push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::CostPerUnit,
                    EvidenceTrend::Neutral,
                    format!("{v} ₽"),
                ),
                "cost_ratio_pct" => push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::CostRatioPct,
                    EvidenceTrend::Neutral,
                    format!("{v}%"),
                ),
                "baseline_revenue" => push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::BaselineRevenue,
                    EvidenceTrend::Neutral,
                    format!("{v} ₽"),
                ),
                "baseline_cost" => push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::BaselineCost,
                    EvidenceTrend::Neutral,
                    format!("{v} ₽"),
                ),
                "baseline_profit" => push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::BaselineProfit,
                    EvidenceTrend::Neutral,
                    format!("{v} ₽"),
                ),
                "baseline_margin_pct" => push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::BaselineMarginPct,
                    EvidenceTrend::Neutral,
                    format!("{v}%"),
                ),
                "projected_revenue" => push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::ProjectedRevenue,
                    trend_vs_derived(&f.derived_values, "baseline_revenue", v),
                    format!("{v} ₽"),
                ),
                "projected_cost" | "counterfactual_cost" => push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::ProjectedCost,
                    trend_vs_derived(&f.derived_values, "baseline_cost", v),
                    format!("{v} ₽"),
                ),
                "counterfactual_profit" | "needed_revenue" => push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    if k == "needed_revenue" {
                        EvidenceRole::ProjectedRevenue
                    } else {
                        EvidenceRole::ProjectedProfit
                    },
                    if k == "needed_revenue" {
                        EvidenceTrend::Neutral
                    } else {
                        trend_vs_derived(&f.derived_values, "baseline_profit", v)
                    },
                    format!("{v} ₽"),
                ),
                "projected_margin_pct" => push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::ProjectedMarginPct,
                    trend_vs_derived(&f.derived_values, "baseline_margin_pct", v),
                    format!("{v}%"),
                ),
                "counterfactual_delta" => push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::ProfitDelta,
                    if v == "0.00" {
                        EvidenceTrend::Zero
                    } else if v.starts_with('-') {
                        EvidenceTrend::Negative
                    } else {
                        EvidenceTrend::Positive
                    },
                    format!("{v} ₽"),
                ),
                "scenario_1_revenue" => push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::AltProjectedRevenue,
                    trend_vs_derived(&f.derived_values, "baseline_revenue", v),
                    format!("{v} ₽"),
                ),
                "scenario_1_cost" => push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::AltProjectedCost,
                    trend_vs_derived(&f.derived_values, "baseline_cost", v),
                    format!("{v} ₽"),
                ),
                "scenario_1_profit" => push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::AltProjectedProfit,
                    trend_vs_derived(&f.derived_values, "baseline_profit", v),
                    format!("{v} ₽"),
                ),
                "scenario_1_margin_pct" => push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::AltProjectedMarginPct,
                    trend_vs_derived(&f.derived_values, "baseline_margin_pct", v),
                    format!("{v}%"),
                ),
                "scenario_1_delta" => push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::AltProfitDelta,
                    if v == "0.00" {
                        EvidenceTrend::Zero
                    } else if v.starts_with('-') {
                        EvidenceTrend::Negative
                    } else {
                        EvidenceTrend::Positive
                    },
                    format!("{v} ₽"),
                ),
                "null_cost_lines" => {
                    let has_issue = v != "0";
                    if has_issue && gaps.insert(0) {
                        bundle.data_gaps.push(DataGapKind::MissingPurchasePrices);
                    }
                    push_placeholder(
                        &mut bundle.placeholders,
                        &mut values,
                        &mut seen,
                        EvidenceRole::NullCostCount,
                        if has_issue {
                            EvidenceTrend::IssueDetected
                        } else {
                            EvidenceTrend::Clean
                        },
                        v.clone(),
                    );
                }
                "zero_cost_lines" => {
                    let has_issue = v != "0";
                    if has_issue && gaps.insert(1) {
                        bundle.data_gaps.push(DataGapKind::ZeroPurchasePrices);
                    }
                    push_placeholder(
                        &mut bundle.placeholders,
                        &mut values,
                        &mut seen,
                        EvidenceRole::ZeroCostCount,
                        if has_issue {
                            EvidenceTrend::IssueDetected
                        } else {
                            EvidenceTrend::Clean
                        },
                        v.clone(),
                    );
                }
                "advances_sum" => {
                    if v != "0" && v != "0.00" && gaps.insert(4) {
                        bundle.data_gaps.push(DataGapKind::CustomerAdvancesPresent);
                    }
                    push_placeholder(
                        &mut bundle.placeholders,
                        &mut values,
                        &mut seen,
                        EvidenceRole::AdvanceCreditSum,
                        EvidenceTrend::Neutral,
                        format!("{v} ₽"),
                    );
                }
                _ => {}
            }
        }

        if (q.ops.contains(&Profit) || q.ops.contains(&Margin) || q.ops.contains(&Markup))
            && gaps.insert(2)
        {
            bundle.data_gaps.push(DataGapKind::IndirectExpensesExcluded);
        }
    }

    for sec in &out.sections {
        for m in &sec.metrics {
            if m.kind == "share" {
                let conc = m
                    .value
                    .parse::<Decimal>()
                    .ok()
                    .map_or(EvidenceTrend::Neutral, |p| {
                        if p > Decimal::from(50) {
                            EvidenceTrend::HighConcentration
                        } else {
                            EvidenceTrend::ModerateConcentration
                        }
                    });
                push_placeholder(
                    &mut bundle.placeholders,
                    &mut values,
                    &mut seen,
                    EvidenceRole::RepaymentSharePct,
                    conc,
                    format!("{}%", m.value),
                );
            }
        }
    }
    if bundle.placeholders.is_empty() && !out.structured_data.rows.is_empty() {
        push_placeholder(
            &mut bundle.placeholders,
            &mut values,
            &mut seen,
            EvidenceRole::SelectedCount,
            EvidenceTrend::Neutral,
            out.structured_data.rows.len().to_string(),
        );
    }
    (bundle, values)
}

fn apply_synthesis(out: &mut LocalAnswer, synth: ValidatedSynthesis, branches: &[Branch]) {
    let mut additions = Vec::new();
    let wants_narrative = branches.iter().any(|b| {
        b.request.semantic.wants_risks
            || b.request.semantic.recommend
            || b.request.semantic.explain
            || b.request.semantic.wants_no_table
    });

    // Keep the model's evidence visible if its analysis only gives qualitative conclusions.
    let simulated = out.llm.source == "mock";
    let show_evidence = !simulated
        && (out.answer.trim().is_empty() || wants_narrative || !synth.analysis_has_token);
    if !synth.headline.trim().is_empty() && show_evidence {
        additions.push(synth.headline.clone());
        out.trace.claims.push(BoundClaim {
            fact: 0,
            predicate: "Headline".into(),
            metric: None,
            statement: synth.headline,
        });
    }
    if show_evidence && !synth.facts.is_empty() {
        let fact_lines: Vec<_> = synth
            .facts
            .iter()
            .filter(|f| !out.answer.contains(f.as_str()))
            .cloned()
            .collect();
        if !fact_lines.is_empty() {
            for statement in &fact_lines {
                out.trace.claims.push(BoundClaim {
                    fact: 0,
                    predicate: "Fact".into(),
                    metric: None,
                    statement: statement.clone(),
                });
            }
            additions.push(format!("Ключевые факты:\n- {}", fact_lines.join("\n- ")));
        }
    }
    if !simulated && !synth.analysis.trim().is_empty() && !out.answer.contains(&synth.analysis) {
        out.trace.claims.push(BoundClaim {
            fact: 0,
            predicate: "Analysis".into(),
            metric: None,
            statement: synth.analysis.clone(),
        });
        additions.push(format!("Анализ: {}", synth.analysis));
    }
    if !synth.hypotheses.is_empty()
        && (!simulated || branches.iter().any(|b| b.request.semantic.wants_risks))
    {
        for h in &synth.hypotheses {
            out.trace.claims.push(BoundClaim {
                fact: 0,
                predicate: "Hypothesis".into(),
                metric: None,
                statement: h.clone(),
            });
        }
        additions.push(format!("Гипотезы:\n- {}", synth.hypotheses.join("\n- ")));
    }
    if !synth.recommendations.is_empty() {
        for r in &synth.recommendations {
            out.trace.claims.push(BoundClaim {
                fact: 0,
                predicate: "Recommendation".into(),
                metric: None,
                statement: r.clone(),
            });
        }
        additions.push(format!(
            "Рекомендации:\n- {}",
            synth.recommendations.join("\n- ")
        ));
    }
    if !synth.data_gaps.is_empty() {
        for g in &synth.data_gaps {
            out.trace.claims.push(BoundClaim {
                fact: 0,
                predicate: "DataGap".into(),
                metric: None,
                statement: g.clone(),
            });
        }
        additions.push(format!(
            "Ограничения данных:\n- {}",
            synth.data_gaps.join("\n- ")
        ));
    }
    if !additions.is_empty() {
        if !out.answer.trim().is_empty() {
            out.answer.push_str("\n\n");
        }
        out.answer.push_str(&additions.join("\n\n"));
        if let Some(sec) = out.sections.first_mut() {
            sec.summary = out.answer.clone();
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
    baseline: Option<&engine::dialogue::BaselineSnapshot>,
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
            && f.derived_values.is_empty()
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
                if !f.derived_values.contains_key("expected_payment_sum") {
                    section.summary.push_str(&format!(
                        "\nНа выбранные позиции приходится {rounded:.2}% общей суммы."
                    ));
                }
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
    let mut baseline_compared = false;
    if q.semantic.compare_baseline
        && let Some(base) = baseline
        && let Some(cur_sel) = selection
    {
        let base_count = base.count;
        let cur_count = f.matched.unwrap_or(cur_sel.matched);
        let base_amt = base.base_sum.unwrap_or(Decimal::ZERO);
        let cur_amt = cur_sel.shown_sum;
        let amt_diff = cur_amt - base_amt;
        let cur_exp = f
            .derived_values
            .get("expected_payment_sum")
            .and_then(|v| v.parse::<Decimal>().ok());
        let exp_note = match (base.expected_sum, cur_exp) {
            (Some(be), Some(ce)) => format!(
                "; ожидаемый возврат: {ce:.2} ₽ против {be:.2} ₽ (разница {:+.2} ₽)",
                ce - be
            ),
            _ => String::new(),
        };
        section.summary.push_str(&format!(
            "\nСравнение с первоначальной выборкой: участников {cur_count} против {base_count}; сумма базы {cur_amt:.2} ₽ против {base_amt:.2} ₽ (разница {amt_diff:+.2} ₽){exp_note}."
        ));
        baseline_compared = true;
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
                    Dimension::ItemWarehouse => {
                        (has("Склад") && has("Товар"))
                            || q.is_count(step.op)
                            || q.semantic.goals.count
                    }
                    Dimension::Reason => has("Проблема"),
                    _ => has("Период") || has("Дата"),
                },
                Period => !f.rows.is_empty() || q.is_count(step.op),
                Having => selection.is_some(),
                Sort => f.metric.is_some() || step.op == Largest,
                Limit => f.rows.len() <= q.limit.unwrap_or(usize::MAX),
                Count => selection.is_some() || q.is_count(step.op) && !f.rows.is_empty(),
                SelectedSum | Total => additive,
                Share => {
                    ratio
                        || f.derived_values
                            .contains_key("expected_share_of_population_pct")
                }
                Fields => {
                    (!q.semantic.phone || has("Телефон"))
                        && (!q.semantic.email || has("Электронная почта"))
                }
                Explanation => {
                    explained || q.semantic.group == Dimension::Reason && has("Проблема")
                }
                Recommendation => has("Рекомендация"),
                Risk => false,
                Reference => selection.is_some_and(|s| {
                    s.keys.iter().all(|k| q.semantic.selected.contains(k))
                        && if q.semantic.post_filter.is_some() {
                            s.matched <= q.semantic.selected.len()
                        } else {
                            s.matched == q.semantic.selected.len()
                        }
                }),
                Cost => has("Себестоимость"),
                Comparison => f.rows.len() >= 2 && has("Изменение"),
                DerivedRatio => f.derived_values.contains_key("unit_ratio_cost"),
                Scenario => f.derived_values.contains_key("expected_payment_sum"),
                Counterfactual => match q.semantic.scenario.as_ref().map(|s| &s.kind) {
                    Some(engine::ScenarioKind::RateScenario {
                        variants,
                        compare_alternatives,
                    }) => {
                        let values = &f.derived_values;
                        !f.incomplete
                            && variants.len() == if *compare_alternatives { 2 } else { 1 }
                            && (!*compare_alternatives
                                || values.contains_key("rate_scenario_winner")
                                    && values.contains_key("rate_scenario_gap"))
                            && values
                                .get("rate_scenario_count")
                                .and_then(|v| v.parse::<usize>().ok())
                                == Some(variants.len())
                            && values.contains_key("counterfactual_profit")
                            && (0..variants.len()).all(|i| {
                                [
                                    "revenue",
                                    "cost",
                                    "profit",
                                    "delta",
                                    "margin_pct",
                                    "margin_delta_pp",
                                ]
                                .iter()
                                .all(|field| values.contains_key(&format!("scenario_{i}_{field}")))
                            })
                    }
                    _ => {
                        f.derived_values.contains_key("counterfactual_profit")
                            || f.derived_values.contains_key("needed_revenue")
                    }
                },
                PostFilter => f.derived_values.contains_key("scenario_count"),
                BaselineComparison => baseline_compared,
            };
        trace.obligations.push(ObligationCheck {
            branch: index,
            operation: format!("{:?}", step.op),
            requirement: format!("{need:?}"),
            satisfied: ok,
        });
        if !ok && issue.is_none() && f.matched != Some(0) && !matches!(need, Recommendation | Risk)
        {
            f.warnings.push(
                match need {
                    Share => {
                        "Невозможно подтвердить долю: нужна ненулевая база и одинаковые единицы."
                    }
                    Reference => "Исходная выборка изменилась. Выполните исходный запрос повторно.",
                    Explanation => "Данные не подтверждают запрошенное объяснение.",
                    Fields => "Не все запрошенные поля доступны для этой выборки.",
                    DerivedRatio => "Невозможно подтвердить удельный показатель при нулевой базе.",
                    Scenario => "Сценарный расчёт не подтверждён для выбранной совокупности.",
                    Counterfactual => "Недостаточно данных базового или целевого периода для контрфактического расчёта.",
                    PostFilter => "Пост-сценарный фильтр не применён.",
                    BaselineComparison => "Отсутствует сохранённая первоначальная выборка для сравнения.",
                    _ => "Часть условий запроса не подтверждена.",
                }
                .into(),
            );
        }
    }
}

#[cfg(test)]
mod rc7_tests {
    use super::*;
    use gateway::{Gateway, GatewayConfig};
    use sqlx::SqlitePool;

    #[test]
    fn rc13_shuffled_customer_keys_same_name_and_missing_period() {
        use engine::ColumnUnit::{Rubles, Text};
        let make = |keys: [&str; 2], values: [&str; 2]| {
            let mut f = LocalFact::table(&["Период", "Контрагент", "Сумма"], &[]);
            f.metric = Some(2);
            f.column_units = vec![Text, Text, Rubles];
            f.selection = Some(plan::Selection {
                unit: Unit::Rubles,
                population: 2,
                total: Decimal::ZERO,
                matched: 2,
                matched_sum: Decimal::ZERO,
                shown_sum: Decimal::ZERO,
                keys: keys.map(String::from).into(),
            });
            f.rows = values
                .map(|v| vec!["2026-11".into(), "Тёзка".into(), v.into()])
                .into();
            f
        };
        let mut sales = make(["a", "b"], ["20", "10"]);
        let mut profits = make(["b", "a"], ["8", "3"]);
        assert!(join_customers(&mut sales, &profits, false));
        assert_eq!(sales.rows[0][3], "3");
        assert_eq!(sales.rows[1][3], "8");
        profits.rows[0][0] = "2026-09".into();
        assert!(!join_customers(&mut sales, &profits, false));
        assert_eq!(sales.rows[1][4], "—");
        assert!(!join_customers(
            &mut sales,
            &make(["a", "a"], ["1", "2"]),
            false
        ));
    }

    #[tokio::test]
    async fn rc13_company_is_not_a_filter_and_unknown_cost_stays_missing() -> Result<()> {
        let (app, pool) = setup_test_app().await?;
        let gw = app.gateway.read().await;
        sqlx::query("INSERT INTO Catalog_Организации VALUES ('o2','ООО Компания','7702')")
            .execute(&pool)
            .await?;
        for text in [
            "Какую выручку компания получила за август 2026?",
            "Выручка компании выросла за август 2026?",
        ] {
            let mut q = engine::parse(text.to_owned(), app.today);
            engine::resolve(&pool, &mut q).await?;
            assert!(q.org.is_none() && !q.missing_entity);
        }
        sqlx::query("UPDATE Catalog_Номенклатура SET ЦенаЗакупки=NULL WHERE Ref_Key='i1'")
            .execute(&pool)
            .await?;
        let (out, _) = answer(
            &app,
            &pool,
            &gw,
            "Топ-5 клиентов по выручке за август 2026, прибыль и маржинальность.",
            None,
        )
        .await;
        assert_eq!(out.trace.coverage, "PARTIAL");
        assert!(
            out.trace
                .obligations
                .iter()
                .any(|o| !o.satisfied && o.operation == "Profit")
        );
        assert_eq!(out.structured_data.rows.len(), 5);
        assert_eq!(
            out.structured_data.columns,
            ["Период", "Контрагент", "Выручка, ₽"]
        );
        Ok(())
    }

    #[tokio::test]
    async fn rc13_rejected_plan_keeps_sales_scope_and_signed_balances() -> Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (app, pool) = setup_test_app().await?;
        sqlx::query(
            "INSERT INTO Document_ПоступлениеДенежныхСредств VALUES
            ('settled','1','2026-10-10',1,'o1','c6','ord6','6000000',''),
            ('advance','2','2026-10-10',1,'o1','c5','ord5','5000001',''),
            ('future','3','2026-12-02',1,'o1','c4','ord4','4000000','')",
        )
        .execute(&pool)
        .await?;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}/api/v1/chat/completions", listener.local_addr()?);
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0; 32768];
            let n = socket.read(&mut buf).await.unwrap();
            let payload = String::from_utf8_lossy(&buf[..n]);
            assert!(payload.contains("permitted=Revenue,Debt;"));
            for raw in ["Клиент", "2026", "август", "6000000", "ord6"] {
                assert!(!payload.contains(raw));
            }
            let body = r#"{"choices":[{"message":{"role":"assistant","content":"{}"},"finish_reason":"stop"}]}"#;
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
        });
        let dir = std::path::Path::new(".private").join(format!("rc13_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let gw =
            Gateway::for_test_loopback("polza", "deepseek/deepseek-v4.1-flash-1214", url, &dir)?;
        let (out, _) = answer(
            &app,
            &pool,
            &gw,
            "Топ-3 клиентов по выручке за август 2026 и их текущая задолженность.",
            None,
        )
        .await;
        assert_eq!(out.trace.failure_stage.as_deref(), Some("Plan"));
        assert!(out.llm.fallback && !out.llm.answer_valid && !out.llm.plan_valid);
        assert_eq!(out.trace.coverage, "PARTIAL");
        assert_eq!(out.llm.network_calls, 1);
        server.await?;
        let grid = out.structured_data;
        assert_eq!(grid.rows.len(), 3);
        assert_eq!(grid.columns.len(), 4);
        for (row, (name, net)) in grid.rows.iter().zip([
            ("Клиент 6", "0.00"),
            ("Клиент 5", "-1.00"),
            ("Клиент 4", "4000000.00"),
        ]) {
            assert_eq!(row[0], "2026-08");
            assert_eq!(row[1], name);
            assert_eq!(row[3], net);
        }
        assert!(!out.answer.contains("Всё время"));
        Ok(())
    }

    async fn setup_test_app() -> anyhow::Result<(App, SqlitePool)> {
        let pool = SqlitePool::connect("sqlite::memory:").await?;
        sqlx::query(
            "CREATE TABLE Catalog_Организации (Ref_Key TEXT PRIMARY KEY, Description TEXT, ИНН TEXT);
             CREATE TABLE Catalog_Склады (Ref_Key TEXT PRIMARY KEY, Description TEXT);
             CREATE TABLE Catalog_Контрагенты (
                Ref_Key TEXT PRIMARY KEY, Code TEXT, Description TEXT, ТипКонтрагента TEXT,
                ИНН TEXT, Телефон TEXT, ЭлектроннаяПочта TEXT, Адрес TEXT,
                ДатаРождения TEXT, КонтактноеЛицо TEXT, КаналПродаж TEXT,
                ОсновнойМенеджер_Key TEXT, DeletionMark INTEGER, Комментарий TEXT
             );
             CREATE TABLE Catalog_Номенклатура (
                Ref_Key TEXT PRIMARY KEY, Code TEXT, Description TEXT, Группа TEXT,
                ЕдиницаИзмерения TEXT, ЦенаЗакупки TEXT, ЦенаПродажи TEXT, DeletionMark INTEGER
             );
             CREATE TABLE Catalog_Сотрудники (
                Ref_Key TEXT PRIMARY KEY, Code TEXT, ФизическоеЛицо_Key TEXT,
                Description TEXT, Должность TEXT, Оклад TEXT, Организация_Key TEXT
             );
             CREATE TABLE Document_ЗаказКлиента (
                Ref_Key TEXT PRIMARY KEY, Number TEXT, Date TEXT, Posted INTEGER, DeletionMark INTEGER,
                Организация_Key TEXT, Контрагент_Key TEXT, Менеджер_Key TEXT,
                Статус TEXT, СуммаДокумента TEXT, АдресДоставки TEXT, Комментарий TEXT
             );
             CREATE TABLE Document_ЗаказКлиента_Товары (
                Ref_Key TEXT, LineNumber INTEGER, Номенклатура_Key TEXT, Склад_Key TEXT,
                Количество TEXT, Цена TEXT, СкидкаПроцент TEXT, Сумма TEXT
             );
             CREATE TABLE Document_РеализацияТоваровУслуг (
                Ref_Key TEXT PRIMARY KEY, Number TEXT, Date TEXT, Posted INTEGER, DeletionMark INTEGER,
                ЗаказКлиента_Key TEXT, Организация_Key TEXT, Контрагент_Key TEXT, СуммаДокумента TEXT
             );
             CREATE TABLE Document_ПоступлениеДенежныхСредств (
                Ref_Key TEXT PRIMARY KEY, Number TEXT, Date TEXT, Posted INTEGER,
                Организация_Key TEXT, Контрагент_Key TEXT, ЗаказКлиента_Key TEXT,
                СуммаДокумента TEXT, НазначениеПлатежа TEXT
             );
             CREATE TABLE AccumulationRegister_ТоварыНаСкладах (
                Period TEXT, Recorder TEXT, RecordType TEXT,
                Номенклатура_Key TEXT, Склад_Key TEXT, Количество TEXT
             );
             CREATE TABLE Document_НачислениеЗарплаты (
                Период TEXT, Организация_Key TEXT, Сотрудник_Key TEXT,
                Начислено TEXT, НДФЛ TEXT, КВыплате TEXT
             );
             CREATE TABLE InformationRegister_Сообщения (
                Номер TEXT, Дата TEXT, Канал TEXT, Направление TEXT,
                Контрагент_Key TEXT, ЗаказКлиента_Key TEXT, Текст TEXT
             );",
        )
        .execute(&pool)
        .await?;

        sqlx::query(
            "INSERT INTO Catalog_Организации VALUES ('o1','Орг','7701');
             INSERT INTO Catalog_Склады VALUES ('w1','Основной');
             INSERT INTO Catalog_Номенклатура VALUES ('i1','I1','Товар1','Г1','шт','600','1000',0);
             INSERT INTO Catalog_Номенклатура VALUES ('i2','I2','Товар2','Г1','шт','500','1000',0);",
        )
        .execute(&pool)
        .await?;

        for k in 1..=6 {
            let amt = k * 1_000_000;
            sqlx::query(&format!(
                "INSERT INTO Catalog_Контрагенты VALUES ('c{k}','C{k}','Клиент {k}','Юридическое лицо','770{k}','+7900{k}','c{k}@ex.invalid','г.','1990-01-01','К','С','e1',0,'');
                 INSERT INTO Document_ЗаказКлиента VALUES ('ord{k}','О-{k}','2026-08-10T10:00:00',1,0,'o1','c{k}','e1','Закрыт','{amt}.00','','');
                 INSERT INTO Document_ЗаказКлиента_Товары VALUES ('ord{k}',1,'i1','w1','{}','1000','0','{amt}.00');
                 INSERT INTO Document_РеализацияТоваровУслуг VALUES ('r{k}','Р-{k}','2026-08-12T10:00:00',1,0,'ord{k}','o1','c{k}','{amt}.00');",
                 amt / 1000
            ))
            .execute(&pool)
            .await?;
        }
        // Sep sales with 50% cost / 50% margin vs Aug 40% margin (paid in full so debt balances remain c1..c6)
        sqlx::query(
            "INSERT INTO Document_ЗаказКлиента VALUES ('ord_sep','О-9','2026-09-10T10:00:00',1,0,'o1','c1','e1','Закрыт','2000000.00','','');
             INSERT INTO Document_ЗаказКлиента_Товары VALUES ('ord_sep',1,'i2','w1','2000','1000','0','2000000.00');
             INSERT INTO Document_РеализацияТоваровУслуг VALUES ('r_sep','Р-9','2026-09-12T10:00:00',1,0,'ord_sep','o1','c1','2000000.00');
             INSERT INTO Document_ПоступлениеДенежныхСредств VALUES ('p_sep','П-9','2026-09-13T10:00:00',1,'o1','c1','ord_sep','2000000.00','Оплата');
             INSERT INTO AccumulationRegister_ТоварыНаСкладах VALUES ('2026-01-01T00:00:00','init','Receipt','i1','w1','5');
             INSERT INTO AccumulationRegister_ТоварыНаСкладах VALUES ('2026-01-01T00:00:00','init','Receipt','i2','w1','7');",
        )
        .execute(&pool)
        .await?;

        let dir = std::env::temp_dir().join(format!("pg_rc7_report_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let gw = Gateway::from_config(GatewayConfig {
            provider_id: "mock".into(),
            base_url: None,
            model: None,
            api_key: None,
            timeout_secs: 5,
            retries: 0,
            min_group: 5,
            temperature_zero: true,
            custom_admin_approved: false,
            routing: Default::default(),
        })
        .await?;
        let ds_path = dir.join("test.sqlite");
        std::fs::File::create(&ds_path)?;
        let app = App {
            today: "2026-12-01".parse()?,
            databases: Default::default(),
            dialogues: Default::default(),
            gateway: tokio::sync::RwLock::new(gw),
            saved: Default::default(),
            store: crate::profiles::Store(dir.join("providers.dpapi")),
            restore_failed: false,
            dataset: ds_path,
            history: pool.clone(),
            report: Default::default(),
            scopes: Default::default(),
            polza_catalog: Default::default(),
        };
        Ok((app, pool))
    }

    #[tokio::test]
    async fn r01_r02_r03_and_stock_count_work_end_to_end() -> anyhow::Result<()> {
        let (app, pool) = setup_test_app().await?;
        let gw = app.gateway.read().await;

        // R01: Top-5 debtors repay 40% + share of population
        // Total debt = 1+2+3+4+5+6 = 21M; Top-5 = 2+3+4+5+6 = 20M; 40% = 8M; 8M / 21M = 38.10%
        let (r1, ctx1) = answer(
            &app,
            &pool,
            &gw,
            "Какую сумму можно ожидать от топ-5 должников, если они погасят 40% задолженности, и сколько это процентов от всей задолженности?",
            None,
        )
        .await;
        assert_eq!(r1.trace.coverage, "COMPLETE");
        assert!(
            r1.answer.contains("8000000.00"),
            "R01 answer: {}",
            r1.answer
        );
        assert!(r1.answer.contains("38.10%"), "R01 share: {}", r1.answer);

        // R02 chain: top-3 (6+5+4 = 15M) -> quarter (25% -> 3.75M) -> exclude < 1.2M (keeps c6:1.5M, c5:1.25M; excludes c4:1.0M) -> compare baseline
        let (r2a, ctx2a) =
            answer(&app, &pool, &gw, "Оставь только первых трёх", ctx1.as_ref()).await;
        let unmet: Vec<_> = r2a
            .trace
            .obligations
            .iter()
            .filter(|o| !o.satisfied)
            .map(|o| format!("{}:{}", o.operation, o.requirement))
            .collect();
        assert_eq!(
            r2a.trace.coverage,
            "COMPLETE",
            "r1.plan={:?} ctx1_keys={:?} r2a_plan={:?} unmet={:?} binding={}",
            r1.trace.plan,
            ctx1.as_ref().map(|c| c.keys.len()),
            r2a.trace.plan,
            unmet,
            r2a.trace.binding
        );
        assert_eq!(r2a.structured_data.rows.len(), 3);

        let (r2b, ctx2b) = answer(
            &app,
            &pool,
            &gw,
            "А если они вернут только четверть?",
            ctx2a.as_ref(),
        )
        .await;
        assert_eq!(r2b.trace.coverage, "COMPLETE");
        assert!(r2b.answer.contains("3750000.00"), "R02b: {}", r2b.answer);

        let (r2c, ctx2c) = answer(
            &app,
            &pool,
            &gw,
            "Исключи тех, кто перечислит меньше 1 200 тыс",
            ctx2b.as_ref(),
        )
        .await;
        assert_eq!(r2c.trace.coverage, "COMPLETE");
        assert_eq!(r2c.structured_data.rows.len(), 2);
        assert!(r2c.answer.contains("2750000.00"), "R02c: {}", r2c.answer);

        let (r2d, _) = answer(
            &app,
            &pool,
            &gw,
            "Сравни с первоначальной выборкой",
            ctx2c.as_ref(),
        )
        .await;
        assert_eq!(r2d.trace.coverage, "COMPLETE");
        assert!(
            r2d.answer.contains("Сравнение с первоначальной выборкой"),
            "R02d: {}",
            r2d.answer
        );

        // R03: Cost per 100 revenue in Sep 2026 (50.00) + profit at Aug margin (40% of 2M = 800,000; delta = -200,000)
        let (r3, _) = answer(
            &app,
            &pool,
            &gw,
            "Сколько рублей себестоимости приходилось на каждые 100 рублей выручки в сентябре 2026 года и какой была бы прибыль при марже августа?",
            None,
        )
        .await;
        assert_eq!(r3.trace.coverage, "COMPLETE");
        assert!(
            r3.answer.contains("50.00 ₽ себестоимости"),
            "R03 ratio: {}",
            r3.answer
        );
        assert!(
            r3.answer.contains("800000.00 ₽"),
            "R03 counterfactual: {}",
            r3.answer
        );

        // Stock count-only suppresses per-item bloat table
        let (st_cnt, _) = answer(
            &app,
            &pool,
            &gw,
            "Количество складских позиций с остатком менее 12 единиц",
            None,
        )
        .await;
        let st_unmet: Vec<_> = st_cnt
            .trace
            .obligations
            .iter()
            .filter(|o| !o.satisfied)
            .map(|o| format!("{}:{}", o.operation, o.requirement))
            .collect();
        assert_eq!(
            st_cnt.trace.coverage, "COMPLETE",
            "st_cnt unsupported={:?} unmet={:?} warnings={:?}",
            st_cnt.trace.unsupported, st_unmet, st_cnt.warnings
        );
        assert_eq!(
            st_cnt.structured_data.columns,
            vec!["Дата", "Количество позиций", "Суммарный остаток"]
        );
        assert_eq!(st_cnt.structured_data.rows.len(), 1);
        assert_eq!(st_cnt.structured_data.rows[0][1], "2");

        // Unsupported formula never claims COMPLETE
        let (unsup, _) = answer(
            &app,
            &pool,
            &gw,
            "Рассчитай медиану и дисперсию выручки за сентябрь 2026 года",
            None,
        )
        .await;
        assert_eq!(unsup.trace.coverage, "PARTIAL");
        Ok(())
    }

    #[tokio::test]
    async fn rc8_fixes_all_defects_and_enforces_cloud_privacy() -> anyhow::Result<()> {
        let (app, pool) = setup_test_app().await?;
        let gw = app.gateway.read().await;

        // 1 & 2: 35% repayment scenario -> COMPLETE, typed rubles unit, compact detail_columns
        let (rep35, _) = answer(
            &app,
            &pool,
            &gw,
            "Какая сумма поступит, если должники вернут 35% задолженности?",
            None,
        )
        .await;
        assert_eq!(
            rep35.trace.coverage, "COMPLETE",
            "warnings={:?}",
            rep35.warnings
        );
        assert!(
            rep35.answer.contains("7350000.00"),
            "rep35={}",
            rep35.answer
        );
        assert!(
            rep35
                .structured_data
                .column_units
                .iter()
                .all(|u| u == "text" || u == "rubles"),
            "units={:?}",
            rep35.structured_data.column_units
        );
        assert!(!rep35.structured_data.detail_columns.is_empty());
        assert_eq!(rep35.trace.focus, "CreditRisk");
        assert_eq!(rep35.llm.network_calls, 0);
        assert!(rep35.llm.model_contribution.contains("симуляция"));

        let (empty, _) = answer(&app, &pool, &gw, "Выручка за декабрь 2030 года", None).await;
        assert_eq!(empty.trace.coverage, "NO_DATA");
        assert_eq!(empty.llm.attempts, 1);
        assert!(empty.llm.plan_valid && !empty.llm.answer_valid);

        // 3: Cost-structure counterfactual (Sep 2026 at Aug 2026 cost ratio 60% -> cost 1.2M, profit 800k, delta -200k)
        let (cf, _) = answer(
            &app,
            &pool,
            &gw,
            "Какова была бы валовая прибыль за сентябрь 2026 года при августовской структуре затрат?",
            None,
        )
        .await;
        assert_eq!(cf.trace.coverage, "COMPLETE", "warnings={:?}", cf.warnings);
        assert!(cf.answer.contains("1200000.00"), "cf cost={}", cf.answer);
        assert!(cf.answer.contains("800000.00"), "cf profit={}", cf.answer);

        // 4: Independent two-threshold Orders + Debt join -> COMPLETE, no false clarification
        let (joined, _) = answer(
            &app,
            &pool,
            &gw,
            "Покажи клиентов с суммой заказов свыше 1 500 000 рублей и текущей задолженностью более 2 500 000 рублей",
            None,
        )
        .await;
        assert_eq!(joined.trace.coverage, "COMPLETE");
        assert!(!joined.clarification_required);
        assert_eq!(joined.structured_data.rows.len(), 4);

        // 5 & 11: Risks + recommendations + no_table (fresh scope window)
        app.scopes.lock().await.clear();
        let (risks, _) = answer(
            &app,
            &pool,
            &gw,
            "Какие финансовые риски по задолженности и какие управленческие рекомендации можно предложить без таблицы?",
            None,
        )
        .await;
        assert!(risks.structured_data.no_table);
        assert!(
            risks.answer.contains("Рекомендации:"),
            "risks={} mode={} src={} cats={:?} priv={} warnings={:?}",
            risks.answer,
            risks.llm.mode_label,
            risks.llm.source,
            risks.trace.categories,
            risks.privacy_summary,
            risks.warnings
        );
        let dedup_len = risks
            .warnings
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len();
        assert_eq!(risks.warnings.len(), dedup_len);

        // 6: Period retention on follow-up even after PARTIAL turn
        let (p1, ctx_p1) = answer(
            &app,
            &pool,
            &gw,
            "Какая выручка за август 2026 года и медиана?",
            None,
        )
        .await;
        assert_eq!(p1.trace.coverage, "PARTIAL");
        assert!(ctx_p1.is_some());
        let (p2, _) = answer(
            &app,
            &pool,
            &gw,
            "Добавь количество заказов",
            ctx_p1.as_ref(),
        )
        .await;
        assert_eq!(p2.trace.coverage, "COMPLETE");
        assert_eq!(p2.structured_data.rows.len(), 1);
        assert_eq!(p2.structured_data.rows[0][0], "2026-08");
        assert!(
            p2.structured_data
                .columns
                .contains(&"Проведено заказов".into()),
            "cols={:?}",
            p2.structured_data.columns
        );

        // D05: only the profit calculation reads purchase costs for this audit.
        sqlx::query("UPDATE Catalog_Номенклатура SET ЦенаЗакупки='0' WHERE Ref_Key='i1'")
            .execute(&pool)
            .await?;
        let (priced, _) = answer(
            &app,
            &pool,
            &gw,
            "Проверь закупочные цены, выручку и прибыль за август 2026 года",
            None,
        )
        .await;
        assert_eq!(priced.answer.matches("Аудит закупочных цен").count(), 1);
        assert!(priced.answer.contains("По строкам реализаций: нулевых 6"));
        sqlx::query("UPDATE Catalog_Номенклатура SET ЦенаЗакупки='600' WHERE Ref_Key='i1'")
            .execute(&pool)
            .await?;
        // 7 & 8: Purchase-price audit distinguishing NULL vs 0 (and not Shortage!)
        sqlx::query(
            "INSERT INTO Catalog_Номенклатура VALUES ('i_null','IN','ТоварNull','Г1','шт',NULL,'1000',0);
             INSERT INTO Catalog_Номенклатура VALUES ('i_zero','IZ','ТоварZero','Г1','шт','0','1000',0);
             INSERT INTO Document_ЗаказКлиента VALUES ('ord_oct','О-10','2026-10-10T10:00:00',1,0,'o1','c1','e1','Закрыт','2000.00','','');
             INSERT INTO Document_ЗаказКлиента_Товары VALUES ('ord_oct',1,'i_null','w1','1','1000','0','1000.00');
             INSERT INTO Document_ЗаказКлиента_Товары VALUES ('ord_oct',2,'i_zero','w1','1','1000','0','1000.00');
             INSERT INTO Document_РеализацияТоваровУслуг VALUES ('r_oct','Р-10','2026-10-12T10:00:00',1,0,'ord_oct','o1','c1','2000.00');",
        )
        .execute(&pool)
        .await?;
        let (audit, _) = answer(
            &app,
            &pool,
            &gw,
            "Проверь нулевые и отсутствующие закупочные цены и прибыль за октябрь 2026 года",
            None,
        )
        .await;
        assert!(
            !audit.trace.plan.iter().any(|p| p == "Shortage"),
            "plan={:?}",
            audit.trace.plan
        );
        assert!(
            audit.answer.contains("без закупочной цены (NULL)")
                && audit.answer.contains("нулевых цен: 1"),
            "audit={}",
            audit.answer
        );
        Ok(())
    }

    #[tokio::test]
    async fn rc8_loopback_llm_uses_placeholders_blocks_pii_and_rejects_hallucinations()
    -> anyhow::Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let captured = std::sync::Arc::new(tokio::sync::Mutex::new(Vec::<String>::new()));
        let captured_srv = captured.clone();

        let server = tokio::spawn(async move {
            let responses = [
                serde_json::json!({
                    "sources": [{"id": "s0", "metric": "Revenue"}],
                    "steps": [{"id": "n0", "kind": "Select", "inputs": ["s0"]}],
                    "focus": "FinancialPerformance",
                    "table_preference": "Compact",
                    "extra_checks": ["CheckCancelledOrders"]
                })
                .to_string(),
                serde_json::json!({
                    "headline": "Итог по выручке: {{F1}} за период {{F0}}.",
                    "facts": ["Период {{F0}}: выручка составила {{F1}}."],
                    "analysis": "Показатель {{F1}} подтверждён по проведенным реализациям за {{F0}}.",
                    "hypotheses": ["Сопоставьте вклад товарных групп в {{F1}}."],
                    "recommendations": ["Проверить маржинальность ассортимента за {{F0}}."],
                    "data_gaps": ["Косвенные расходы не учтены."]
                })
                .to_string(),
                // Second query: plan OK, synthesis tries hallucinated currency figure -> MUST BE REJECTED!
                serde_json::json!({
                    "sources": [{"id": "s0", "metric": "Profit"}],
                    "steps": [{"id": "n0", "kind": "Select", "inputs": ["s0"]}],
                    "focus": "FinancialPerformance",
                    "table_preference": "Compact",
                    "extra_checks": []
                })
                .to_string(),
                serde_json::json!({
                    "headline": "Прибыль выросла на 999999 ₽",
                    "facts": ["{{F0}} {{F1}}"],
                    "analysis": "Неподтверждённая цифра 123456 ₽",
                    "hypotheses": ["Гипотеза {{F0}}"],
                    "recommendations": [],
                    "data_gaps": []
                })
                .to_string(),
            ];
            for content in responses {
                let (mut sock, _) = match listener.accept().await {
                    Ok(pair) => pair,
                    Err(_) => break,
                };
                let mut buf = vec![0u8; 32768];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let raw = String::from_utf8_lossy(&buf[..n]).to_string();
                captured_srv.lock().await.push(raw);
                let body = serde_json::json!({
                    "choices": [{"message": {"role": "assistant", "content": content}, "finish_reason": "stop"}],
                    "usage": {"prompt_tokens": 110, "completion_tokens": 45, "total_tokens": 155}
                })
                .to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let (mut app, pool) = setup_test_app().await?;
        let dir = std::env::temp_dir().join(format!("pg_rc8_cloud_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let gw = Gateway::for_test_loopback(
            "openai",
            "gpt-4.1-mini",
            format!("http://127.0.0.1:{port}/v1/chat/completions"),
            &dir,
        )?;
        app.gateway = tokio::sync::RwLock::new(gw);
        let gw_ref = app.gateway.read().await;

        // 1. Broad aggregate query (August has 6 distinct customers >= min_group=5)
        let (ok_res, _) = answer(
            &app,
            &pool,
            &gw_ref,
            "Какая выручка за август 2026 года?",
            None,
        )
        .await;
        assert_eq!(ok_res.trace.coverage, "COMPLETE");
        assert_eq!(
            ok_res.llm.network_calls, 2,
            "mode={} rej={:?} warnings={:?}",
            ok_res.llm.mode_label, ok_res.trace.rejection_reason, ok_res.warnings
        );
        assert!(ok_res.llm.plan_valid && ok_res.llm.answer_valid && !ok_res.llm.fallback);
        assert!(
            ok_res.answer.contains("21000000.00"),
            "answer={}",
            ok_res.answer
        );
        assert!(
            !ok_res.answer.contains("{{F"),
            "unsubstituted token in {}",
            ok_res.answer
        );

        // 2. PII query -> ZERO network calls
        let calls_before = captured.lock().await.len();
        let (pii_res, _) = answer(&app, &pool, &gw_ref, "Контакты и телефон Клиент 1", None).await;
        assert_eq!(pii_res.llm.network_calls, 0);
        assert_eq!(captured.lock().await.len(), calls_before);

        // 3. Hallucinated raw amount from LLM -> REJECTED cleanly with fallback
        let (rej_res, _) = answer(
            &app,
            &pool,
            &gw_ref,
            "Какая валовая прибыль за август 2026 года?",
            None,
        )
        .await;
        assert_eq!(rej_res.trace.validation, "REJECTED");
        assert_eq!(rej_res.trace.coverage, "PARTIAL");
        assert!(matches!(rej_res.status, Status::Partial));
        assert!(rej_res.llm.fallback);
        assert!(
            rej_res.answer.contains("8400000.00"),
            "local fallback missing: {}",
            rej_res.answer
        );
        assert!(!rej_res.answer.contains("999999"));

        let reqs = captured.lock().await;
        assert_eq!(reqs.len(), 4);
        assert!(!reqs[1].contains("CancelledOrdersPresent"));
        for raw_http in reqs.iter() {
            assert!(
                !raw_http.contains("21000000"),
                "raw revenue leaked to cloud: {raw_http}"
            );
            assert!(
                !raw_http.contains("8400000"),
                "raw profit leaked to cloud: {raw_http}"
            );
            assert!(
                !raw_http.contains("2026-08"),
                "raw period leaked to cloud: {raw_http}"
            );
            assert!(
                !raw_http.contains("Клиент"),
                "customer name leaked to cloud: {raw_http}"
            );
            assert!(
                !raw_http.contains("август"),
                "raw user question leaked to cloud: {raw_http}"
            );
        }
        server.abort();
        Ok(())
    }

    #[tokio::test]
    async fn rc11_desktop_polza_json_mode_efficiency_and_divergence_dag_no_false_complete()
    -> anyhow::Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let captured = std::sync::Arc::new(tokio::sync::Mutex::new(Vec::<String>::new()));
        let captured_srv = captured.clone();

        let server = tokio::spawn(async move {
            let dag_fenced = format!(
                "```json\n{}\n```",
                serde_json::json!({
                    "sources": [
                        {"id": "s_rev", "metric": "Revenue"},
                        {"id": "s_prof", "metric": "Profit"},
                        {"id": "s_mar", "metric": "Margin"}
                    ],
                    "steps": [
                        {"id": "cmp", "kind": "ComparePeriods", "inputs": ["s_rev", "s_prof", "s_mar"]},
                        {"id": "cost", "kind": "ComputeCostBreakdown", "inputs": ["cmp"]},
                        {"id": "eff", "kind": "ComputeMarginEfficiency", "inputs": ["cost"]},
                        {"id": "div", "kind": "DetectDivergence", "inputs": ["eff"]}
                    ],
                    "focus": "ComparativeDynamics",
                    "table_preference": "TransposedComparison",
                    "extra_checks": ["CheckZeroCostPrices"]
                })
            );
            let synth_ok = serde_json::json!({
                "headline": "За {{F1}} выручка составила {{F4}} против {{F2}} в {{F0}}, а маржинальность снизилась с {{F8}} до {{F9}}.",
                "facts": [
                    "{{F0}}: выручка {{F2}}, себестоимость {{F3}}, прибыль {{F6}}, маржинальность {{F8}}.",
                    "{{F1}}: выручка {{F4}}, себестоимость {{F5}}, прибыль {{F7}}, маржинальность {{F9}}."
                ],
                "analysis": "Рост выручки до {{F4}} сопровождался опережающим ростом себестоимости до {{F5}}, поэтому прибыль {{F7}} и эффективность {{F9}} ухудшились относительно {{F6}} и {{F8}}.",
                "hypotheses": ["Проверьте структуру номенклатуры с низкой наценкой за {{F1}}."],
                "recommendations": ["Сопоставьте закупочные цены и скидки по ключевым позициям между {{F0}} и {{F1}}."],
                "data_gaps": []
            })
            .to_string();
            let responses = [
                (true, dag_fenced),
                (true, synth_ok),
                // Turn 2: plan ok, malformed synthesis JSON -> must downgrade to PARTIAL (never COMPLETE)
                (
                    true,
                    serde_json::json!({
                        "sources": [
                            {"id": "s0", "metric": "Revenue"},
                            {"id": "s1", "metric": "Profit"},
                            {"id": "s2", "metric": "Margin"}
                        ],
                        "steps": [
                            {"id": "n0", "kind": "ComparePeriods", "inputs": ["s0", "s1", "s2"]}
                        ],
                        "focus": "ComparativeDynamics",
                        "table_preference": "Compact",
                        "extra_checks": []
                    })
                    .to_string(),
                ),
                (
                    false,
                    r#"{"unexpected_key": "not valid schema"}"#.to_owned(),
                ),
            ];
            for (empty_tools, content) in responses {
                let (mut sock, _) = match listener.accept().await {
                    Ok(pair) => pair,
                    Err(_) => break,
                };
                let mut buf = vec![0u8; 32768];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                captured_srv
                    .lock()
                    .await
                    .push(String::from_utf8_lossy(&buf[..n]).to_string());
                let body = if empty_tools {
                    serde_json::json!({
                        "choices": [{
                            "message": {"role": "assistant", "content": content, "refusal": "", "tool_calls": []},
                            "finish_reason": "stop"
                        }],
                        "usage": {"prompt_tokens": 180, "completion_tokens": 95, "total_tokens": 275, "cost_rub": 0.0042}
                    })
                } else {
                    serde_json::json!({
                        "choices": [{"message": {"role": "assistant", "content": content}, "finish_reason": "stop"}],
                        "usage": {"prompt_tokens": 150, "completion_tokens": 40, "total_tokens": 190}
                    })
                }
                .to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let (mut app, pool) = setup_test_app().await?;
        // Ensure >=5 distinct customers in Sep (2026-09, high margin 50%) and Nov (2026-11, higher revenue but lower margin 33.33%)
        for k in 2..=6 {
            sqlx::query(&format!(
                "INSERT INTO Document_ЗаказКлиента VALUES ('ord_s{k}','ОС-{k}','2026-09-10T10:00:00',1,0,'o1','c{k}','e1','Закрыт','1000000.00','','');
                 INSERT INTO Document_ЗаказКлиента_Товары VALUES ('ord_s{k}',1,'i2','w1','1000','1000','0','1000000.00');
                 INSERT INTO Document_РеализацияТоваровУслуг VALUES ('r_s{k}','РС-{k}','2026-09-12T10:00:00',1,0,'ord_s{k}','o1','c{k}','1000000.00');"
            ))
            .execute(&pool)
            .await?;
        }
        for k in 1..=6 {
            sqlx::query(&format!(
                "INSERT INTO Document_ЗаказКлиента VALUES ('ord_n{k}','ОН-{k}','2026-11-10T10:00:00',1,0,'o1','c{k}','e1','Закрыт','1500000.00','','');
                 INSERT INTO Document_ЗаказКлиента_Товары VALUES ('ord_n{k}',1,'i1','w1','1500','1000','0','1500000.00');
                 INSERT INTO Document_РеализацияТоваровУслуг VALUES ('r_n{k}','РН-{k}','2026-11-12T10:00:00',1,0,'ord_n{k}','o1','c{k}','1500000.00');"
            ))
            .execute(&pool)
            .await?;
        }
        let dir = std::env::temp_dir().join(format!("pg_rc11_polza_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let gw = Gateway::for_test_loopback(
            "polza",
            "deepseek/deepseek-v4.1-flash-1214",
            format!("http://127.0.0.1:{port}/api/v1/chat/completions"),
            &dir,
        )?;
        app.gateway = tokio::sync::RwLock::new(gw);
        let gw_ref = app.gateway.read().await;

        let (res, _) = answer(
            &app,
            &pool,
            &gw_ref,
            "Сравни сентябрь и ноябрь. Стала ли компания эффективнее зарабатывать деньги? Может ли рост выручки сопровождаться ухудшением финансового результата? Объясни на наших показателях.",
            None,
        )
        .await;

        assert!(
            matches!(res.status, Status::Ok),
            "coverage={} warnings={:?} rej={:?}",
            res.trace.coverage,
            res.warnings,
            res.trace.rejection_reason
        );
        assert_eq!(res.trace.coverage, "COMPLETE");
        assert!(res.llm.plan_valid && res.llm.answer_valid && !res.llm.fallback);
        assert_eq!(res.llm.network_calls, 2);
        assert!(res.trace.plan.iter().any(|p| p == "Revenue"));
        assert!(res.trace.plan.iter().any(|p| p == "Profit"));
        assert!(res.trace.plan.iter().any(|p| p == "Margin"));
        assert!(
            res.answer.contains("2026-09") && res.answer.contains("2026-11"),
            "answer={}",
            res.answer
        );
        assert!(!res.answer.contains("{{F"), "answer={}", res.answer);

        let (rej, _) = answer(
            &app,
            &pool,
            &gw_ref,
            "Сопоставь сентябрь и ноябрь: выросла ли отдача бизнеса и почему доходность падает при увеличении оборота?",
            None,
        )
        .await;
        assert!(matches!(rej.status, Status::Partial));
        assert_eq!(rej.trace.coverage, "PARTIAL");
        assert_eq!(rej.trace.validation, "REJECTED");
        assert!(rej.llm.fallback);
        assert!(!rej.llm.answer_valid);
        assert_eq!(rej.trace.failure_stage.as_deref(), Some("Analyze"));
        assert_eq!(
            rej.trace.rejection_reason.as_deref(),
            Some("SYNTH_STRUCTURE")
        );

        let reqs = captured.lock().await;
        assert_eq!(reqs.len(), 4);
        // Uncached DeepSeek on Polza uses json_object mode with full DAG keys/enums in system prompt
        assert!(reqs[0].contains("sources"));
        assert!(reqs[0].contains("steps"));
        assert!(reqs[0].contains("json_object"));
        assert!(reqs[0].contains("eff=true"));
        assert!(reqs[0].contains("fin=true"));
        assert!(reqs[0].contains("div=true"));
        assert!(reqs[0].contains("Profit") && reqs[0].contains("Margin"));
        assert!(reqs[1].contains("ReferenceRevenue") || reqs[1].contains("ReferenceMarginPct"));
        for raw in reqs.iter() {
            assert!(!raw.contains("сентябрь") && !raw.contains("ноябрь"));
            assert!(!raw.contains("2026-09") && !raw.contains("2026-11"));
            assert!(!raw.contains("7000000") && !raw.contains("9000000"));
        }

        server.abort();
        Ok(())
    }

    #[tokio::test]
    async fn rc12_rate_scenarios_alternatives_truncation_and_oracle() -> anyhow::Result<()> {
        let (app, pool) = setup_test_app().await?;
        let dir = std::path::Path::new(".private").join(format!("pg_rc12_scen_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let gw = Gateway::from_config(GatewayConfig {
            provider_id: "mock".into(),
            base_url: None,
            model: None,
            api_key: None,
            timeout_secs: 10,
            retries: 0,
            min_group: 5,
            temperature_zero: true,
            custom_admin_approved: false,
            routing: Default::default(),
        })
        .await?;

        // 1. Revenue +7%, cost unchanged (Sep 2026 baseline: rev 2,000,000, cost 1,000,000, profit 1,000,000)
        // Projected rev = 2,140,000; cost = 1,000,000; profit = 1,140,000; margin = 53.27%
        let (s1, _) = answer(
            &app,
            &pool,
            &gw,
            "Что будет с прибылью за сентябрь 2026, если выручка вырастет на 7%, а затраты останутся неизменными?",
            None,
        )
        .await;
        assert_eq!(
            s1.trace.coverage, "COMPLETE",
            "warnings={:?} unsup={:?} plan={:?} rej={:?} ans={}",
            s1.warnings, s1.trace.unsupported, s1.trace.plan, s1.trace.rejection_reason, s1.answer
        );
        assert!(s1.trace.intent.contains("Profit"));
        assert!(
            s1.answer.contains("2140000.00") && s1.answer.contains("1140000.00"),
            "{}",
            s1.answer
        );

        // 2. Cost -9%, revenue unchanged (projected rev = 2,000,000, cost = 910,000, profit = 1,090,000)
        let (s2, _) = answer(
            &app,
            &pool,
            &gw,
            "Если в сентябре 2026 снижение себестоимости на 9%, а выручка без изменений — какая будет прибыль?",
            None,
        )
        .await;
        assert_eq!(
            s2.trace.coverage, "COMPLETE",
            "s2 warnings={:?} unsup={:?} plan={:?} ans={}",
            s2.warnings, s2.trace.unsupported, s2.trace.plan, s2.answer
        );
        assert!(
            s2.answer.contains("910000.00") && s2.answer.contains("1090000.00"),
            "{}",
            s2.answer
        );

        // 3. Compare two alternatives: revenue +7% (profit 1,140,000) vs cost -9% (profit 1,090,000) -> winner Scenario 1
        let (s3, _) = answer(
            &app,
            &pool,
            &gw,
            "За сентябрь 2026 что выгоднее: рост выручки на 7% при неизменных затратах или снижение себестоимости на 9% при прежней выручке?",
            None,
        )
        .await;
        assert_eq!(
            s3.trace.coverage, "COMPLETE",
            "s3 warnings={:?} unsup={:?} plan={:?} ans={}",
            s3.warnings, s3.trace.unsupported, s3.trace.plan, s3.answer
        );
        assert!(
            s3.answer.contains("1140000.00") && s3.answer.contains("1090000.00"),
            "{}",
            s3.answer
        );
        assert!(s3.answer.contains("выгоднее сценарий 1"), "{}", s3.answer);
        assert_eq!(s3.llm.mode_label, "Policy blocked");
        assert!(!s3.llm.answer_valid);

        // 4. Simultaneous change: revenue +10% (2,200,000), cost -5% (950,000) -> profit 1,250,000
        let (s4, _) = answer(
            &app,
            &pool,
            &gw,
            "При одновременном росте выручки на 10% и снижении себестоимости на 5% за сентябрь 2026 пересчитай прибыль",
            None,
        )
        .await;
        assert_eq!(
            s4.trace.coverage, "COMPLETE",
            "s4 warnings={:?} unsup={:?} plan={:?} ans={}",
            s4.warnings, s4.trace.unsupported, s4.trace.plan, s4.answer
        );
        assert!(
            s4.answer.contains("2200000.00")
                && s4.answer.contains("950000.00")
                && s4.answer.contains("1250000.00"),
            "{}",
            s4.answer
        );

        // 5. Negative controls: missing % rate must NEVER claim COMPLETE with actuals
        let (neg, _) = answer(
            &app,
            &pool,
            &gw,
            "Что будет с прибылью за сентябрь 2026, если выручка вырастет, а затраты снизятся?",
            None,
        )
        .await;
        assert_ne!(neg.trace.coverage, "COMPLETE", "{}", neg.answer);

        // 6. Rephrased joint scenario ("продажи" + "закупки" synonyms)
        let (reph, _) = answer(
            &app,
            &pool,
            &gw,
            "Каким станет финансовый результат в сентябре 2026 при увеличении продаж на 7% и прежней себестоимости?",
            None,
        )
        .await;
        assert_eq!(
            reph.trace.coverage, "COMPLETE",
            "reph warnings={:?} unsup={:?} plan={:?} ans={}",
            reph.warnings, reph.trace.unsupported, reph.trace.plan, reph.answer
        );
        assert!(
            reph.answer.contains("2140000.00") && reph.answer.contains("1140000.00"),
            "{}",
            reph.answer
        );

        // 7. Loopback Cloud Server check: outbound safe scenario flags, Baseline + Projected synthesis, and finish_reason=length -> TRUNCATED
        // Same financial totals, five equally weighted customers for the positive disclosure control.
        sqlx::raw_sql(
            "UPDATE Document_ЗаказКлиента SET СуммаДокумента='400000.00' WHERE Ref_Key='ord_sep';
             UPDATE Document_ЗаказКлиента_Товары SET Количество='400', Сумма='400000.00' WHERE Ref_Key='ord_sep';
             UPDATE Document_РеализацияТоваровУслуг SET СуммаДокумента='400000.00' WHERE Ref_Key='r_sep';
             UPDATE Document_ПоступлениеДенежныхСредств SET СуммаДокумента='400000.00' WHERE Ref_Key='p_sep';"
        ).execute(&pool).await?;
        for k in 2..=5 {
            sqlx::raw_sql(&format!(
                "INSERT INTO Document_ЗаказКлиента VALUES ('ord_s{k}','ОС-{k}','2026-09-10',1,0,'o1','c{k}','e1','Закрыт','400000.00','','');
                 INSERT INTO Document_ЗаказКлиента_Товары VALUES ('ord_s{k}',1,'i2','w1','400','1000','0','400000.00');
                 INSERT INTO Document_РеализацияТоваровУслуг VALUES ('r_s{k}','РС-{k}','2026-09-12',1,0,'ord_s{k}','o1','c{k}','400000.00');
                 INSERT INTO Document_ПоступлениеДенежныхСредств VALUES ('p_s{k}','ПС-{k}','2026-09-13',1,'o1','c{k}','ord_s{k}','400000.00','Оплата');"
            )).execute(&pool).await?;
        }
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let captured = std::sync::Arc::new(tokio::sync::Mutex::new(Vec::<String>::new()));
        let captured_srv = captured.clone();
        let server = tokio::spawn(async move {
            let plan_dag = serde_json::json!({
                "sources": [
                    {"id": "s0", "metric": "Profit"},
                    {"id": "s1", "metric": "Margin"}
                ],
                "steps": [
                    {"id": "n0", "kind": "Select", "inputs": ["s0", "s1"]},
                    {"id": "n1", "kind": "CounterfactualScenario", "inputs": ["n0"]}
                ],
                "focus": "CostStructure",
                "table_preference": "Compact",
                "extra_checks": []
            })
            .to_string();
            let synth_body = serde_json::json!({
                "headline": "При росте выручки прибыль составит {{F8}} против базовой {{F5}}, а при снижении затрат — {{F16}}.",
                "facts": [
                    "База ({{F0}}): выручка {{F6}}, затраты {{F3}}, прибыль {{F5}}, маржа {{F4}}.",
                    "Первый вариант: прибыль {{F8}} ({{F7}}), второй вариант: прибыль {{F16}} ({{F14}})."
                ],
                "analysis": "Первый сценарий ({{F8}}, отклонение {{F7}}) выгоднее второго ({{F16}}, отклонение {{F14}}) относительно базовой прибыли {{F5}}.",
                "hypotheses": [],
                "recommendations": [],
                "data_gaps": []
            })
            .to_string();
            let replies = [
                serde_json::json!({
                    "choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": plan_dag}}],
                    "usage": {"prompt_tokens": 300, "completion_tokens": 70, "total_tokens": 370}
                }),
                serde_json::json!({
                    "choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": synth_body}}],
                    "usage": {"prompt_tokens": 410, "completion_tokens": 90, "total_tokens": 500}
                }),
                // Turn 2: truncated planner completion (finish_reason=length, content=null) -> TRUNCATED + PARTIAL
                serde_json::json!({
                    "choices": [{"finish_reason": "length", "message": {"role": "assistant", "content": null, "reasoning_content": "thinking"}}],
                    "usage": {"prompt_tokens": 407, "completion_tokens": 960, "total_tokens": 1367}
                }),
            ];
            for body_val in replies {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 32768];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                captured_srv
                    .lock()
                    .await
                    .push(String::from_utf8_lossy(&buf[..n]).to_string());
                let body = body_val.to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let cloud_dir = dir.join("cloud");
        std::fs::create_dir_all(&cloud_dir)?;
        let cloud_gw = Gateway::for_test_loopback(
            "polza",
            "deepseek/deepseek-v4.1-flash-1214",
            format!("http://127.0.0.1:{port}/api/v1/chat/completions"),
            &cloud_dir,
        )?;
        let (c_ok, _) = answer(
            &app,
            &pool,
            &cloud_gw,
            "За сентябрь 2026 что выгоднее: рост выручки на 7% при неизменных затратах или снижение себестоимости на 9% при прежней выручке?",
            None,
        )
        .await;
        assert_eq!(
            c_ok.trace.coverage,
            "COMPLETE",
            "stage={:?} rejection={:?} missing={:?}",
            c_ok.trace.failure_stage,
            c_ok.trace.rejection_reason,
            c_ok.trace
                .obligations
                .iter()
                .filter(|o| !o.satisfied)
                .map(|o| &o.requirement)
                .collect::<Vec<_>>()
        );
        assert!(
            c_ok.llm.plan_valid && c_ok.llm.answer_valid && !c_ok.llm.fallback,
            "plan={} ans={} rej={:?} policy={} requests={}",
            c_ok.llm.plan_valid,
            c_ok.llm.answer_valid,
            c_ok.trace.rejection_reason,
            c_ok.llm.mode_label,
            captured.lock().await.len()
        );
        assert!(
            c_ok.answer.contains("1140000.00") && c_ok.answer.contains("1090000.00"),
            "{}",
            c_ok.answer
        );

        let (c_trunc, _) = answer(
            &app,
            &pool,
            &cloud_gw,
            "Что будет с прибылью за сентябрь 2026 при росте выручки на 7% и неизменных затратах?",
            None,
        )
        .await;
        assert_eq!(c_trunc.trace.coverage, "PARTIAL");
        assert!(matches!(c_trunc.status, Status::Partial));
        assert_eq!(c_trunc.trace.rejection_reason.as_deref(), Some("TRUNCATED"));

        let reqs = captured.lock().await;
        assert_eq!(reqs.len(), 3);
        assert!(reqs[0].contains("scen=true;cf=true;alt=true"));
        assert!(reqs[0].contains("\"max_tokens\":2048"));
        assert!(reqs[1].contains("\"max_tokens\":3072"));
        assert!(reqs[1].contains("BaselineProfit:Neutral"));
        assert!(reqs[1].contains("ProjectedProfit:Growth"));
        assert!(reqs[1].contains("AltProjectedProfit:Growth"));
        for binding in [
            "{{F5}}:BaselineProfit:",
            "{{F7}}:ProfitDelta:",
            "{{F8}}:ProjectedProfit:",
            "{{F14}}:AltProfitDelta:",
            "{{F16}}:AltProjectedProfit:",
        ] {
            assert!(
                reqs[1].contains(binding),
                "incorrect scenario token role: {binding}"
            );
        }
        for raw in reqs.iter() {
            assert!(!raw.contains("2026-09"));
            assert!(!raw.contains("2000000"));
            assert!(!raw.contains("1140000"));
            assert!(!raw.contains("сентябрь"));
        }
        server.abort();
        Ok(())
    }
}

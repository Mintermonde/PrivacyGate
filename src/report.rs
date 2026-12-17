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
    requests: Vec<Request>,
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
    let mut disclosure_ok = true;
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
            verify(
                index,
                q,
                step,
                &mut fact,
                &mut section,
                &mut out.trace,
                prior.and_then(|p| p.baseline.as_ref()),
            );
            facts.push(fact);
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
    if out.trace.coverage == "PARTIAL" {
        out.llm.mode_label = "Partial result".into();
        out.llm.model_contribution =
            "Часть условий или периодов не подтверждена; выполнен безопасный частичный расчёт."
                .into();
    } else if out.trace.coverage == "COMPLETE" && branches.len() == 1 {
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
        } else if !disclosure_ok && gw.provider() != "mock" {
            out.llm.mode_label = "Policy blocked".into();
            out.llm.model_contribution =
                "Передача аналитических сигналов ограничена политикой приватности (min_group); ответ сформирован полностью локально."
                    .into();
        } else if disclosure_ok
            && q.ops.len() == 1
            && (q.semantic.scenario.is_some()
                || q.semantic.unit_ratio.is_some()
                || q.semantic.compare_baseline
                || gw.is_local_loopback()
                || (gw.provider() != "mock"
                    && q.ops.iter().any(|o| {
                        matches!(
                            o,
                            Revenue | Profit | Margin | Markup | Debt | Stock | Shortage
                        )
                    })))
        {
            analyze_safe(gw, id, q, out).await;
        }
        return Ok(Some(context));
    } else if out.trace.coverage == "COMPLETE" {
        out.llm.mode_label = "Local deterministic answer".into();
        out.llm.model_contribution =
            "Многосекционный детерминированный расчёт выполнен локально.".into();
    }
    Ok(None)
}

async fn analyze_safe(gw: &Gateway, id: Uuid, q: &Request, out: &mut LocalAnswer) {
    use gateway::{Claim, SafeSignal, SafeSignals};
    let mut signals = SafeSignals::default();
    if let Some(share_m) = out
        .sections
        .first()
        .and_then(|s| s.metrics.iter().find(|m| m.kind == "share"))
        && let Ok(pct) = share_m.value.parse::<Decimal>()
    {
        if pct > Decimal::from(50) {
            signals.set(SafeSignal::HighConcentration);
        } else if pct > Decimal::ZERO {
            signals.set(SafeSignal::ModerateConcentration);
        }
    }
    if matches!(
        q.semantic.scenario.as_ref().map(|s| &s.kind),
        Some(engine::ScenarioKind::DebtRepayment { .. })
    ) {
        signals.set(SafeSignal::RepaymentScenario);
    }
    if q.semantic.post_filter.is_some() {
        signals.set(SafeSignal::PostFiltered);
    }
    if q.semantic.unit_ratio.is_some() {
        signals.set(SafeSignal::UnitRatioActive);
    }
    if q.semantic.compare_baseline {
        signals.set(SafeSignal::BaselineCompared);
    }
    if out.answer.contains("отклонение: +") {
        signals.set(SafeSignal::CounterfactualGain);
    } else if out.answer.contains("отклонение: -") {
        signals.set(SafeSignal::CounterfactualGap);
    }
    if q.is_count(Stock) || q.semantic.goals.count {
        signals.set(SafeSignal::CountOnly);
    }
    if q.ops.contains(&Stock) && q.semantic.filtered() {
        signals.set(SafeSignal::InventoryRisk);
    }
    if q.semantic.compare && out.structured_data.rows.len() == 2 {
        if out.answer.contains("рост") {
            signals.set(SafeSignal::PeriodGrowth);
        } else if out.answer.contains("снижение") {
            signals.set(SafeSignal::PeriodDecline);
        }
    }

    let mut stats = GatewayCallStats::default();
    let res = gw
        .analyze_safe_structure(
            id,
            &q.ops,
            signals,
            &[Goal::Analyze],
            Focus::Evidence,
            &mut stats,
        )
        .await;
    let ok = res.is_ok();
    out.trace.validation = if ok { "VALIDATED" } else { "REJECTED" }.into();
    out.trace.security = if stats.network_calls > 0 {
        "TYPED_ONLY"
    } else {
        "LOCAL"
    }
    .into();
    out.trace.decision =
        "Аналитическая интерпретация по закрытым структурным сигналам без передачи сумм, дат и ПДн."
            .into();
    out.trace.audit_ids = stats.audit_ids;
    out.trace.fallback_used = !ok;
    let is_mock = gw.provider() == "mock";
    let err_code = res.as_ref().err().map(gateway::classify_error);
    let err_http = res.as_ref().err().and_then(gateway::extract_http_status);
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
        } else if is_mock {
            "mock"
        } else {
            "model"
        }
        .into(),
        mode_label: if !ok {
            if err_code == Some("provider_unavailable") {
                "Model unavailable"
            } else if err_code == Some("payload_blocked") {
                "Policy blocked"
            } else {
                "Validation rejected"
            }
        } else if is_mock {
            "Cloud verification suggestion"
        } else if gw.is_local_loopback() {
            "Local LLM-assisted answer"
        } else {
            "Cloud LLM-assisted answer"
        }
        .into(),
        model_contribution: if ok {
            "Модель выбрала аналитический фокус, уточнение допущений и следующий шаг по закрытым сигналам."
                .into()
        } else {
            "Модель не подтвердила структуру; приведён проверенный локальный расчёт.".into()
        },
    };
    match res {
        Ok(comp) => {
            if let Some(&claim) = comp.claims.first() {
                let insight = match claim {
                    Claim::ScenarioSensitivity => {
                        "Аналитический фокус (чувствительность сценария): проверьте устойчивость поступления при снижении доли возврата и изменении порога отсечения контрагентов."
                    }
                    Claim::ConcentrationDriver => {
                        "Аналитический фокус (концентрация базы): сопоставьте долю выбранной группы с остальной совокупностью; концентрация задолженности определяет устойчивость денежного потока."
                    }
                    Claim::CostStructure => {
                        "Аналитический фокус (структура себестоимости): удельная себестоимость рассчитана на базе учётных закупочных цен номенклатуры без косвенных расходов; отдельные беззакупочные позиции учитываются с нулевой базой."
                    }
                    Claim::CounterfactualVariance => {
                        "Аналитический фокус (маржинальное отклонение): различие между фактической и расчётной прибылью отражает сдвиг маржинальности или ассортимента; при необходимости детализируйте вклад по группам товаров."
                    }
                    Claim::BaselineShift => {
                        "Аналитический фокус (сдвиг относительно исходной выборки): проверьте, за счёт каких исключённых участников или пересмотра ставки изменился ожидаемый результат."
                    }
                    Claim::InventoryCoverage => {
                        "Аналитический фокус (складское покрытие): оцените критичные позиции по складам или проверьте потребность в дозакупке (дефицит)."
                    }
                    Claim::NextStepNarrow => {
                        "Следующий шаг: сузьте выборку (топ-N / порог суммы) или сравните результат с предыдущим периодом в том же диалоге."
                    }
                    _ => {
                        "Аналитический вывод сформирован по проверенным локальным данным с сохранением ограничений учётной базы."
                    }
                };
                out.trace.relation = format!("{:?}", comp.relation);
                out.trace.claims.push(BoundClaim {
                    fact: 0,
                    predicate: format!("{claim:?}"),
                    metric: None,
                    statement: insight.into(),
                });
                if !out.answer.contains(insight) {
                    out.answer.push('\n');
                    out.answer.push_str(insight);
                    if let Some(sec) = out.sections.first_mut() {
                        sec.summary = out.answer.clone();
                    }
                }
            }
        }
        Err(_) => {
            out.trace.failure_stage = Some("Analyze".into());
            out.trace.http_status = err_http;
            out.trace.rejection_reason = err_code.map(str::to_owned);
            out.warnings.push(format!(
                "{} Показан локальный расчёт без предложения модели.",
                gateway::safe_error_message(err_code.unwrap_or("validation_failed"), err_http)
            ));
        }
    }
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
        mode_label: if !ok {
            "Validation rejected"
        } else if gw.provider() == "mock" {
            "Cloud verification suggestion"
        } else if gw.is_local_loopback() {
            "Local LLM-assisted answer"
        } else {
            "Cloud LLM-assisted answer"
        }
        .into(),
        model_contribution: if ok {
            "Модель выбрала метод аналитической проверки из допустимых вариантов.".into()
        } else {
            "Ответ модели отклонён; показан локальный расчёт.".into()
        },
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
                Counterfactual => {
                    f.derived_values.contains_key("counterfactual_profit")
                        || f.derived_values.contains_key("needed_revenue")
                }
                PostFilter => f.derived_values.contains_key("scenario_count"),
                BaselineComparison => baseline_compared,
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
}

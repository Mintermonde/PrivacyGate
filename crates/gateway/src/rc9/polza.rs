//! Opt-in synthetic acceptance only. No user text, database or profile path as input.
use super::*;
use crate::{Gateway, GatewayCallStats, cloud::build_ascii_envelope, privacy::PayloadOptions};
use std::{fmt::Write as _, fs};

const DEST: &str = "https://polza.ai/api/v1/chat/completions";
const ANALYST: &str = "You are a financial analyst. Read the user evidence before choosing a conclusion. \
Observed: gross_margin=positive means positive_margin, gross_margin=negative means negative_margin. \
Projected: the two fields are changes from actuals, in order gross_profit then gross_margin. \
down and down means both_down. up and up means both_up. Only down and up or up and down means divergence. \
Verify that your conclusion accounts for every field. Choose a financial action to meet the target: \
solve for sales with fixed cost or cost with fixed sales. Select the most useful diagnostic to test first. \
Do not claim a cause.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Advice {
    conclusion: String,
    target: String,
    action: Action,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Action {
    lever: String,
    formula: String,
    check: String,
}

fn advice_schema(projected: bool) -> Value {
    let choices = |options: &[&str]| json!({"type":"string","enum":options});
    let action = |lever: &str, formula: &str, checks: &[&str]| {
        json!({
            "type":"object","additionalProperties":false,"required":["lever","formula","check"],
            "properties":{"lever":choices(&[lever]),"formula":choices(&[formula]),"check":choices(checks)}
        })
    };
    let (target, conclusions) = if projected {
        (
            "actual_profit",
            choices(&["divergence", "both_down", "both_up"]),
        )
    } else {
        (
            "break_even",
            choices(&["positive_margin", "negative_margin"]),
        )
    };
    json!({"type":"object","additionalProperties":false,
        "required":["conclusion","target","action"],"properties":{
        "conclusion":conclusions,
        "target":choices(&[target]),
        "action":{"oneOf":[
            action("sales_floor","add_target_to_cost",&["discounts","volume"]),
            action("cost_ceiling","subtract_target_from_sales",&["purchase_prices","product_mix"])
        ]}
    }})
}

fn label(m: Measure) -> &'static str {
    match m {
        Revenue => "revenue",
        Cost => "cost",
        Profit => "profit",
        Margin => "margin",
    }
}

enum Phase<'a> {
    Plan(&'a Fragments),
    Analysis(&'a Evidence<'a>),
}

// Only the four public synthetic scopes may be released, once each, in this run.
#[derive(Default)]
struct Releases {
    used: [bool; 4],
    pending: Option<usize>,
}

impl Releases {
    fn admit(&mut self, input: &Verified, phase: &Phase<'_>) -> Result<()> {
        let scope = [FACT, SCENARIO, MIXED, IMPLICIT]
            .iter()
            .position(|q| {
                inspect(q).is_ok_and(|local| {
                    canonicalize(local.evidence, local.month, &local.rates) == *input
                })
            })
            .context("unapproved synthetic scope")?;
        match phase {
            Phase::Plan(f) => {
                ensure!(
                    **f == input.task && !self.used[scope],
                    "repeated or mismatched plan"
                );
                self.used[scope] = true;
                self.pending = Some(scope);
            }
            Phase::Analysis(e) => {
                ensure!(
                    self.pending.take() == Some(scope)
                        && e.input == input
                        && e.projected != input.task.changes.is_empty(),
                    "unbound or repeated analysis"
                );
            }
        }
        Ok(())
    }
}
impl Phase<'_> {
    fn body(&self, opts: PayloadOptions<'_>) -> Result<ValidatedPayload> {
        ensure!(opts.use_json_schema, "structured output required");
        let (system, message, schema) = match self {
            Self::Plan(f) => {
                let mut s = String::from("period=A;goals=");
                s.push_str(
                    &f.goals
                        .iter()
                        .copied()
                        .map(label)
                        .collect::<Vec<_>>()
                        .join(","),
                );
                s.push_str(";changes=");
                if f.changes.is_empty() {
                    s.push_str("none");
                }
                for c in &f.changes {
                    write!(
                        s,
                        "{}:{}:{:?};",
                        label(c.measure),
                        if c.direction == Direction::Up {
                            "up"
                        } else {
                            "down"
                        },
                        c.rate
                    )?;
                }
                (CATALOG, s, graph_schema())
            }
            Self::Analysis(e) => (ANALYST, e.safe()?, advice_schema(e.projected)),
        };
        ensure!(
            message
                .bytes()
                .all(|b| b.is_ascii_alphabetic() || b";=:,_".contains(&b)),
            "invalid roles"
        );
        build_ascii_envelope(opts, system, &message, &(schema.to_string() + "}}}"))
    }

    async fn call(
        &self,
        gw: &Gateway,
        input: &Verified,
        releases: &mut Releases,
    ) -> Result<Option<String>> {
        releases.admit(input, self)?;
        let id = Uuid::new_v4();
        let mut stats = GatewayCallStats::default();
        let mut sent = String::new();
        let budget = gw
            .journal
            .0
            .parent()
            .context("missing parent")?
            .join("rc9-budget");
        let result = gw
            .send_cloud_phase(
                id,
                Some(960),
                |opts| {
                    let body = self.body(opts)?;
                    sent = self.body(opts)?.text().to_owned();
                    ensure!(sent == body.text(), "payload changed");
                    crate::provider::reserve(&budget, &sent, true)?;
                    Ok(body)
                },
                || unreachable!(),
                &mut stats,
            )
            .await;
        if stats.network_calls == 0 {
            bail!("blocked before dispatch");
        }
        ensure!(
            stats.network_calls == 1 && stats.audit_ids.len() == 1,
            "unexpected attempt count"
        );
        let log = gw.audit().await?;
        let entries = log
            .lines()
            .rev()
            .take(2)
            .map(serde_json::from_str::<Value>)
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let [end, start] = entries.as_slice() else {
            bail!("missing pair")
        };
        ensure!(
            entries.iter().all(|e| e["request_id"] == id.to_string()
                && e["audit_id"] == stats.audit_ids[0]
                && e["provider"] == "polza"
                && e["destination"] == DEST)
                && start["method"] == "POST"
                && start["privacy_decision"] == "allowed"
                && start["delivery_status"] == "attempted"
                && start["payload_sha256"] == format!("{:x}", Sha256::digest(sent.as_bytes()))
                && start["request_body"] == serde_json::from_str::<Value>(&sent)?
                && end["request_body"].is_null()
                && ((end["delivery_status"] == "received" && end["http_status"] == 200)
                    || (end["delivery_status"] == "failed" && result.is_err())),
            "Polza audit failed"
        );
        let cost = stats
            .costs_rub
            .first()
            .map(|n| n.to_string().parse::<Decimal>())
            .transpose()?;
        ensure!(
            cost.is_none_or(|v| v >= Decimal::ZERO && v <= Decimal::new(125, 3)),
            "cost limit"
        );
        eprintln!(
            "phase={} paired=1 ms={} cost={} outcome={}",
            if matches!(self, Self::Plan(_)) {
                "plan"
            } else {
                "analysis"
            },
            stats.latency_ms,
            cost.map_or("unknown".to_owned(), |v| v.to_string()),
            result
                .as_ref()
                .err()
                .map_or("received", crate::classify_error)
        );
        ensure!(result.is_err() || cost.is_some(), "unconfirmed charge");
        Ok(result.ok().map(|m| m.content))
    }
}

struct Evidence<'a> {
    input: &'a Verified,
    sales: Decimal,
    cost: Decimal,
    actual: Decimal,
    actual_margin: Decimal,
    profit: Decimal,
    margin: Decimal,
    projected: bool,
}

impl Evidence<'_> {
    fn safe(&self) -> Result<String> {
        ensure!(
            self.sales > Decimal::ZERO && self.cost > Decimal::ZERO,
            "undefined base"
        );
        if !self.projected {
            ensure!(!self.margin.is_zero(), "zero margin");
            return Ok(if self.margin > Decimal::ZERO {
                "observed;gross_margin=positive"
            } else {
                "observed;gross_margin=negative"
            }
            .into());
        }
        let trend = |a: Decimal, b: Decimal| if a > b { "up" } else { "down" };
        ensure!(
            self.profit != self.actual && self.margin != self.actual_margin,
            "unclassified change"
        );
        Ok(format!(
            "projected;gross_profit={};gross_margin={}",
            trend(self.profit, self.actual),
            trend(self.margin, self.actual_margin)
        ))
    }

    fn explain(&self, raw: &str) -> Result<String> {
        let a: Advice =
            serde_json::from_str(raw).map_err(|_| anyhow::anyhow!("analysis schema"))?;
        let delta = self.profit - self.actual;
        let pp = self.margin - self.actual_margin;
        let target = if self.projected {
            self.actual
        } else {
            Decimal::ZERO
        };
        ensure!(
            a.target
                == if self.projected {
                    "actual_profit"
                } else {
                    "break_even"
                },
            "wrong target"
        );
        let conclusion=match a.conclusion.as_str(){
            "positive_margin" if !self.projected && self.margin>Decimal::ZERO =>
                format!("Из каждых 100 ₽ выручки после вычета себестоимости остаётся {:.2} ₽ валовой прибыли.",self.margin),
            "negative_margin" if !self.projected && self.margin<Decimal::ZERO =>"Выручка не покрывает себестоимость.".into(),
            "divergence" if self.projected && delta.is_sign_negative()!=pp.is_sign_negative() =>
                if delta<Decimal::ZERO {"Маржинальность растёт, но снижение выручки перевешивает выигрыш в доле прибыли. В рублях валовая прибыль уменьшается."}
                else {"Валовая прибыль растёт, хотя на каждый рубль продаж приходится меньше прибыли."}.into(),
            "both_down" if self.projected && delta<Decimal::ZERO && pp<Decimal::ZERO =>
                "Снижаются и валовая прибыль, и её доля в выручке. На каждый рубль продаж теперь приходится больше себестоимости.".into(),
            "both_up" if self.projected && delta>Decimal::ZERO && pp>Decimal::ZERO =>
                "Растут и валовая прибыль, и её доля в выручке.".into(),
            _=>bail!("unsupported conclusion"),
        };
        let purpose = if self.projected {
            "сохранить фактическую валовую прибыль"
        } else {
            "покрыть себестоимость"
        };
        let a = a.action;
        let (action, check) = match (a.lever.as_str(), a.formula.as_str(), a.check.as_str()) {
            ("sales_floor", "add_target_to_cost", check @ ("discounts" | "volume")) => (
                format!(
                    "При себестоимости {:.2} ₽ нужна выручка не ниже {:.2} ₽, чтобы {purpose}.",
                    self.cost,
                    self.cost + target
                ),
                if check == "discounts" {
                    "Проверьте, не опустится ли выручка ниже этого порога после скидок при том же объёме продаж."
                } else {
                    "Сопоставьте порог с выручкой по подтверждённым объёмам и действующим ценам."
                },
            ),
            (
                "cost_ceiling",
                "subtract_target_from_sales",
                check @ ("purchase_prices" | "product_mix"),
            ) => (
                format!(
                    "При выручке {:.2} ₽ себестоимость не должна превышать {:.2} ₽, чтобы {purpose}.",
                    self.sales,
                    self.sales - target
                ),
                if check == "purchase_prices" {
                    "Пересчитайте закупки по текущим ценам для того же объёма и сравните с этим пределом."
                } else {
                    "Проверьте, укладывается ли себестоимость в этот предел при изменении долей товарных групп и той же выручке."
                },
            ),
            _ => bail!("unverified action"),
        };
        let gap = self.profit - target;
        let distance = match (a.lever.as_str(), gap < Decimal::ZERO) {
            ("sales_floor", true) => format!("До порога не хватает {:.2} ₽ выручки.", -gap),
            ("sales_floor", false) => format!("Запас по выручке составляет {gap:.2} ₽."),
            (_, true) => format!("Себестоимость выше предела на {:.2} ₽.", -gap),
            (_, false) => format!("До предела остаётся {gap:.2} ₽."),
        };
        Ok(format!("{conclusion}\n\n{action} {distance} {check}"))
    }
}

fn compute<'a>(
    checked: &Checked<'a>,
    expected: &[(Measure, Decimal)],
) -> Result<(Evidence<'a>, String)> {
    let mut trace = vec![];
    let mut inputs = [Decimal::ZERO; 2];
    let mut values = vec![];
    let rows = checked.evaluate(
        |month, m| {
            let value = source(month, m)?;
            inputs[if m == Revenue { 0 } else { 1 }] = value;
            Ok(value)
        },
        &mut trace,
        &mut values,
    )?;
    ensure!(rows == expected, "numeric mismatch");
    eprintln!("verified operations={trace:?}");
    let [base, cost] = inputs;
    ensure!(base > Decimal::ZERO && cost > Decimal::ZERO, "missing base");
    let actual = base - cost;
    let actual_margin = round2(actual * Decimal::from(100) / base);
    let mut amounts = inputs;
    for (node, value) in checked.graph.nodes.iter().zip(values) {
        if let Node::Up(i, _) | Node::Down(i, _) = node {
            amounts[if checked.graph.nodes[*i] == Node::Revenue {
                0
            } else {
                1
            }] = value;
        }
    }
    let mut assumptions = vec![];
    for c in &checked.input.task.changes {
        let sign = if c.direction == Direction::Up {
            Decimal::ONE
        } else {
            -Decimal::ONE
        };
        let rate = sign * checked.input.rates[c.rate as usize];
        assumptions.push(format!(
            "{} {:+}%",
            if c.measure == Revenue {
                "выручка"
            } else {
                "себестоимость"
            },
            rate * Decimal::from(100)
        ));
    }
    let projected = !assumptions.is_empty();
    if projected {
        ensure!(
            rows.iter().any(|r| r.0 == Profit) && rows.iter().any(|r| r.0 == Margin),
            "incomplete comparison"
        );
    }
    let mut text = if projected {
        format!("Сценарий: {}.\n\n", assumptions.join(", "))
    } else {
        String::from("Фактические показатели.\n\n")
    };
    let mut profit = actual;
    let mut margin = actual_margin;
    for (m, v) in rows {
        let (name, unit) = match m {
            Revenue => ("Выручка", "₽"),
            Cost => ("Себестоимость", "₽"),
            Profit => {
                profit = v;
                ("Валовая прибыль", "₽")
            }
            Margin => {
                margin = v;
                ("Маржинальность", "%")
            }
        };
        writeln!(text, "- {name}: {v:.2} {unit}")?;
    }
    if projected {
        writeln!(
            text,
            "\nРасчёт: {:.2} ₽ выручки − {:.2} ₽ себестоимости = {profit:.2} ₽ валовой прибыли.",
            amounts[0], amounts[1]
        )?;
        writeln!(
            text,
            "\nФакт: прибыль {actual:.2} ₽, маржинальность {actual_margin:.2} %. Изменение: {:+.2} ₽ и {:+.2} п.п.",
            profit - actual,
            margin - actual_margin
        )?;
    }
    Ok((
        Evidence {
            input: checked.input,
            sales: amounts[0],
            cost: amounts[1],
            actual,
            actual_margin,
            profit,
            margin,
            projected,
        },
        text,
    ))
}

#[cfg(test)]
#[tokio::test]
async fn closed_phases_and_bound_advice() -> Result<()> {
    use crate::{Goal, PolzaPayload, ReasoningParam, SafeSignals, TokenParam};
    use wiremock::{Mock, MockServer, ResponseTemplate, matchers::method};
    let opts = PayloadOptions {
        model: "qwen/qwen4-35b-a3b",
        store_false: true,
        temperature_zero: true,
        token_param: TokenParam::MaxTokens(960),
        reasoning_param: ReasoningParam::PolzaEffort("none"),
        polza: Some(PolzaPayload {
            only: &["chutes/fp4".into()],
            allow_fallbacks: false,
            require_parameters: true,
            max_prompt_rub: Some(5),
            max_completion_rub: Some(40),
            max_request_rub: Some(0),
            data_residency_ru: false,
        }),
        use_json_schema: true,
        goals: &[Goal::Analyze],
        signals: SafeSignals::default(),
    };
    let plan = |q| {
        Ok::<_, anyhow::Error>(
            Phase::Plan(&baseline(q)?.task)
                .body(opts)?
                .text()
                .to_owned(),
        )
    };
    let body = plan(SCENARIO)?;
    ensure!(
        body.len() <= 4096
            && body == plan(SUBSTITUTE)?
            && body == plan(REORDER)?
            && body != plan(FACT)?,
        "plan disclosure"
    );
    let task = baseline(SCENARIO)?;
    let graph=task.validate(r#"{"nodes":[{"op":"revenue"},{"op":"cost"},{"op":"down","params":[0,"X"]},{"op":"down","params":[1,"Y"]},{"op":"sub","params":[2,3]},{"op":"percent","params":[4,2]}],"outputs":[["profit",4],["margin",5]]}"#)?;
    let (e, _) = compute(&graph, &reference(12500 * 92, 7400 * 88, &[Profit, Margin]))?;
    let mut releases = Releases::default();
    assert!(releases.admit(&task, &Phase::Analysis(&e)).is_err());
    releases.admit(&task, &Phase::Plan(&task.task))?;
    releases.admit(&task, &Phase::Analysis(&e))?;
    assert!(releases.admit(&task, &Phase::Analysis(&e)).is_err());
    for q in [SCENARIO, REORDER, SUBSTITUTE, SINGLE] {
        let next = baseline(q)?;
        assert!(releases.admit(&next, &Phase::Plan(&next.task)).is_err());
    }
    let other = baseline(MIXED)?;
    releases.admit(&other, &Phase::Plan(&other.task))?;
    assert!(releases.admit(&other, &Phase::Analysis(&e)).is_err());
    for q in [FACT, IMPLICIT] {
        let next = baseline(q)?;
        releases.admit(&next, &Phase::Plan(&next.task))?;
    }
    for extra in [
        "test@example.invalid",
        "+70000000000",
        "по заказу TEST-42",
        "по одному клиенту",
        "Иван Тестов",
    ] {
        assert!(inspect(&format!("{FACT} {extra}")).is_err());
    }
    let msg = Phase::Analysis(&e).body(opts)?;
    let decoded: Value = serde_json::from_str(msg.text())?;
    ensure!(
        decoded["messages"][1]["content"] == "projected;gross_profit=down;gross_margin=up",
        "analysis disclosure"
    );
    let server = MockServer::start().await;
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.private")
        .join(Uuid::new_v4().to_string());
    let log = dir.join("audit.jsonl");
    let endpoint = format!("{}/chat/completions", server.uri());
    let gw = Gateway::for_test_loopback("polza", opts.model, endpoint.clone(), &dir)?;
    Mock::given(method("POST"))
        .respond_with(move |req: &wiremock::Request| {
            let raw = fs::read_to_string(&log).unwrap();
            let pre: Value = serde_json::from_str(raw.lines().last().unwrap()).unwrap();
            assert_eq!(pre["delivery_status"], "attempted");
            assert_eq!(pre["destination"], endpoint);
            assert_eq!(
                pre["payload_sha256"],
                format!("{:x}", Sha256::digest(&req.body))
            );
            ResponseTemplate::new(503)
        })
        .mount(&server)
        .await;
    for payload in [Phase::Plan(&task.task).body(opts)?, msg] {
        let mut stats = GatewayCallStats::default();
        assert!(
            gw.provider
                .complete_cloud_json(
                    &gw.journal,
                    Uuid::new_v4(),
                    &payload,
                    || unreachable!(),
                    &mut stats
                )
                .await
                .is_err()
        );
        assert_eq!(stats.network_calls, 1);
    }
    let wire = server.received_requests().await.unwrap();
    assert_eq!(wire.len(), 2);
    for (req, expected) in wire
        .iter()
        .zip([body, Phase::Analysis(&e).body(opts)?.text().to_owned()])
    {
        assert_eq!(req.headers["host"], server.address().to_string());
        assert_eq!(req.url.path(), "/chat/completions");
        assert!(req.url.query().is_none());
        assert_eq!(req.body, expected.as_bytes());
        assert!(req.headers.keys().all(|k| matches!(
            k.as_str(),
            "accept" | "authorization" | "host" | "content-length" | "content-type"
        )));
        assert!(req.headers.contains_key("authorization"));
    }
    fs::remove_dir_all(dir)?;
    let advice = r#"{"conclusion":"divergence","target":"actual_profit","action":{"lever":"cost_ceiling","formula":"subtract_target_from_sales","check":"purchase_prices"}}"#;
    ensure!(e.explain(advice)?.contains("6400.00"), "wrong ceiling");
    for s in [
        advice.replace("divergence", "both_down"),
        advice.replace("actual_profit", "break_even"),
        advice.replace("purchase_prices", "discounts"),
        advice.replace("subtract_target_from_sales", "add_target_to_cost"),
    ] {
        ensure!(e.explain(&s).is_err(), "unverified synthesis");
    }
    Ok(())
}

pub async fn run_polza(mut gw: Gateway) -> Result<()> {
    ensure!(
        std::env::var("RC9_POLZA").as_deref() == Ok("approved-5-rub")
            && [
                "PRIVACYGATE_RC8_EXTENSION",
                "PRIVACYGATE_RC8_BUDGET",
                "PRIVACYGATE_RC6_BUDGET",
                "PRIVACYGATE_RC5_BUDGET"
            ]
            .iter()
            .all(|k| std::env::var_os(k).is_none())
            && gw.provider() == "polza"
            && gw.model() == "qwen/qwen4-35b-a3b"
            && gw.retries == 0
            && gw.status().active_routes == ["chutes/fp4"]
            && gw.status().base_url == "https://polza.ai/api/v1",
        "unapproved run"
    );
    let (mut helper, journal) = Extractor::start()?;
    gw.journal = journal;
    let budget = gw.journal.0.parent().context("run")?.join("rc9-budget");
    // An existing reservation directory also covers interrupted and concurrent runs.
    fs::create_dir(&budget).context("previous authorization already used")?;
    ensure!(budget.canonicalize()? == budget, "budget path");
    let cases = [
        (
            FACT,
            reference(1250000, 740000, &[Revenue, Cost, Profit, Margin]),
        ),
        (
            SCENARIO,
            reference(12500 * 92, 7400 * 88, &[Profit, Margin]),
        ),
        (MIXED, reference(12500 * 90, 7400 * 105, &[Profit, Margin])),
        (IMPLICIT, reference(1250000, 740000, &[Margin])),
    ];
    let mut report = String::from("# Синтетическая проверка · ноябрь · Polza.AI\n");
    let mut complete = 0;
    let mut releases = Releases::default();
    for (i, (q, expected)) in cases.iter().enumerate() {
        eprintln!("case={i}");
        let task = helper.extract(q)?;
        let Some(graph) = Phase::Plan(&task.task)
            .call(&gw, &task, &mut releases)
            .await?
        else {
            continue;
        };
        let checked = match task.validate(&graph) {
            Ok(checked) => checked,
            Err(error) => {
                eprintln!("plan rejected: {error}");
                continue;
            }
        };
        let (evidence, description) = compute(&checked, expected)?;
        let Some(analysis) = Phase::Analysis(&evidence)
            .call(&gw, &task, &mut releases)
            .await?
        else {
            continue;
        };
        match evidence.explain(&analysis) {
            Ok(answer) => {
                writeln!(report, "\n## {q}\n\n{description}\n{answer}\n")?;
                fs::write(gw.journal.0.join("answers.md"), &report)?;
                complete += 1;
                eprintln!("verified plan, calculation and analysis");
            }
            Err(error) => eprintln!("analysis rejected: {error}"),
        }
    }
    helper.finish()?;
    eprintln!(
        "complete={complete}/{} reserved_slots={}",
        cases.len(),
        fs::read_dir(budget)?.count()
    );
    ensure!(complete == cases.len(), "partial cloud run");
    Ok(())
}

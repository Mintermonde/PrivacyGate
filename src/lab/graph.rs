use super::{
    Report,
    intent::{Goal, Intent},
    model::Worker,
};
use anyhow::{Context, Result, bail, ensure};
use engine::{
    expr::{Expr, ExprEnv, eval, round2},
    lab,
};
use rust_decimal::Decimal;
use sqlx::SqlitePool;
use std::collections::{BTreeMap, BTreeSet};

const CATALOG: &str = "Plan a minimal JSON DAG {\"sources\":[...],\"steps\":[...]} with NO duplicates, NO unused nodes, and NO cross-domain nodes. `sources` (DB reads ONLY): `sales`, `cost` for financial tasks; `orders`, `debt` for customer_orders_debt_ranking. Financial `steps`: (1) If task=rate_scenario: `change_sales(sales)`, `change_cost(cost)`, `profit(change_sales-change_cost)`, `margin(profit/change_sales)`. (2) If task=unit_profit_target_cost: `profit(sales-cost)`, `scaled_profit(profit/sales)`, `target_cost(sales)`, then `compare` iff two_months=true (note: target profitability is a fixed input rate here, not a separate output node). (3) If task=period_comparison or margin_only: `profit(sales-cost)`, `margin(profit/sales)` [or `cost_share(cost/sales),complement(cost_share)`], then `compare` iff two_months=true. Customer `steps` (`customer_orders_debt_ranking` ONLY): `intersect(orders+debt)`, `count(intersect)` (before limit), `ratio(debt/orders)`, `rank(ratio)`, `top(rank)`, `sum(top)`. Close JSON right after the final required step.";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Op {
    Sales,
    Cost,
    ChangeSales,
    ChangeCost,
    Profit,
    Margin,
    CostShare,
    Complement,
    ScaledProfit,
    TargetCost,
    Compare,
    Orders,
    Debt,
    Intersect,
    Count,
    Ratio,
    Rank,
    Top,
    Sum,
}
use Op::*;

pub struct Graph(Vec<Op>);

impl Graph {
    pub fn plan(input: &Intent, meaning: &str, worker: &mut Worker) -> Result<Self> {
        let grammar = r#"root ::= "{\"sources\":[" src ("," src){0,3} "],\"steps\":[" step ("," step){0,11} "]}"
src ::= "\"sales\"" | "\"cost\"" | "\"orders\"" | "\"debt\""
step ::= "\"profit(" base "-" base ")\"" | "\"margin(profit/" base ")\"" | "\"cost_share(" base "/" base ")\"" | "\"complement(cost_share)\"" | "\"scaled_profit(profit/" base ")\"" | "\"target_cost(" base ")\"" | "\"compare\"" | "\"change_sales(sales)\"" | "\"change_cost(cost)\"" | "\"intersect(orders+debt)\"" | "\"count(intersect)\"" | "\"ratio(debt/orders)\"" | "\"ratio(orders/debt)\"" | "\"rank(ratio)\"" | "\"rank(debt)\"" | "\"top(rank)\"" | "\"sum(top)\"" | "\"sum(intersect)\""
base ::= "sales" | "cost" | "change_sales" | "change_cost""#;
        let raw = worker.ask(CATALOG, meaning, grammar)?;
        Self::validate(input, &raw)
    }

    fn validate(input: &Intent, raw: &str) -> Result<Self> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct PlanJson {
            sources: Vec<String>,
            steps: Vec<String>,
        }
        let raw_nodes: Vec<String> = if raw.trim_start().starts_with('{') {
            let parsed: PlanJson = serde_json::from_str(raw.trim())?;
            ensure!(!parsed.sources.is_empty(), "missing sources");
            ensure!(
                parsed
                    .sources
                    .iter()
                    .all(|s| matches!(s.as_str(), "sales" | "cost" | "orders" | "debt")),
                "invalid source"
            );
            parsed.sources.into_iter().chain(parsed.steps).collect()
        } else {
            raw.split(',').map(str::to_owned).collect()
        };
        let nodes: Vec<Op> = raw_nodes
            .iter()
            .map(|s| {
                serde_json::from_value(serde_json::Value::String(
                    s.split('(').next().unwrap_or_default().into(),
                ))
            })
            .collect::<Result<_, _>>()?;
        let unique: BTreeSet<_> = nodes.iter().copied().collect();
        ensure!(nodes.len() == unique.len(), "duplicate");
        let (rev, expense) = if matches!(input.goal, Goal::Scenario { .. }) {
            ("change_sales", "change_cost")
        } else {
            ("sales", "cost")
        };
        for (node, text) in nodes.iter().zip(raw_nodes.iter()) {
            let args = match node {
                Sales | Cost | Compare | Orders | Debt => String::new(),
                Profit => format!("({rev}-{expense})"),
                Margin | ScaledProfit => format!("(profit/{rev})"),
                CostShare => format!("({expense}/{rev})"),
                ChangeSales | TargetCost => "(sales)".into(),
                ChangeCost => "(cost)".into(),
                Complement => "(cost_share)".into(),
                Intersect => "(orders+debt)".into(),
                Count => "(intersect)".into(),
                Ratio => "(debt/orders)".into(),
                Rank => "(ratio)".into(),
                Top => "(rank)".into(),
                Sum => "(top)".into(),
            };
            ensure!(
                text.find('(').map_or("", |i| &text[i..]) == args,
                "wrong operands"
            );
        }
        let (r, c) = if matches!(input.goal, Goal::Scenario { .. }) {
            (ChangeSales, ChangeCost)
        } else {
            (Sales, Cost)
        };
        let margin = if unique.contains(&Complement) {
            Complement
        } else {
            Margin
        };
        let goals = match input.goal {
            Goal::Customers { .. } => vec![Count, Sum],
            Goal::Compare => vec![Sales, Cost, Profit, margin, Compare],
            Goal::Scenario { .. } => vec![Profit, margin],
            Goal::Unit { .. } => vec![ScaledProfit, TargetCost, Compare],
            Goal::Margin => vec![margin],
        };
        let deps = |op| match op {
            Sales | Cost | Orders | Debt => vec![],
            ChangeSales | TargetCost => vec![Sales],
            ChangeCost => vec![Cost],
            Profit | CostShare => vec![r, c],
            Margin | ScaledProfit => vec![Profit, r],
            Complement => vec![CostShare],
            Compare => goals.iter().copied().filter(|o| *o != Compare).collect(),
            Intersect => vec![Orders, Debt],
            Count | Ratio => vec![Intersect],
            Rank => vec![Ratio],
            Top => vec![Rank],
            Sum => vec![Top],
        };
        let mut required = BTreeSet::new();
        let mut stack = goals.clone();
        while let Some(op) = stack.pop() {
            if required.insert(op) {
                stack.extend(deps(op));
            }
        }
        ensure!(required == unique, "missing or unused dependency");
        let mut sorted = Vec::new();
        while sorted.len() < nodes.len() {
            let op = nodes
                .iter()
                .copied()
                .find(|op| !sorted.contains(op) && deps(*op).iter().all(|d| sorted.contains(d)))
                .context("cycle")?;
            sorted.push(op);
        }
        Ok(Self(sorted))
    }

    pub async fn execute(&self, input: &Intent, db: &SqlitePool, today: &str) -> Result<Report> {
        let mut report = Report::default();
        if let Goal::Customers {
            orders,
            debt,
            limit,
        } = input.goal
        {
            let mut o = lab::Totals::new();
            let mut d = lab::Totals::new();
            let mut pool = vec![];
            let mut ranking = vec![];
            for op in &self.0 {
                match op {
                    Orders => {
                        o = lab::totals(db, &input.months[0], None).await?;
                        o.retain(|_, v| v.1 > orders);
                    }
                    Debt => {
                        d = lab::totals(db, "", Some(today)).await?;
                        d.retain(|_, v| v.1 > debt);
                    }
                    Intersect => pool = o.keys().filter(|k| d.contains_key(*k)).cloned().collect(),
                    Count => report.count = Some(pool.len()),
                    Ratio => {
                        for k in &pool {
                            ranking.push((ratio(d[k].1, o[k].1, Decimal::ONE_HUNDRED)?, k.clone()));
                        }
                    }
                    Rank => ranking.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1))),
                    Top => ranking.truncate(limit),
                    Sum => {
                        report.total = Some(money(eval(
                            &Expr::Sum(ranking.iter().map(|(_, k)| d[k].1).collect()),
                            &ExprEnv::default(),
                        )?))
                    }
                    _ => bail!("customer types"),
                }
                report.trace.push(format!("{op:?}"));
            }
            report.columns = labels(&["Клиент", "Заказы, ₽", "Долг, ₽", "Долг / заказы, %"]);
            for (p, key) in ranking {
                report.rows.push(vec![
                    o[&key].0.clone(),
                    money(o[&key].1),
                    money(d[&key].1),
                    money(p),
                ]);
            }
            report.note = format!(
                "Заказы за {} > {orders} ₽ по клиенту, долг на {today} > {debt} ₽. По убыванию отношения, до {limit} строк.",
                input.months[0]
            );
            return Ok(report);
        }
        let scenario = matches!(input.goal, Goal::Scenario { .. });
        let mut values =
            vec![BTreeMap::<Op, Decimal>::new(); if scenario { 2 } else { input.months.len() }];
        let mut line_sales = vec![Decimal::ZERO; input.months.len()];
        let mut delta = false;
        for &op in &self.0 {
            if op == Compare {
                delta = true;
            } else {
                for (i, m) in values.iter_mut().enumerate() {
                    let period = if scenario { 0 } else { i };
                    let month = &input.months[period];
                    let r = if scenario { ChangeSales } else { Sales };
                    let c = if scenario { ChangeCost } else { Cost };
                    let value = match op {
                        Sales => lab::revenue(db, month).await?,
                        Cost => {
                            let (sales, cost) = lab::lines(db, month).await?;
                            line_sales[period] = sales;
                            cost
                        }
                        ChangeSales | ChangeCost => {
                            let Goal::Scenario { sales, cost } = input.goal else {
                                bail!("scenario")
                            };
                            let (base, rate) = if op == ChangeSales {
                                (m[&Sales], sales)
                            } else {
                                (m[&Cost], cost)
                            };
                            if i == 0 {
                                base
                            } else {
                                base * (Decimal::ONE + rate)
                            }
                        }
                        Profit => m[&r] - m[&c],
                        Margin => ratio(m[&Profit], m[&r], Decimal::ONE_HUNDRED)?,
                        CostShare => ratio(m[&c], m[&r], Decimal::ONE_HUNDRED)?,
                        Complement => Decimal::ONE_HUNDRED - m[&CostShare],
                        ScaledProfit => {
                            let Goal::Unit { scale, .. } = input.goal else {
                                bail!("scale")
                            };
                            ratio(m[&Profit], m[&r], scale)?
                        }
                        TargetCost => {
                            let Goal::Unit { margin, .. } = input.goal else {
                                bail!("target")
                            };
                            m[&Sales] * (Decimal::ONE - margin)
                        }
                        _ => bail!("numeric type"),
                    };
                    m.insert(op, value);
                }
            }
            report.trace.push(format!("{op:?}"));
        }
        ensure!(
            line_sales
                .iter()
                .zip(&values)
                .all(|(line, m)| *line == m[&Sales]),
            "unreconciled revenue"
        );
        let margin = if self.0.contains(&Complement) {
            Complement
        } else {
            Margin
        };
        let cols = match input.goal {
            Goal::Unit { scale, margin } => {
                report.columns = vec![
                    "Месяц".into(),
                    format!("Прибыль на {scale} ₽, ₽"),
                    format!("Себестоимость при {}%, ₽", margin * Decimal::ONE_HUNDRED),
                ];
                report.note =
                    "Целевая себестоимость рассчитана при неизменной выручке каждого месяца."
                        .into();
                vec![ScaledProfit, TargetCost]
            }
            Goal::Scenario { sales, cost } => {
                report.columns = labels(&[
                    "База",
                    "Выручка, ₽",
                    "Себестоимость, ₽",
                    "Прибыль, ₽",
                    "Маржа, %",
                ]);
                report.note = format!(
                    "{}: выручка {:+}%, себестоимость {:+}%. Обе ставки применены к факту.",
                    input.months[0],
                    sales * Decimal::ONE_HUNDRED,
                    cost * Decimal::ONE_HUNDRED
                );
                vec![ChangeSales, ChangeCost, Profit, margin]
            }
            Goal::Compare => {
                report.columns = labels(&[
                    "Месяц",
                    "Выручка, ₽",
                    "Себестоимость, ₽",
                    "Прибыль, ₽",
                    "Маржа, % / Δ п.п.",
                ]);
                report.note="Изменение: второй месяц минус первый. Разница маржинальности — в процентных пунктах.".into();
                vec![Sales, Cost, Profit, margin]
            }
            Goal::Margin => {
                report.columns = labels(&["Месяц", "Маржа, %"]);
                vec![margin]
            }
            _ => bail!("domain"),
        };
        for (i, m) in values.iter().enumerate() {
            let label = if scenario {
                ["Факт", "Сценарий"][i].into()
            } else {
                input.months[i].clone()
            };
            let mut row = vec![label];
            row.extend(cols.iter().map(|c| money(m[c])));
            report.rows.push(row);
        }
        if delta {
            let mut row = vec!["Изменение".into()];
            row.extend(cols.iter().map(|c| money(values[1][c] - values[0][c])));
            report.rows.push(row);
        }
        Ok(report)
    }
}

fn ratio(a: Decimal, b: Decimal, per: Decimal) -> Result<Decimal> {
    eval(
        &Expr::Ratio {
            num: Box::new(Expr::Const(a)),
            den: Box::new(Expr::Const(b)),
            per,
        },
        &ExprEnv::default(),
    )
}
fn money(v: Decimal) -> String {
    format!("{:.2}", round2(v))
}
fn labels(s: &[&str]) -> Vec<String> {
    s.iter().map(|x| x.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "lab")]
    #[tokio::test]
    async fn synthetic_execution_against_oracle() -> Result<()> {
        let questions = include_str!("../../frontend/src/Lab.tsx")
            .split("<li>")
            .skip(1)
            .map(|s| s.split("</li>").next().unwrap());
        let plans = [
            "sales,cost,profit(sales-cost),scaled_profit(profit/sales),target_cost(sales),compare",
            "sales,cost,profit(sales-cost),margin(profit/sales),compare",
            "orders,debt,intersect(orders+debt),count(intersect),ratio(debt/orders),rank(ratio),top(rank),sum(top)",
            "sales,cost,change_sales(sales),change_cost(cost),profit(change_sales-change_cost),margin(profit/change_sales)",
        ];
        let (db, _) = crate::data::open(
            std::path::Path::new(".private/rc11-synthetic.sqlite"),
            "2026-12-01".parse()?,
        )
        .await?;
        let mut reports = vec![];
        for (q, plan) in questions.zip(plans) {
            let task = super::super::intent::inspect(q)?;
            let graph = Graph::validate(&task, plan)?;
            let mut r = graph.execute(&task, &db, "2026-12-01").await?;
            r.status = "execution";
            reports.push(r);
        }
        db.close().await;
        let file = format!(".private/exec-{}.json", uuid::Uuid::new_v4());
        std::fs::write(&file, serde_json::to_vec(&reports)?)?;
        let check = std::process::Command::new("python")
            .args(["-B", "scripts/rc11_oracle.py", "execution", &file])
            .status()?;
        std::fs::remove_file(file)?;
        ensure!(check.success(), "oracle");
        Ok(())
    }
    #[test]
    fn validate_before_read() {
        let t = super::super::intent::inspect("Покажи маржинальность за сентябрь").unwrap();
        for bad in [
            "sales,margin",
            "sales,cost,profit,margin,debt",
            "sales,cost,profit,profit,margin",
            "sales,cost,margin,profit,change_cost",
        ] {
            assert!(Graph::validate(&t, bad).is_err());
        }
        assert!(Graph::validate(&t, "sales,cost,profit(sales-cost),margin(profit/cost)").is_err());
        let a = Graph::validate(&t, "sales,cost,profit(sales-cost),margin(profit/sales)").unwrap();
        let b = Graph::validate(
            &t,
            "sales,cost,cost_share(cost/sales),complement(cost_share)",
        )
        .unwrap();
        assert_ne!(a.0, b.0);
        assert!(
            Graph::validate(
                &t,
                r#"{"sources":["sales","cost"],"steps":["profit(sales-cost)","margin(profit/sales)"]}"#,
            )
            .is_ok()
        );
        for bad_json in [
            r#"{"sources":[],"steps":["profit(sales-cost)"]}"#,
            r#"{"sources":["profit(sales-cost)"],"steps":["margin(profit/sales)"]}"#,
            r#"{"sources":["sales","sales"],"steps":["profit(sales-cost)","margin(profit/sales)"]}"#,
            r#"{"sources":["sales","cost"],"steps":["profit(sales-cost)","margin(profit/cost)"]}"#,
            r#"{"sources":["sales","cost"],"steps":["profit(sales-cost)","margin(profit/sales)","compare"]}"#,
            r#"{"sources":["orders","debt"],"steps":["intersect(orders+debt)"]}"#,
            r#"{"sources":["sales","cost"],"steps":["profit(sales-cost)","margin(profit/sales)"],"extra":[]}"#,
        ] {
            assert!(
                Graph::validate(&t, bad_json).is_err(),
                "accepted bad JSON: {bad_json}"
            );
        }
    }
}

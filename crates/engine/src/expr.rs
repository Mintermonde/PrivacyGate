use anyhow::{Context, Result, bail, ensure};
use rust_decimal::{Decimal, RoundingStrategy};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ScopeLevel {
    Population,
    Filtered,
    TopN,
    PriorSelection,
    CurrentPage,
}

impl ScopeLevel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Population => "общая совокупность",
            Self::Filtered => "отфильтрованная выборка",
            Self::TopN => "выбранный Top-N",
            Self::PriorSelection => "предыдущая выборка",
            Self::CurrentPage => "текущая страница",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MetricRef {
    Revenue,
    Cost,
    Profit,
    Margin,
    Markup,
    Average,
    OrdersCount,
    OrdersSum,
    Debt,
    Credit,
    ExpectedRepayment,
    RemainingDebt,
    StockUnits,
    StockPositions,
    PayrollAccrued,
    PayrollNet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeasureUnit {
    Rubles,
    Percent,
    Units,
    RatioPer(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Gt,
    Ge,
    Lt,
    Le,
    Eq,
}

impl CmpOp {
    pub fn invert(self) -> Self {
        match self {
            Self::Gt => Self::Le,
            Self::Ge => Self::Lt,
            Self::Lt => Self::Ge,
            Self::Le => Self::Gt,
            Self::Eq => Self::Eq,
        }
    }

    pub fn eval(self, lhs: Decimal, rhs: Decimal) -> bool {
        match self {
            Self::Gt => lhs > rhs,
            Self::Ge => lhs >= rhs,
            Self::Lt => lhs < rhs,
            Self::Le => lhs <= rhs,
            Self::Eq => lhs == rhs,
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Gt => ">",
            Self::Ge => ">=",
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Eq => "=",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueTarget {
    BaseMetric,
    ProjectedValue,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Predicate {
    pub target: ValueTarget,
    pub op: CmpOp,
    pub value: Decimal,
}

impl Predicate {
    pub fn eval(&self, candidate: Decimal) -> bool {
        self.op.eval(candidate, self.value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    Metric(MetricRef, ScopeLevel),
    Const(Decimal),
    Add(Box<Expr>, Box<Expr>),
    Sub(Box<Expr>, Box<Expr>),
    Mul(Box<Expr>, Box<Expr>),
    Div(Box<Expr>, Box<Expr>),
    Sum(Vec<Decimal>),
    Average(Vec<Decimal>),
    Count(usize),
    CountDistinct(usize),
    Min(Vec<Decimal>),
    Max(Vec<Decimal>),
    Percentage {
        part: Box<Expr>,
        whole: Box<Expr>,
    },
    Ratio {
        num: Box<Expr>,
        den: Box<Expr>,
        per: Decimal,
    },
    AbsoluteChange {
        current: Box<Expr>,
        base: Box<Expr>,
    },
    RelativeChange {
        current: Box<Expr>,
        base: Box<Expr>,
    },
    Conditional {
        predicate: Predicate,
        candidate: Box<Expr>,
        then_expr: Box<Expr>,
        else_expr: Box<Expr>,
    },
    DerivedMetric {
        name: String,
        unit: MeasureUnit,
        expr: Box<Expr>,
    },
    ScenarioProjection {
        base: Box<Expr>,
        factor: Decimal,
        label: String,
    },
}

#[derive(Debug, Default, Clone)]
pub struct ExprEnv {
    pub scalars: BTreeMap<(MetricRef, ScopeLevel), Decimal>,
}

impl ExprEnv {
    pub fn set(&mut self, metric: MetricRef, scope: ScopeLevel, value: Decimal) {
        self.scalars.insert((metric, scope), value);
    }

    pub fn get(&self, metric: MetricRef, scope: ScopeLevel) -> Result<Decimal> {
        self.scalars
            .get(&(metric, scope))
            .copied()
            .with_context(|| format!("Не задано значение метрики {metric:?} для {scope:?}"))
    }
}

pub fn round2(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

/// Evaluates a typed analytical expression strictly in checked Decimal arithmetic.
/// Never executes dynamic SQL or arbitrary code.
pub fn eval(expr: &Expr, env: &ExprEnv) -> Result<Decimal> {
    match expr {
        Expr::Metric(m, s) => env.get(*m, *s),
        Expr::Const(v) => Ok(*v),
        Expr::Add(a, b) => eval(a, env)?
            .checked_add(eval(b, env)?)
            .context("Переполнение при сложении"),
        Expr::Sub(a, b) => eval(a, env)?
            .checked_sub(eval(b, env)?)
            .context("Переполнение при вычитании"),
        Expr::Mul(a, b) => eval(a, env)?
            .checked_mul(eval(b, env)?)
            .context("Переполнение при умножении"),
        Expr::Div(a, b) => {
            let num = eval(a, env)?;
            let den = eval(b, env)?;
            ensure!(!den.is_zero(), "Деление на ноль недопустимо");
            num.checked_div(den).context("Переполнение при делении")
        }
        Expr::Sum(vals) => {
            let mut acc = Decimal::ZERO;
            for v in vals {
                acc = acc.checked_add(*v).context("Переполнение суммы")?;
            }
            Ok(acc)
        }
        Expr::Average(vals) => {
            ensure!(!vals.is_empty(), "Пустая выборка для среднего");
            let sum = eval(&Expr::Sum(vals.clone()), env)?;
            Ok(sum / Decimal::from(vals.len()))
        }
        Expr::Count(n) | Expr::CountDistinct(n) => Ok(Decimal::from(*n)),
        Expr::Min(vals) => vals
            .iter()
            .copied()
            .min()
            .context("Пустая выборка для минимума"),
        Expr::Max(vals) => vals
            .iter()
            .copied()
            .max()
            .context("Пустая выборка для максимума"),
        Expr::Percentage { part, whole } => {
            let p = eval(part, env)?;
            let w = eval(whole, env)?;
            ensure!(!w.is_zero(), "База для расчёта процента равна нулю");
            Ok((p / w) * Decimal::from(100))
        }
        Expr::Ratio { num, den, per } => {
            let n = eval(num, env)?;
            let d = eval(den, env)?;
            ensure!(!d.is_zero(), "Знаменатель удельного показателя равен нулю");
            let scaled = (n / d)
                .checked_mul(*per)
                .context("Переполнение при масштабировании отношения")?;
            Ok(scaled)
        }
        Expr::AbsoluteChange { current, base } => {
            let c = eval(current, env)?;
            let b = eval(base, env)?;
            c.checked_sub(b).context("Переполнение разности")
        }
        Expr::RelativeChange { current, base } => {
            let c = eval(current, env)?;
            let b = eval(base, env)?;
            ensure!(!b.is_zero(), "База относительного изменения равна нулю");
            Ok(((c - b) / b) * Decimal::from(100))
        }
        Expr::Conditional {
            predicate,
            candidate,
            then_expr,
            else_expr,
        } => {
            let val = eval(candidate, env)?;
            if predicate.eval(val) {
                eval(then_expr, env)
            } else {
                eval(else_expr, env)
            }
        }
        Expr::DerivedMetric { expr, .. } => eval(expr, env),
        Expr::ScenarioProjection { base, factor, .. } => {
            let b = eval(base, env)?;
            b.checked_mul(*factor)
                .context("Переполнение сценарного расчёта")
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScenarioRow {
    pub key: String,
    pub label: String,
    pub base: Decimal,
    pub projected: Decimal,
    pub remaining: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScenarioSummary {
    pub base_sum: Decimal,
    pub projected_sum: Decimal,
    pub remaining_sum: Decimal,
    pub rows: Vec<ScenarioRow>,
}

/// Applies scenario projection factor and optional post-scenario predicate in order:
/// row projection -> post-scenario filter -> kopek-reconciled totals.
pub fn apply_scenario(
    items: &[(String, String, Decimal)],
    factor: Decimal,
    post_filter: Option<&Predicate>,
) -> Result<ScenarioSummary> {
    if factor.is_sign_negative() {
        bail!("Отрицательный сценарный коэффициент не поддерживается");
    }
    let mut rows = Vec::new();
    let mut exact_base = Decimal::ZERO;
    let mut exact_proj = Decimal::ZERO;
    for (key, label, base) in items {
        let projected_exact = base
            .checked_mul(factor)
            .context("Переполнение проекции строки")?;
        if let Some(pred) = post_filter {
            let test_val = match pred.target {
                ValueTarget::BaseMetric => *base,
                ValueTarget::ProjectedValue => projected_exact,
            };
            if !pred.eval(test_val) {
                continue;
            }
        }
        exact_base += *base;
        exact_proj += projected_exact;
        let base_q = round2(*base);
        let proj_q = round2(projected_exact);
        rows.push(ScenarioRow {
            key: key.clone(),
            label: label.clone(),
            base: base_q,
            projected: proj_q,
            remaining: base_q - proj_q,
        });
    }
    let base_sum = round2(exact_base);
    let projected_sum = round2(exact_proj);
    Ok(ScenarioSummary {
        base_sum,
        projected_sum,
        remaining_sum: base_sum - projected_sum,
        rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_all_typed_expression_primitives_and_compositions() -> Result<()> {
        let mut env = ExprEnv::default();
        env.set(
            MetricRef::Revenue,
            ScopeLevel::Population,
            Decimal::from(1000),
        );
        env.set(MetricRef::Cost, ScopeLevel::Population, Decimal::from(650));
        env.set(
            MetricRef::Profit,
            ScopeLevel::Population,
            Decimal::from(350),
        );
        env.set(
            MetricRef::Revenue,
            ScopeLevel::Filtered,
            Decimal::from(1200),
        );
        env.set(MetricRef::Debt, ScopeLevel::TopN, Decimal::from(400));
        env.set(MetricRef::Debt, ScopeLevel::Population, Decimal::from(1000));

        assert_eq!(
            eval(
                &Expr::Add(
                    Box::new(Expr::Const(10.into())),
                    Box::new(Expr::Const(5.into()))
                ),
                &env
            )?,
            Decimal::from(15)
        );
        assert_eq!(
            eval(
                &Expr::Sub(
                    Box::new(Expr::Metric(MetricRef::Revenue, ScopeLevel::Population)),
                    Box::new(Expr::Metric(MetricRef::Cost, ScopeLevel::Population))
                ),
                &env
            )?,
            Decimal::from(350)
        );
        assert_eq!(
            eval(
                &Expr::Mul(
                    Box::new(Expr::Metric(MetricRef::Debt, ScopeLevel::TopN)),
                    Box::new(Expr::Const(Decimal::new(25, 2)))
                ),
                &env
            )?,
            Decimal::from(100)
        );
        assert_eq!(
            eval(
                &Expr::Div(
                    Box::new(Expr::Metric(MetricRef::Cost, ScopeLevel::Population)),
                    Box::new(Expr::Metric(MetricRef::Revenue, ScopeLevel::Population))
                ),
                &env
            )?,
            Decimal::new(65, 2)
        );
        let vec = vec![Decimal::from(10), Decimal::from(20), Decimal::from(30)];
        assert_eq!(eval(&Expr::Sum(vec.clone()), &env)?, Decimal::from(60));
        assert_eq!(eval(&Expr::Average(vec.clone()), &env)?, Decimal::from(20));
        assert_eq!(eval(&Expr::Count(3), &env)?, Decimal::from(3));
        assert_eq!(eval(&Expr::CountDistinct(2), &env)?, Decimal::from(2));
        assert_eq!(eval(&Expr::Min(vec.clone()), &env)?, Decimal::from(10));
        assert_eq!(eval(&Expr::Max(vec), &env)?, Decimal::from(30));

        assert_eq!(
            eval(
                &Expr::Percentage {
                    part: Box::new(Expr::Metric(MetricRef::Debt, ScopeLevel::TopN)),
                    whole: Box::new(Expr::Metric(MetricRef::Debt, ScopeLevel::Population)),
                },
                &env
            )?,
            Decimal::from(40)
        );
        assert_eq!(
            eval(
                &Expr::Ratio {
                    num: Box::new(Expr::Metric(MetricRef::Cost, ScopeLevel::Population)),
                    den: Box::new(Expr::Metric(MetricRef::Revenue, ScopeLevel::Population)),
                    per: Decimal::from(100),
                },
                &env
            )?,
            Decimal::from(65)
        );
        assert_eq!(
            eval(
                &Expr::AbsoluteChange {
                    current: Box::new(Expr::Metric(MetricRef::Revenue, ScopeLevel::Filtered)),
                    base: Box::new(Expr::Metric(MetricRef::Revenue, ScopeLevel::Population)),
                },
                &env
            )?,
            Decimal::from(200)
        );
        assert_eq!(
            eval(
                &Expr::RelativeChange {
                    current: Box::new(Expr::Metric(MetricRef::Revenue, ScopeLevel::Filtered)),
                    base: Box::new(Expr::Metric(MetricRef::Revenue, ScopeLevel::Population)),
                },
                &env
            )?,
            Decimal::from(20)
        );
        let cond = Expr::Conditional {
            predicate: Predicate {
                target: ValueTarget::ProjectedValue,
                op: CmpOp::Ge,
                value: Decimal::from(250),
            },
            candidate: Box::new(Expr::Metric(MetricRef::Debt, ScopeLevel::TopN)),
            then_expr: Box::new(Expr::Const(Decimal::ONE)),
            else_expr: Box::new(Expr::Const(Decimal::ZERO)),
        };
        assert_eq!(eval(&cond, &env)?, Decimal::ONE);

        let scen = Expr::DerivedMetric {
            name: "expected".into(),
            unit: MeasureUnit::Rubles,
            expr: Box::new(Expr::ScenarioProjection {
                base: Box::new(Expr::Metric(MetricRef::Debt, ScopeLevel::TopN)),
                factor: Decimal::new(40, 2),
                label: "40%".into(),
            }),
        };
        assert_eq!(eval(&scen, &env)?, Decimal::from(160));
        assert!(
            eval(
                &Expr::Div(
                    Box::new(Expr::Const(1.into())),
                    Box::new(Expr::Const(0.into()))
                ),
                &env
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn scenario_kopek_reconciliation_and_post_filter() -> Result<()> {
        let items = vec![
            ("a".into(), "Alpha".into(), Decimal::new(100001, 2)), // 1000.01
            ("b".into(), "Beta".into(), Decimal::new(80000, 2)),   // 800.00
        ];
        // Quarter repayment -> Alpha 250.0025 -> 250.00; Beta 200.00; with post_filter >= 250 -> only Alpha kept
        let res = apply_scenario(
            &items,
            Decimal::new(25, 2),
            Some(&Predicate {
                target: ValueTarget::ProjectedValue,
                op: CmpOp::Ge,
                value: Decimal::from(250),
            }),
        )?;
        assert_eq!(res.rows.len(), 1);
        assert_eq!(res.base_sum, Decimal::new(100001, 2));
        assert_eq!(res.projected_sum, Decimal::new(25000, 2));
        assert_eq!(res.projected_sum + res.remaining_sum, res.base_sum);
        Ok(())
    }
}

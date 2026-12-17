//! Local values and row references deliberately have no Serialize or Debug implementation.
use crate::{Operation, Request, Sort};
use anyhow::{Context, Result, ensure};
use rust_decimal::Decimal;

#[derive(Clone, Default)]
pub struct Goals {
    pub share: bool,
    pub conclusion: bool,
    pub count: bool,
    pub selected_sum: bool,
    pub total: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Rubles,
    Quantity,
    Count,
    Percent,
}

#[derive(Clone)]
pub struct Selection {
    pub unit: Unit,
    pub population: usize,
    pub total: Decimal,
    pub matched: usize,
    pub matched_sum: Decimal,
    pub shown_sum: Decimal,
    pub keys: Vec<String>,
}

impl Selection {
    pub fn share(&self) -> Option<Decimal> {
        self.shown_sum
            .checked_mul(Decimal::ONE_HUNDRED)?
            .checked_div(self.total)
    }
}

pub struct Ranked<T> {
    pub values: Vec<T>,
    pub selection: Selection,
}

// Each adapter emits one value per group, in stable business-key order.
pub fn rank<T>(
    q: &Request,
    unit: Unit,
    entries: impl IntoIterator<Item = (String, Decimal, T)>,
    default: Option<Sort>,
) -> Result<Ranked<T>> {
    let mut total = Decimal::ZERO;
    let mut matched_sum = Decimal::ZERO;
    let mut groups = Vec::new();
    let mut distinct = std::collections::BTreeSet::new();
    let scope = &q.semantic.selected;
    for (key, n, row) in entries {
        ensure!(distinct.insert(key.clone()), "duplicate group key");
        total = total.checked_add(n).context("aggregate overflow")?;
        if q.semantic.accepts(n) && (scope.is_empty() || scope.contains(&key)) {
            matched_sum = matched_sum.checked_add(n).context("subtotal overflow")?;
            groups.push((key, n, row));
        }
    }
    let matched = groups.len();
    if let Some(dir) = q.semantic.sort.or(default) {
        groups.sort_by(|a, b| {
            let ordering = if dir == Sort::Asc {
                a.1.cmp(&b.1)
            } else {
                b.1.cmp(&a.1)
            };
            if q.semantic.revenue_cohort {
                ordering.then_with(|| a.0.cmp(&b.0))
            } else {
                ordering
            }
        });
    }
    groups.truncate(q.limit.unwrap_or(matched));
    let mut shown_sum = Decimal::ZERO;
    let mut keys = Vec::new();
    let mut values = Vec::new();
    for (key, n, row) in groups {
        shown_sum = shown_sum.checked_add(n).context("selection overflow")?;
        keys.push(key);
        values.push(row);
    }
    Ok(Ranked {
        values,
        selection: Selection {
            unit,
            population: distinct.len(),
            total,
            matched,
            matched_sum,
            shown_sum,
            keys,
        },
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Obligation {
    Metric,
    Period,
    Group,
    Having,
    Sort,
    Limit,
    Count,
    SelectedSum,
    Total,
    Share,
    Fields,
    Explanation,
    Recommendation,
    Risk,
    Reference,
    Cost,
    Comparison,
    DerivedRatio,
    Scenario,
    Counterfactual,
    PostFilter,
    BaselineComparison,
}

pub struct Step {
    pub op: Operation,
    pub required: Vec<Obligation>,
}

impl Step {
    pub fn new(q: &Request, op: Operation) -> Self {
        use Obligation::*;
        let ir = &q.semantic;
        let mut required = vec![Metric];
        for (needed, item) in [
            (
                !q.periods_for(op).is_empty() || matches!(op, Operation::Stock | Operation::Debt),
                Period,
            ),
            (ir.group != crate::Group::Detail, Group),
            (ir.filtered(), Having),
            (ir.sort.is_some() || q.limit.is_some(), Sort),
            (q.limit.is_some(), Limit),
            (ir.goals.count || q.is_count(op), Count),
            (ir.goals.selected_sum, SelectedSum),
            (ir.goals.total, Total),
            (ir.goals.share, Share),
            (ir.phone || ir.email, Fields),
            (
                ir.goals.conclusion
                    || ir.explain
                        && (!q.ops.contains(&Operation::Margin) || op == Operation::Margin),
                Explanation,
            ),
            (ir.recommend, Recommendation),
            (
                ir.wants_risks && ir.group != crate::Group::ItemWarehouse,
                Risk,
            ),
            (!ir.selected.is_empty(), Reference),
            (ir.cost && op == Operation::Profit, Cost),
            (q.periods_for(op).len() > 1, Comparison),
            (
                ir.unit_ratio.is_some()
                    && matches!(
                        op,
                        Operation::Profit | Operation::Revenue | Operation::Margin
                    ),
                DerivedRatio,
            ),
            (
                matches!(
                    ir.scenario.as_ref().map(|s| &s.kind),
                    Some(crate::ScenarioKind::DebtRepayment { .. })
                ) && op == Operation::Debt,
                Scenario,
            ),
            (
                matches!(
                    ir.scenario.as_ref().map(|s| &s.kind),
                    Some(
                        crate::ScenarioKind::MarginCounterfactual { .. }
                            | crate::ScenarioKind::RateScenario { .. }
                    )
                ) && matches!(
                    op,
                    Operation::Profit | Operation::Margin | Operation::Revenue
                ),
                Counterfactual,
            ),
            (
                ir.post_filter.is_some() && op == Operation::Debt,
                PostFilter,
            ),
            (ir.compare_baseline, BaselineComparison),
        ] {
            if needed {
                required.push(item)
            }
        }
        Self { op, required }
    }
}

pub struct Branch {
    pub request: Request,
    pub steps: Vec<Step>,
    pub permit: crate::SafeIntent,
}

impl Branch {
    pub fn authorize(q: Request, reference: crate::RequestScopedRef) -> Result<Self> {
        ensure!(
            !q.semantic.blocked
                && !q.missing_entity
                && q.limit.unwrap_or(1) <= 999
                && q.periods.len() <= 12,
            "invalid scope"
        );
        let permit = crate::SafeIntent::try_from_request(&q, reference)?;
        let steps = q.ops.iter().map(|&op| Step::new(&q, op)).collect();
        Ok(Self {
            request: q,
            steps,
            permit,
        })
    }

    pub async fn run(&self, db: &sqlx::SqlitePool, op: Operation) -> Result<crate::LocalFact> {
        crate::execute(db, &self.request, &self.permit, op).await
    }
}

// Reject ambiguous dimension joins instead of multiplying movements or document lines.
pub async fn check_keys(db: &sqlx::SqlitePool, branches: &[Branch]) -> Result<bool> {
    use Operation::*;
    let mut keys = std::collections::BTreeSet::new();
    for step in branches.iter().flat_map(|b| &b.steps) {
        match step.op {
            Orders | Largest | Debt | Reconciliation | Reminder | Messages | Profit | Margin
            | Markup | Sales | Shortage => {
                keys.extend(["Catalog_Контрагенты", "Document_ЗаказКлиента"]);
            }
            _ => {}
        }
        if matches!(step.op, Stock | Shortage | Profit | Margin | Markup | Sales) {
            keys.extend(["Catalog_Номенклатура", "Catalog_Склады"]);
        }
        if matches!(
            step.op,
            Debt | Profit | Margin | Revenue | Average | Trend | Markup | Sales
        ) {
            keys.insert("Document_РеализацияТоваровУслуг");
        }
    }
    for table in keys {
        let sql = format!(
            "SELECT 1 FROM {table} GROUP BY Ref_Key HAVING Ref_Key IS NULL OR count(*)>1 LIMIT 1"
        );
        if sqlx::query(&sql).fetch_optional(db).await?.is_some() {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn denominator_and_cardinality_precede_having_and_limit() -> Result<()> {
        let q = crate::parse(
            "Топ-2 должников с долгом больше 10".into(),
            "2031-01-01".parse()?,
        );
        let rows = [10, 20, 20, 30]
            .into_iter()
            .enumerate()
            .map(|(i, n)| (i.to_string(), Decimal::from(n), i));
        let r = rank(&q, Unit::Rubles, rows, Some(Sort::Desc))?;
        assert_eq!(r.values, [3, 1]);
        assert_eq!(r.selection.matched, 3);
        assert_eq!(r.selection.matched_sum, Decimal::from(70));
        assert_eq!(r.selection.share(), Some(Decimal::new(625, 1)));
        assert!(
            rank(
                &q,
                Unit::Rubles,
                [
                    ("a".into(), Decimal::ONE, ()),
                    ("a".into(), Decimal::ONE, ())
                ],
                None
            )
            .is_err()
        );
        Ok(())
    }
}

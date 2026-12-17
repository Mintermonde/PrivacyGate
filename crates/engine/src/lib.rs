#![forbid(unsafe_code)]
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::fmt;
mod dates;
pub mod dialogue;
pub mod expr;
mod intake;
pub mod lab;
pub mod plan;
mod semantic;
pub use intake::{parse, prohibited};
pub use semantic::{
    Aggregate, CounterfactualTarget, Group, MetricFilter, MetricTarget, ScenarioKind, ScenarioSpec,
    Semantics, Sort, UnitRatioSpec,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColumnUnit {
    Text,
    Rubles,
    Percent,
    PercentPoints,
    Count,
    Quantity,
    Date,
}
mod accounting;
mod customers;
mod entities;
mod privacy;
mod text;
pub use entities::resolve;
pub use privacy::{
    ApprovedAggregate, DisclosureGuard, DisclosureMeta, DisclosureRisk, RawCorporateData,
    RawUserQuery, RequestScopedRef, SafeIntent, ScopeFingerprint, Sensitive, aggregate_disclosure,
};
use sqlx::SqlitePool;

pub async fn execute(
    db: &SqlitePool,
    q: &Request,
    intent: &SafeIntent,
    op: Operation,
) -> anyhow::Result<LocalFact> {
    use Operation::*;
    anyhow::ensure!(
        intent.ops().contains(&op) && q.ops.contains(&op) && q.clarify.is_none(),
        "unapproved operation"
    );
    match op {
        Revenue | Profit | Margin | Markup | Average | Trend | Stock | Shortage | Sales
        | Payroll => accounting::run(db, q, op).await,
        Orders | Largest | Debt | Reconciliation | Reminder | Contacts | Birthdays | Duplicates => {
            customers::run(db, q, op).await
        }
        Messages | Invoice => text::run(db, q, op).await,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Operation {
    Revenue,
    Profit,
    Margin,
    Markup,
    Average,
    Trend,
    Orders,
    Largest,
    Stock,
    Shortage,
    Sales,
    Debt,
    Reconciliation,
    Reminder,
    Payroll,
    Contacts,
    Birthdays,
    Duplicates,
    Messages,
    Invoice,
}

#[derive(Clone)]
pub struct Request {
    pub semantic: Semantics,
    pub text: String, // normalized lowercase
    pub raw: RawUserQuery,
    pub ops: Vec<Operation>,
    pub categories: Vec<String>,
    pub today: NaiveDate,
    pub periods: Vec<(String, String)>, // inclusive YYYY-MM-DD; empty = all
    pub op_periods: Vec<(Operation, Vec<(String, String)>)>,
    pub op_counts: Vec<Operation>,
    pub unsupported: Vec<String>,
    pub org: Option<String>,
    pub customer: Option<String>,
    pub employee: Option<String>,
    pub warehouse: Option<String>,
    pub product: Option<String>,
    pub group: Option<String>,
    pub order: Option<String>, // Number, other entities use Ref_Key
    pub limit: Option<usize>,
    pub count: bool,
    pub clarify: Option<String>,
    pub missing_entity: bool,
}

#[derive(Default, Clone)]
pub struct LocalFact {
    pub selection: Option<plan::Selection>,
    pub matched: Option<usize>,
    pub incomplete: bool,
    pub answer: String,
    pub metric: Option<usize>,
    pub reminder: Option<String>,
    pub columns: Vec<String>,
    pub column_units: Vec<ColumnUnit>,
    pub detail_columns: Vec<usize>,
    pub rows: Vec<Vec<String>>,
    pub sources: Vec<String>,
    pub warnings: Vec<String>,
    pub clarify: bool,
    pub disclosure: DisclosureMeta,
    pub item_rows: Vec<(String, String, rust_decimal::Decimal)>,
    pub derived_values: std::collections::BTreeMap<String, String>,
}

impl fmt::Debug for LocalFact {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalFact")
            .field("columns", &self.columns)
            .field("row_count", &self.rows.len())
            .field("sources", &self.sources)
            .field("clarify", &self.clarify)
            .field("disclosure", &self.disclosure)
            .finish()
    }
}

impl LocalFact {
    pub fn table(columns: &[&str], sources: &[&str]) -> Self {
        Self {
            columns: columns.iter().map(|s| s.to_string()).collect(),
            sources: sources.iter().map(|s| s.to_string()).collect(),
            ..Self::default()
        }
    }

    pub fn clarify(message: impl Into<String>) -> Self {
        Self {
            answer: message.into(),
            clarify: true,
            ..Self::default()
        }
    }
}

impl Request {
    pub fn periods_for(&self, op: Operation) -> &[(String, String)] {
        self.op_periods
            .iter()
            .find(|(o, _)| *o == op)
            .map_or(self.periods.as_slice(), |(_, p)| p.as_slice())
    }

    pub fn range(&self) -> (&str, &str) {
        self.periods
            .first()
            .map_or(("0001-01-01", "9999-12-31"), |(a, b)| (a, b))
    }

    pub fn range_for(&self, op: Operation) -> (&str, &str) {
        self.periods_for(op)
            .first()
            .map_or(("0001-01-01", "9999-12-31"), |(a, b)| (a, b))
    }

    pub fn is_count(&self, op: Operation) -> bool {
        self.op_counts.contains(&op) || (self.op_counts.is_empty() && self.count)
    }
}

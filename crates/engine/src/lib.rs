#![forbid(unsafe_code)]
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
mod dates;
mod intake;
pub use intake::{parse, prohibited};
mod accounting;
mod customers;
mod entities;
mod text;
pub use entities::resolve;
use sqlx::SqlitePool;

pub async fn execute(db: &SqlitePool, q: &Request, op: Operation) -> anyhow::Result<LocalFact> {
    use Operation::*;
    anyhow::ensure!(
        q.ops.contains(&op) && q.clarify.is_none(),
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

pub struct Sensitive<T>(pub T);
pub type RawUserQuery = Sensitive<String>;

pub struct Request {
    pub text: String, // normalized lowercase
    pub raw: RawUserQuery,
    pub ops: Vec<Operation>,
    pub categories: Vec<String>,
    pub today: NaiveDate,
    pub periods: Vec<(String, String)>, // inclusive YYYY-MM-DD; empty = all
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
}

#[derive(Default)]
pub struct LocalFact {
    pub answer: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub sources: Vec<String>,
    pub warnings: Vec<String>,
    pub clarify: bool,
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
    pub fn range(&self) -> (&str, &str) {
        self.periods
            .first()
            .map_or(("0001-01-01", "9999-12-31"), |(a, b)| (a, b))
    }
}

use engine::{RequestScopedRef, SafeIntent, execute, parse, resolve};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let db = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(".private/uchebnye-dannye/company.sqlite")
                .read_only(true)
                .pragma("query_only", "ON")
                .pragma("trusted_schema", "OFF"),
        )
        .await?;
    for line in include_str!("../../../scripts/rc6-cases.txt").lines() {
        let (tag, s) = line.split_once('|').unwrap();
        let mut q = parse(s.to_owned(), "2026-12-01".parse()?);
        let g = match q.semantic.group {
            engine::Group::Customer => "customer",
            engine::Group::Period => "period",
            engine::Group::ItemWarehouse => "stock",
            _ => "other",
        };
        println!(
            "{tag} {:?} counts={:?} group={g} months={} limit={:?} asc={} filtered={} accepts501={} clarify={} unsupported={} blocked={}",
            q.ops,
            q.op_counts,
            q.periods.len(),
            q.limit,
            q.semantic.ascending(),
            q.semantic.filtered(),
            q.semantic.accepts(501.into()),
            q.clarify.is_some(),
            q.unsupported.len(),
            q.semantic.blocked
        );
        if q.clarify.is_none() && !q.ops.is_empty() && !q.semantic.blocked {
            resolve(&db, &mut q).await?;
            if let Ok(intent) = SafeIntent::try_from_request(&q, RequestScopedRef::from_nonce(42)) {
                for &op in intent.ops() {
                    let f = execute(&db, &q, &intent, op).await?;
                    println!(
                        "local {tag} {op:?} rows={} cols={}",
                        f.rows.len(),
                        f.columns.len()
                    );
                }
            }
        }
    }
    Ok(())
}

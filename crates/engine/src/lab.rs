//! Typed reads for the isolated synthetic laboratory.
use crate::accounting::active;
use anyhow::{Result, ensure};
use rust_decimal::Decimal;
use sqlx::SqlitePool;
use std::collections::BTreeMap;

const SALES: &str = "Document_РеализацияТоваровУслуг";
const ORDERS: &str = "Document_ЗаказКлиента";
const CLIENTS: &str = "Catalog_Контрагенты";
const PAY: &str = "Document_ПоступлениеДенежныхСредств";
const ITEMS: &str = "Catalog_Номенклатура";

pub async fn revenue(db: &SqlitePool, month: &str) -> Result<Decimal> {
    let rows = sqlx::query_scalar::<_, String>(&format!(
        "SELECT CAST(r.СуммаДокумента AS TEXT) FROM {SALES} r WHERE substr(r.Date,1,7)=? {}",
        active(db, SALES, "r").await?
    ))
    .bind(month)
    .fetch_all(db)
    .await?;
    ensure!(!rows.is_empty(), "no sales");
    rows.iter()
        .map(|n| Decimal::from_str_exact(n))
        .sum::<Result<Decimal, _>>()
        .map_err(Into::into)
}

pub async fn lines(db: &SqlitePool, month: &str) -> Result<(Decimal, Decimal)> {
    let rows = sqlx::query_as::<_, (String, String, String)>(&format!(
        "SELECT CAST(l.Сумма AS TEXT), CAST(l.Количество AS TEXT), CAST(i.ЦенаЗакупки AS TEXT)
         FROM {SALES} r JOIN {ORDERS} o ON o.Ref_Key=r.ЗаказКлиента_Key
         JOIN Document_ЗаказКлиента_Товары l ON l.Ref_Key=o.Ref_Key
         JOIN {ITEMS} i ON i.Ref_Key=l.Номенклатура_Key
         WHERE substr(r.Date,1,7)=? {} {} {}",
        active(db, SALES, "r").await?,
        active(db, ORDERS, "o").await?,
        active(db, ITEMS, "i").await?
    ))
    .bind(month)
    .fetch_all(db)
    .await?;
    ensure!(!rows.is_empty(), "no linked rows");
    let (mut value, mut cost) = (Decimal::ZERO, Decimal::ZERO);
    for (sum, qty, price) in rows {
        value += Decimal::from_str_exact(&sum)?;
        cost += Decimal::from_str_exact(&qty)? * Decimal::from_str_exact(&price)?;
    }
    Ok((value, cost))
}

pub type Totals = BTreeMap<String, (String, Decimal)>;
pub async fn totals(db: &SqlitePool, month: &str, as_of: Option<&str>) -> Result<Totals> {
    let docs = if as_of.is_some() {
        format!("SELECT Контрагент_Key, Date, 0 pay, CAST(СуммаДокумента AS TEXT) amt FROM {SALES} r WHERE 1=1 {}
                 UNION ALL SELECT Контрагент_Key, Date, 1, CAST(СуммаДокумента AS TEXT) FROM {PAY} p WHERE 1=1 {}",
                 active(db,SALES,"r").await?,active(db,PAY,"p").await?)
    } else {
        format!(
            "SELECT Контрагент_Key, Date, 0 pay, CAST(СуммаДокумента AS TEXT) amt FROM {ORDERS} o WHERE 1=1 {}",
            active(db, ORDERS, "o").await?
        )
    };
    let period = if as_of.is_some() {
        "substr(d.Date,1,10)<=?"
    } else {
        "substr(d.Date,1,7)=?"
    };
    let rows = sqlx::query_as::<_, (String, String, bool, String)>(&format!(
        "WITH docs AS ({docs}) SELECT c.Ref_Key,c.Description,d.pay,d.amt
         FROM docs d JOIN {CLIENTS} c ON c.Ref_Key=d.Контрагент_Key WHERE {period} {}",
        active(db, CLIENTS, "c").await?
    ))
    .bind(as_of.unwrap_or(month))
    .fetch_all(db)
    .await?;
    let mut result = Totals::new();
    for (id, name, pay, amount) in rows {
        let value = Decimal::from_str_exact(&amount)?;
        result.entry(id).or_insert((name, Decimal::ZERO)).1 += if pay { -value } else { value };
    }
    Ok(result)
}

use crate::{ColumnUnit, LocalFact, Operation, Request};
use anyhow::{Context, Result};
use chrono::{Datelike, Days, NaiveDate};
use rust_decimal::Decimal;
use sqlx::{Row, SqlitePool};
use std::collections::BTreeMap;

const CUSTOMERS: &str = "Catalog_Контрагенты";
const ORDERS: &str = "Document_ЗаказКлиента";
const SALES: &str = "Document_РеализацияТоваровУслуг";
const RECEIPTS: &str = "Document_ПоступлениеДенежныхСредств";

pub async fn run(db: &SqlitePool, q: &Request, op: Operation) -> Result<LocalFact> {
    use Operation::*;
    if op == Debt && q.semantic.customer_orders_debt_join {
        return customer_orders_and_debt(db, q).await;
    }
    match op {
        Orders | Largest => orders(db, q, op == Largest).await,
        Debt | Reconciliation | Reminder => ledger(db, q, op).await,
        Contacts | Birthdays => directory(db, q, op == Birthdays).await,
        Duplicates => duplicates(db, q).await,
        _ => anyhow::bail!("Неизвестная операция с контрагентами"),
    }
}

async fn customer_orders_and_debt(db: &SqlitePool, q: &Request) -> Result<LocalFact> {
    use crate::MetricTarget::*;
    let (ord_from, ord_to) = q.range_for(Operation::Orders);
    let (_, debt_to) = q.range_for(Operation::Debt);
    let debt_as_of = if debt_to == "9999-12-31" {
        q.today.to_string()
    } else {
        debt_to.to_owned()
    };
    let active_o = crate::accounting::active(db, ORDERS, "o").await?;
    let active_r = crate::accounting::active(db, SALES, "r").await?;
    let active_p = crate::accounting::active(db, RECEIPTS, "p").await?;
    let active_c = crate::accounting::active(db, CUSTOMERS, "c").await?;

    let order_rows = sqlx::query(&format!(
        "SELECT CAST(o.Контрагент_Key AS TEXT) id, COUNT(*) cnt, COALESCE(SUM(CAST(o.СуммаДокумента AS REAL)), 0),
                GROUP_CONCAT(CAST(o.СуммаДокумента AS TEXT), '|') amounts
         FROM {ORDERS} o
         WHERE substr(o.Date,1,10) BETWEEN ?1 AND ?2
           AND (?3 IS NULL OR o.Организация_Key=?3) {active_o}
         GROUP BY o.Контрагент_Key"
    ))
    .bind(ord_from)
    .bind(ord_to)
    .bind(&q.org)
    .fetch_all(db)
    .await?;

    let mut ord_map: BTreeMap<String, (usize, Decimal)> = BTreeMap::new();
    for r in order_rows {
        let id: String = r.try_get("id")?;
        let cnt: i64 = r.try_get("cnt")?;
        let amounts_raw: String = r.try_get("amounts")?;
        let mut sum = Decimal::ZERO;
        for part in amounts_raw.split('|').filter(|p| !p.is_empty()) {
            add(&mut sum, part.parse::<Decimal>()?)?;
        }
        ord_map.insert(id, (cnt as usize, sum));
    }

    let ledger_rows = sqlx::query(&format!(
        "WITH docs AS (
            SELECT Контрагент_Key, Организация_Key, 0 AS is_pay, CAST(СуммаДокумента AS TEXT) amt, Date
            FROM {SALES} r WHERE 1=1 {active_r}
            UNION ALL
            SELECT Контрагент_Key, Организация_Key, 1 AS is_pay, CAST(СуммаДокумента AS TEXT) amt, Date
            FROM {RECEIPTS} p WHERE 1=1 {active_p}
        )
        SELECT CAST(c.Ref_Key AS TEXT) id, c.Description name, d.is_pay, d.amt
        FROM docs d JOIN {CUSTOMERS} c ON c.Ref_Key=d.Контрагент_Key
        WHERE substr(d.Date,1,10)<=?1 AND (?2 IS NULL OR d.Организация_Key=?2)
          AND c.ТипКонтрагента LIKE ?3 {active_c}"
    ))
    .bind(&debt_as_of)
    .bind(&q.org)
    .bind(customer_kind(q))
    .fetch_all(db)
    .await?;

    let mut debt_map: BTreeMap<String, (String, Decimal)> = BTreeMap::new();
    for r in ledger_rows {
        let id: String = r.try_get("id")?;
        let name: String = r.try_get("name")?;
        let is_pay: bool = r.try_get("is_pay")?;
        let amt = Decimal::from_str_exact(r.try_get("amt")?)?;
        let entry = debt_map.entry(id).or_insert((name, Decimal::ZERO));
        add(&mut entry.1, if is_pay { -amt } else { amt })?;
    }

    let cust_names: BTreeMap<String, String> = sqlx::query_as::<_, (String, String)>(&format!(
        "SELECT CAST(Ref_Key AS TEXT), Description FROM {CUSTOMERS} c WHERE ТипКонтрагента LIKE ?1 {active_c}"
    ))
    .bind(customer_kind(q))
    .fetch_all(db)
    .await?
    .into_iter()
    .collect();

    let mut joined = Vec::new();
    for (id, name) in cust_names {
        let (ord_cnt, ord_sum) = ord_map.get(&id).copied().unwrap_or((0, Decimal::ZERO));
        let debt_net = debt_map.get(&id).map_or(Decimal::ZERO, |x| x.1);
        let ok = q.semantic.metric_filters.iter().all(|mf| match mf.target {
            OrdersSum => mf.pred.eval(ord_sum),
            OrdersCount => mf.pred.eval(Decimal::from(ord_cnt)),
            Debt => mf.pred.eval(debt_net),
            _ => true,
        });
        if !ok {
            continue;
        }
        let ratio_pct = if ord_sum > Decimal::ZERO {
            crate::expr::round2((debt_net * Decimal::ONE_HUNDRED) / ord_sum)
        } else {
            Decimal::ZERO
        };
        joined.push((
            id,
            debt_net,
            vec![
                name,
                ord_cnt.to_string(),
                format!("{ord_sum:.2}"),
                format!("{debt_net:.2}"),
                format!("{ratio_pct:.2}"),
            ],
        ));
    }

    let ranked = crate::plan::rank(
        q,
        crate::plan::Unit::Rubles,
        joined,
        Some(crate::Sort::Desc),
    )?;
    let mut fact = LocalFact::table(
        &[
            "Контрагент",
            "Заказов",
            "Сумма заказов, ₽",
            "Текущий долг, ₽",
            "Долг к заказам, %",
        ],
        &[ORDERS, SALES, RECEIPTS, CUSTOMERS],
    );
    fact.column_units = vec![
        ColumnUnit::Text,
        ColumnUnit::Count,
        ColumnUnit::Rubles,
        ColumnUnit::Rubles,
        ColumnUnit::Percent,
    ];
    fact.metric = Some(3);
    fact.matched = Some(ranked.selection.matched);
    let shown_count = ranked.values.len();
    let shown_sum = ranked.selection.shown_sum;
    let total_matched = ranked.selection.matched;
    let matched_sum = ranked.selection.matched_sum;
    fact.rows = ranked.values;
    fact.selection = Some(ranked.selection);
    fact.disclosure = crate::DisclosureMeta {
        is_aggregate: true,
        min_group_size: total_matched,
        max_contributor_share: None,
        has_narrow_filter: q.org.is_some() || !q.semantic.metric_filters.is_empty(),
        has_pii_scope: q.customer.is_some(),
        scope_key: Some(crate::ScopeFingerprint::new(Operation::Debt, q)),
    };
    fact.answer = if total_matched == 0 {
        "По заданному сочетанию фильтров по заказам и задолженности контрагенты не найдены.".into()
    } else {
        format!(
            "Найдено контрагентов по независимым фильтрам: {total_matched} (показано: {shown_count}). Совокупный долг отобранных: {matched_sum:.2} ₽ (по показанным: {shown_sum:.2} ₽)."
        )
    };
    Ok(fact)
}

fn contains(q: &Request, words: &[&str]) -> bool {
    words.iter().any(|w| q.text.contains(w))
}

fn customer_kind(q: &Request) -> &'static str {
    if contains(
        q,
        &["юридич", "юрлиц", "юр лиц", "юр.лиц", "юр. лиц", "фирм"],
    ) || contains(
        q,
        &[
            "среди компаний",
            "заказы компаний",
            "заказ компании",
            "для компаний",
        ],
    ) || (q.text.contains("организац") && contains(q, &["покупател", "клиент"]))
        || (q.org.is_none()
            && contains(
                q,
                &[
                    "заказ организац",
                    "от организац",
                    "у организац",
                    "среди организац",
                ],
            ))
    {
        "Ю%"
    } else if contains(q, &["физлиц", "физич", "физ лиц", "частн"]) {
        "Ф%"
    } else {
        "%"
    }
}

fn count_period(q: &Request, op: Operation) -> Option<String> {
    let (from, to) = q.periods_for(op).first()?;
    Some(crate::accounting::period_label(q, op, from, to))
}

fn count(fact: &mut LocalFact, op: Operation, q: &Request, label: &str, n: usize) {
    fact.columns = vec![label.into()];
    fact.rows = vec![vec![n.to_string()]];
    fact.answer = format!("{label}: {n}.");
    if let Some(period) = count_period(q, op) {
        fact.answer = format!("Период {period} · {}", fact.answer);
        if !q.op_periods.is_empty() || q.semantic.group == crate::Group::Period {
            fact.columns.insert(0, "Период".into());
            fact.rows[0].insert(0, period);
        }
    }
    fact.disclosure = crate::DisclosureMeta {
        is_aggregate: true,
        min_group_size: n,
        max_contributor_share: None,
        has_narrow_filter: q.org.is_some()
            || q.customer.is_some()
            || q.employee.is_some()
            || q.order.is_some(),
        has_pii_scope: q.customer.is_some() || q.employee.is_some() || q.order.is_some(),
        scope_key: Some(crate::ScopeFingerprint::new(op, q)),
    };
}

fn add(sum: &mut Decimal, amount: Decimal) -> Result<()> {
    *sum = sum.checked_add(amount).context("Переполнение суммы")?;
    Ok(())
}

async fn customer_totals(db: &SqlitePool, q: &Request) -> Result<LocalFact> {
    use crate::Aggregate::*;
    let ir = &q.semantic;
    let (a, b) = q.range_for(Operation::Orders);
    let data=sqlx::query("SELECT c.Ref_Key id, c.Description name,
        coalesce(nullif(trim(c.Телефон),''),'нет данных') phone,
        coalesce(nullif(trim(c.ЭлектроннаяПочта),''),'нет данных') email,
        cast(o.СуммаДокумента as text) amount
        FROM Document_ЗаказКлиента o JOIN Catalog_Контрагенты c ON c.Ref_Key=o.Контрагент_Key
        WHERE lower(cast(o.Posted as text)) IN ('1','true')
          AND lower(cast(o.DeletionMark as text)) IN ('0','false')
          AND lower(cast(c.DeletionMark as text)) IN ('0','false')
          AND substr(o.Date,1,10) BETWEEN ?1 AND ?2 AND (?3 IS NULL OR o.Организация_Key=?3)
          AND (?4 IS NULL OR c.Ref_Key=?4) AND (?5 IS NULL OR o.Number=?5) AND c.ТипКонтрагента LIKE ?6
        ORDER BY c.Ref_Key")
        .bind(a).bind(b).bind(&q.org).bind(&q.customer).bind(&q.order).bind(customer_kind(q)).fetch_all(db).await?;
    let mut fact = LocalFact::table(&["Клиент (ФИО / наименование)"], &[ORDERS, CUSTOMERS]);
    fact.disclosure.has_pii_scope = true;
    if ir.phone {
        fact.columns.push("Телефон".into());
    }
    if ir.email {
        fact.columns.push("Электронная почта".into());
    }
    fact.metric = Some(fact.columns.len());
    fact.columns.push(
        match ir.aggregate {
            Sum => "Сумма заказов, ₽",
            Count => "Заказов",
            Average => "Средняя сумма заказа, ₽",
            Min => "Минимальный заказ, ₽",
            Max => "Максимальный заказ, ₽",
        }
        .into(),
    );
    let mut groups = BTreeMap::new();
    for r in data {
        let value = Decimal::from_str_exact(r.try_get("amount")?)?;
        let id: String = r.try_get("id")?;
        let (row, v, n) = groups
            .entry(id)
            .or_insert((Vec::<String>::new(), Decimal::ZERO, 0u64));
        if *n == 0 {
            row.push(r.try_get("name")?);
            if ir.phone {
                row.push(r.try_get("phone")?);
            }
            if ir.email {
                row.push(r.try_get("email")?);
            }
        }
        match ir.aggregate {
            Min if *n > 0 => *v = (*v).min(value),
            Max if *n > 0 => *v = (*v).max(value),
            Count => add(v, Decimal::ONE)?,
            _ => add(v, value)?,
        }
        *n += 1;
    }
    let mut ranking = Vec::new();
    for (id, (mut row, mut value, n)) in groups {
        if ir.aggregate == Average {
            value /= Decimal::from(n);
        }
        row.push(if ir.aggregate == Count {
            n.to_string()
        } else {
            format!("{value:.2}")
        });
        ranking.push((id, value, row));
    }
    let ranked = crate::plan::rank(
        q,
        if ir.aggregate == Count {
            crate::plan::Unit::Count
        } else {
            crate::plan::Unit::Rubles
        },
        ranking,
        Some(crate::Sort::Desc),
    )?;
    let n = ranked.selection.matched;
    fact.matched = Some(n);
    fact.rows = ranked.values;
    fact.selection = Some(ranked.selection);
    fact.answer = format!(
        "Клиентов с проведёнными заказами: {n}. Показано: {}. {}",
        fact.rows.len(),
        count_period(q, Operation::Orders).unwrap_or_default()
    );
    Ok(fact)
}

async fn orders(db: &SqlitePool, q: &Request, largest: bool) -> Result<LocalFact> {
    if q.semantic.group == crate::Group::Customer {
        return customer_totals(db, q).await;
    }
    let op = if largest {
        Operation::Largest
    } else {
        Operation::Orders
    };
    let (from, to) = q.range_for(op);
    let sql = "
        SELECT o.Number, substr(o.Date,1,10) AS day, c.Description, coalesce(o.Статус,'') AS status,
               cast(o.СуммаДокумента AS TEXT) AS amount,
               coalesce(c.КонтактноеЛицо,'') AS contact, coalesce(c.Телефон,'') AS phone
        FROM Document_ЗаказКлиента o JOIN Catalog_Контрагенты c ON c.Ref_Key=o.Контрагент_Key
        WHERE lower(cast(o.Posted AS TEXT)) IN ('1','true')
          AND lower(cast(o.DeletionMark AS TEXT)) IN ('0','false')
          AND lower(cast(c.DeletionMark AS TEXT)) IN ('0','false')
          AND substr(o.Date,1,10) BETWEEN ?1 AND ?2
          AND (?3 IS NULL OR o.Организация_Key=?3) AND (?4 IS NULL OR c.Ref_Key=?4)
          AND (?5 IS NULL OR o.Number=?5) AND c.ТипКонтрагента LIKE ?6
        ORDER BY o.Date DESC, o.Number";
    if !largest && q.is_count(op) && q.periods_for(op).len() > 1 {
        let mut f = LocalFact::table(
            &["Период", "Проведено заказов", "Изменение (заказы)"],
            &[ORDERS, CUSTOMERS],
        );
        let mut previous = None;
        let mut matched = 0;
        for (start, end) in q.periods_for(op) {
            let n: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM ({sql})"))
                .bind(start)
                .bind(end)
                .bind(&q.org)
                .bind(&q.customer)
                .bind(&q.order)
                .bind(customer_kind(q))
                .fetch_one(db)
                .await?;
            matched += n as usize;
            let diff = previous.replace(Decimal::from(n)).map_or_else(
                || "—".into(),
                |before| crate::accounting::change(before, n.into()),
            );
            f.rows.push(vec![
                crate::accounting::period_label(q, op, start, end),
                n.to_string(),
                diff,
            ]);
        }
        f.matched = Some(matched);
        f.metric = Some(1);
        f.answer = format!("Проведено заказов за выбранные периоды: {matched}.");
        return Ok(f);
    }
    let rows = sqlx::query(sql)
        .bind(from)
        .bind(to)
        .bind(&q.org)
        .bind(&q.customer)
        .bind(&q.order)
        .bind(customer_kind(q))
        .fetch_all(db)
        .await?;
    let mut fact = LocalFact::table(
        &["Заказ", "Дата", "Контрагент", "Статус", "Сумма"],
        &[ORDERS, CUSTOMERS],
    );
    fact.disclosure.has_pii_scope = true;
    if q.is_count(Operation::Orders) && !largest {
        fact.matched = Some(rows.len());
        count(
            &mut fact,
            Operation::Orders,
            q,
            "Проведено заказов",
            rows.len(),
        );
        return Ok(fact);
    }
    if rows.is_empty() {
        fact.answer = "Проведённых заказов не найдено.".into();
        return Ok(fact);
    }
    let contacts = largest || contains(q, &["телефон", "контакт", "позвон"]);
    if contacts {
        fact.columns
            .extend(["Контактное лицо".into(), "Телефон".into()]);
    }
    let mut total = Decimal::ZERO;
    let mut orders = Vec::new();
    for r in rows {
        let amount = Decimal::from_str_exact(r.try_get("amount")?)?;
        add(&mut total, amount)?;
        let mut row = vec![
            r.try_get("Number")?,
            r.try_get("day")?,
            r.try_get("Description")?,
            r.try_get("status")?,
            format!("{amount:.2}"),
        ];
        if contacts {
            row.push(r.try_get("contact")?);
            row.push(r.try_get("phone")?);
        }
        orders.push((amount, row));
    }
    if q.semantic.ascending() {
        orders.sort_by_key(|r| r.0);
    } else if largest || q.semantic.sort.is_some() {
        orders.sort_by_key(|r| std::cmp::Reverse(r.0));
    }
    let n = orders.len();
    let limit = q.limit.unwrap_or(if largest { 1 } else { n }).max(1);
    fact.rows = orders.into_iter().take(limit).map(|(_, r)| r).collect();
    let first = &fact.rows[0];
    fact.answer = if largest || q.order.is_some() {
        format!(
            "Заказ №{} от {}, {}: {} ₽, {}.",
            first[0], first[1], first[2], first[4], first[3]
        )
    } else {
        let who = if q.customer.is_some() {
            format!("{}: ", first[2])
        } else {
            String::new()
        };
        format!("{who}Проведено заказов: {n}, общая сумма: {total:.2} ₽.")
    };
    if contacts && fact.rows.len() == 1 {
        fact.answer.push_str(&format!(
            " Контактное лицо: {}; телефон: {}.",
            first[5], first[6]
        ));
    }
    if let Some(number) = &q.order {
        let lines = sqlx::query(
            "
            SELECT p.Description,cast(l.Количество AS TEXT) AS qty,cast(l.Цена AS TEXT) AS price,
                   cast(l.Сумма AS TEXT) AS amount
            FROM Document_ЗаказКлиента o
            JOIN Document_ЗаказКлиента_Товары l ON l.Ref_Key=o.Ref_Key
            JOIN Catalog_Номенклатура p ON p.Ref_Key=l.Номенклатура_Key
            WHERE o.Number=?1 AND (?2 IS NULL OR o.Организация_Key=?2)
              AND (?3 IS NULL OR o.Контрагент_Key=?3)
              AND lower(cast(o.Posted AS TEXT)) IN ('1','true')
              AND lower(cast(o.DeletionMark AS TEXT)) IN ('0','false')
              AND lower(cast(p.DeletionMark AS TEXT)) IN ('0','false')
            ORDER BY cast(l.LineNumber AS INTEGER)",
        )
        .bind(number)
        .bind(&q.org)
        .bind(&q.customer)
        .fetch_all(db)
        .await?;
        if !lines.is_empty() {
            fact.columns = ["Товар", "Количество", "Цена", "Сумма"]
                .map(String::from)
                .to_vec();
            fact.rows.clear();
            for line in lines {
                let qty = Decimal::from_str_exact(line.try_get("qty")?)?;
                let price = Decimal::from_str_exact(line.try_get("price")?)?;
                let amount = Decimal::from_str_exact(line.try_get("amount")?)?;
                fact.rows.push(vec![
                    line.try_get("Description")?,
                    qty.to_string(),
                    format!("{price:.2}"),
                    format!("{amount:.2}"),
                ]);
            }
        }
        fact.sources.extend([
            "Document_ЗаказКлиента_Товары".into(),
            "Catalog_Номенклатура".into(),
            SALES.into(),
            RECEIPTS.into(),
        ]);
        let docs = ledger(db, q, Operation::Orders).await?;
        if docs.clarify {
            return Ok(docs);
        }
        fact.answer.push(' ');
        fact.answer.push_str(&docs.answer);
        for doc in docs.rows {
            fact.answer.push_str(&format!(
                " {} №{} от {}: {} ₽.",
                doc[1], doc[2], doc[0], doc[4]
            ));
        }
    }
    Ok(fact)
}

#[derive(Default)]
struct Balance {
    name: String,
    phone: String,
    opening: Decimal,
    sales: Decimal,
    paid: Decimal,
    net: Decimal,
}

async fn ledger(db: &SqlitePool, q: &Request, op: Operation) -> Result<LocalFact> {
    let specific = q.customer.is_some() || q.order.is_some();
    if op != Operation::Debt && !specific {
        return Ok(LocalFact::clarify("Уточните контрагента или номер заказа."));
    }
    // The order date does not restrict subsequent payments or shipments.
    let (from, to) = if op == Operation::Orders {
        ("0001-01-01", "9999-12-31")
    } else {
        q.range_for(op)
    };
    let payments = crate::accounting::active(db, RECEIPTS, "p").await?;
    let rows = sqlx::query(&format!("
        WITH docs AS (
            SELECT Контрагент_Key, Организация_Key, ЗаказКлиента_Key, Number, Date, 0 AS payment,
                   cast(СуммаДокумента AS TEXT) AS amount
            FROM Document_РеализацияТоваровУслуг
            WHERE lower(cast(Posted AS TEXT)) IN ('1','true')
              AND lower(cast(DeletionMark AS TEXT)) IN ('0','false')
            UNION ALL
            SELECT Контрагент_Key, Организация_Key, ЗаказКлиента_Key, Number, Date, 1,
                   cast(СуммаДокумента AS TEXT)
            FROM Document_ПоступлениеДенежныхСредств p
            WHERE 1=1 {payments}
        )
        SELECT c.Ref_Key, c.Description, coalesce(c.Телефон,'') AS phone,
               substr(d.Date,1,10) AS day, d.Number, d.payment, d.amount, coalesce(o.Number,'') AS ord
        FROM docs d JOIN Catalog_Контрагенты c ON c.Ref_Key=d.Контрагент_Key
        LEFT JOIN Document_ЗаказКлиента o ON d.ЗаказКлиента_Key=o.Ref_Key
          AND lower(cast(o.Posted AS TEXT)) IN ('1','true')
          AND lower(cast(o.DeletionMark AS TEXT)) IN ('0','false')
        WHERE lower(cast(c.DeletionMark AS TEXT)) IN ('0','false')
          AND substr(d.Date,1,10)<=?1 AND (?2 IS NULL OR d.Организация_Key=?2)
          AND (?3 IS NULL OR c.Ref_Key=?3) AND (?4 IS NULL OR o.Number=?4)
          AND c.ТипКонтрагента LIKE ?5
        ORDER BY d.Date,d.payment,d.Number"))
        .bind(to).bind(&q.org).bind(&q.customer).bind(&q.order).bind(customer_kind(q))
        .fetch_all(db).await?;
    let act = op == Operation::Orders
        || (op == Operation::Reconciliation
            && !contains(q, &["одной строкой", "только итог", "итог реализац"]));
    let mut fact = LocalFact::table(
        if act {
            &["Дата", "Документ", "Номер", "Заказ", "Сумма", "Сальдо"]
        } else {
            &[
                "Контрагент",
                "Начальное сальдо",
                "Реализации",
                "Оплаты",
                "Сальдо",
            ]
        },
        &[SALES, RECEIPTS, CUSTOMERS, ORDERS],
    );
    fact.disclosure.has_pii_scope = true;
    let mut balances = BTreeMap::<String, Balance>::new();
    for r in rows {
        let key = r.try_get("Ref_Key")?;
        if q.semantic.revenue_cohort && !q.semantic.selected.contains(&key) {
            continue;
        }
        let b = balances.entry(key).or_default();
        if b.name.is_empty() {
            b.name = r.try_get("Description")?;
            b.phone = r.try_get("phone")?;
        }
        let day: String = r.try_get("day")?;
        let amount = Decimal::from_str_exact(r.try_get("amount")?)?;
        let payment: bool = r.try_get("payment")?;
        add(&mut b.net, if payment { -amount } else { amount })?;
        if day.as_str() < from {
            b.opening = b.net;
            continue;
        }
        add(if payment { &mut b.paid } else { &mut b.sales }, amount)?;
        if act {
            fact.rows.push(vec![
                day,
                if payment {
                    "Оплата"
                } else {
                    "Реализация"
                }
                .into(),
                r.try_get("Number")?,
                r.try_get("ord")?,
                format!("{amount:.2}"),
                format!("{:.2}", b.net),
            ]);
        }
    }
    if specific && balances.len() > 1 {
        return Ok(LocalFact::clarify(
            "Уточните организацию и контрагента заказа.",
        ));
    }
    if q.semantic.revenue_cohort && op == Operation::Debt {
        let mut debt = LocalFact::table(
            &["Контрагент", "Задолженность"],
            &[SALES, RECEIPTS, CUSTOMERS, ORDERS],
        );
        debt.columns[1] = format!("Задолженность на {to}, ₽");
        debt.metric = Some(1);
        debt.column_units = vec![ColumnUnit::Text, ColumnUnit::Rubles];
        debt.disclosure.has_pii_scope = true;
        let entries = balances
            .into_iter()
            .map(|(key, b)| (key, b.net, vec![b.name, format!("{:.2}", b.net)]));
        let ranked = crate::plan::rank(q, crate::plan::Unit::Rubles, entries, None)?;
        debt.rows = ranked.values;
        debt.matched = Some(debt.rows.len());
        debt.selection = Some(ranked.selection);
        return Ok(debt);
    }
    let credit = contains(q, &["переплат", "аванс"]);
    let selected = balances
        .into_iter()
        .filter(|(_, b)| {
            specific
                || if credit {
                    b.net < Decimal::ZERO
                } else {
                    b.net > Decimal::ZERO
                }
        })
        .map(|(id, b)| (id, b.net.abs(), b));
    let ranked = crate::plan::rank(
        q,
        crate::plan::Unit::Rubles,
        selected,
        Some(crate::Sort::Desc),
    )?;
    let mut selected = ranked.values;
    let mut selection = ranked.selection;
    let total = selection.matched_sum;
    let mut matched = selection.matched;
    let mut shown = selection.shown_sum;
    if !specific {
        fact.item_rows = selection
            .keys
            .iter()
            .zip(&selected)
            .map(|(k, b)| {
                (
                    k.clone(),
                    b.name.clone(),
                    if credit { b.net.abs() } else { b.net },
                )
            })
            .collect();
        fact.derived_values.insert(
            "population_sum".into(),
            format!("{:.2}", crate::expr::round2(selection.total)),
        );
        fact.derived_values
            .insert("population_count".into(), selection.population.to_string());
    }
    let mut scenario_applied: Option<(String, Decimal, crate::expr::ScenarioSummary)> = None;
    if !specific
        && !act
        && !q.is_count(op)
        && let Some(crate::ScenarioSpec {
            kind: crate::ScenarioKind::DebtRepayment { rate, rate_label },
        }) = &q.semantic.scenario
    {
        let summary =
            crate::expr::apply_scenario(&fact.item_rows, *rate, q.semantic.post_filter.as_ref())?;
        let surviving_keys: std::collections::BTreeSet<&str> =
            summary.rows.iter().map(|r| r.key.as_str()).collect();
        let mut filtered_selected = Vec::new();
        let mut filtered_keys = Vec::new();
        for (k, b) in selection.keys.into_iter().zip(selected) {
            if surviving_keys.contains(k.as_str()) {
                filtered_keys.push(k);
                filtered_selected.push(b);
            }
        }
        selected = filtered_selected;
        selection.keys = filtered_keys;
        selection.shown_sum = summary.base_sum;
        if q.semantic.post_filter.is_some() {
            selection.matched = selected.len();
            selection.matched_sum = summary.base_sum;
        }
        matched = selection.matched;
        shown = selection.shown_sum;
        fact.item_rows = summary
            .rows
            .iter()
            .map(|r| (r.key.clone(), r.label.clone(), r.base))
            .collect();
        fact.derived_values
            .insert("scenario_rate".into(), rate_label.clone());
        fact.derived_values.insert(
            "expected_payment_sum".into(),
            format!("{:.2}", summary.projected_sum),
        );
        fact.derived_values.insert(
            "remaining_debt_sum".into(),
            format!("{:.2}", summary.remaining_sum),
        );
        fact.derived_values
            .insert("scenario_count".into(), summary.rows.len().to_string());
        if !selection.total.is_zero() {
            let exp_share = crate::expr::round2(
                (summary.projected_sum / selection.total) * Decimal::ONE_HUNDRED,
            );
            fact.derived_values.insert(
                "expected_share_of_population_pct".into(),
                format!("{exp_share:.2}"),
            );
        }
        scenario_applied = Some((rate_label.clone(), *rate, summary));
    }
    if !specific {
        fact.selection = Some(selection.clone());
    }
    if !specific && !q.is_count(op) {
        fact.matched = Some(matched);
    }
    let label = if credit {
        "Переплата"
    } else {
        "Задолженность"
    };
    if !specific && q.is_count(op) {
        count(
            &mut fact,
            op,
            q,
            if credit {
                "С переплатой"
            } else {
                "Должников"
            },
            matched,
        );
        return Ok(fact);
    }
    if selected.is_empty() {
        fact.answer = if specific {
            "Проведённых документов не найдено.".into()
        } else if scenario_applied.is_some() && q.semantic.post_filter.is_some() {
            format!(
                "После применения сценарного фильтра ни один контрагент не удовлетворяет условию (общая задолженность по базе: {:.2} ₽).",
                crate::expr::round2(selection.total)
            )
        } else {
            format!("{label} не обнаружена.")
        };
        return Ok(fact);
    }
    let phones = q.semantic.phone
        || contains(q, &["позвон", "контактное лицо", "с телефонами"])
            && !contains(q, &["без телефон", "не показывай телефон", "без контакт"]);
    let credit_view = !act && credit && selected.iter().all(|b| b.net <= Decimal::ZERO);
    if !specific && !act && !phones && !selected.is_empty() {
        let mut group_map = BTreeMap::<String, Decimal>::new();
        for (idx, b) in selected.iter().enumerate() {
            let amt = if credit_view { b.net.abs() } else { b.net };
            if amt > Decimal::ZERO {
                group_map.insert(format!("{idx}:{}", b.name), amt);
            }
        }
        fact.disclosure = crate::aggregate_disclosure(op, q, &[group_map], false, false);
    }
    if !act {
        fact.metric = Some(4);
        if credit_view {
            fact.columns[4] = "Переплата".into();
        }
        fact.column_units = vec![
            ColumnUnit::Text,
            ColumnUnit::Rubles,
            ColumnUnit::Rubles,
            ColumnUnit::Rubles,
            ColumnUnit::Rubles,
        ];
        if !specific
            && !contains(
                q,
                &[
                    "с сальдо",
                    "начальное сальдо",
                    "акт сверки",
                    "детально",
                    "подробно",
                    "реализации и оплаты",
                ],
            )
        {
            fact.detail_columns = vec![1, 2, 3];
        }
        if let Some((ref label, _, _)) = scenario_applied {
            fact.columns
                .push(format!("Ожидаемое погашение ({label}), ₽"));
            fact.column_units.push(ColumnUnit::Rubles);
            fact.columns.push("Остаток после погашения, ₽".into());
            fact.column_units.push(ColumnUnit::Rubles);
        }
        if phones {
            fact.columns.push("Телефон".into());
            fact.column_units.push(ColumnUnit::Text);
        }
        for (idx, b) in selected.iter().enumerate() {
            let amount = if credit_view { b.net.abs() } else { b.net };
            let mut row = vec![
                b.name.clone(),
                format!("{:.2}", b.opening),
                format!("{:.2}", b.sales),
                format!("{:.2}", b.paid),
                format!("{:.2}", amount),
            ];
            if let Some((_, _, ref scen)) = scenario_applied
                && let Some(srow) = scen.rows.get(idx)
            {
                row.push(format!("{:.2}", srow.projected));
                row.push(format!("{:.2}", srow.remaining));
            }
            if phones {
                row.push(b.phone.clone());
            }
            fact.rows.push(row);
        }
    }
    if !specific {
        if let Some((ref label, _, ref scen)) = scenario_applied {
            let share_note = fact
                .derived_values
                .get("expected_share_of_population_pct")
                .map(|pct| {
                    format!(
                        " Это {pct}% от всей задолженности компании ({:.2} ₽ по {} контрагентам).",
                        crate::expr::round2(selection.total),
                        selection.population
                    )
                })
                .unwrap_or_default();
            fact.answer = format!(
                "Выбрано контрагентов: {}. Базовый долг: {:.2} ₽. Ожидаемое погашение ({label}): {:.2} ₽; остаток после погашения: {:.2} ₽.{share_note}",
                scen.rows.len(),
                scen.base_sum,
                scen.projected_sum,
                scen.remaining_sum
            );
        } else {
            fact.answer = format!("{label}: {total:.2} ₽. Контрагентов: {matched}.");
            if q.limit.is_some() {
                fact.answer = format!(
                    "Показано контрагентов: {}. Сумма по ним: {shown:.2} ₽. По всей выборке: {total:.2} ₽ ({} контрагентов).",
                    fact.rows.len(),
                    matched
                );
            }
        }
        return Ok(fact);
    }
    let b = &selected[0];
    let order = q
        .order
        .as_ref()
        .map(|n| format!(" по заказу №{n}"))
        .unwrap_or_default();
    let status = if b.net < Decimal::ZERO {
        "переплата"
    } else {
        "долг"
    };
    let heading = match op {
        Operation::Reconciliation if !q.periods.is_empty() => {
            format!("Проект акта сверки с {from} по {to}. ")
        }
        Operation::Reconciliation => "Проект акта сверки. ".into(),
        _ => String::new(),
    };
    fact.answer = if op == Operation::Reminder && b.net > Decimal::ZERO {
        let opening = format!(
            "Проект напоминания для {} (не отправлено): Здравствуйте! Напоминаем о задолженности{order} в размере {:.2} ₽.",
            b.name, b.net
        );
        fact.reminder = Some(opening.clone());
        format!("{opening} Просим оплатить её или сообщить дату платежа. Спасибо!")
    } else {
        format!(
            "{heading}{}{order}: начальное сальдо {:.2} ₽, реализации {:.2} ₽, оплаты {:.2} ₽, {status} {:.2} ₽.",
            b.name,
            b.opening,
            b.sales,
            b.paid,
            b.net.abs()
        )
    };
    Ok(fact)
}

fn birthday_range(q: &Request) -> Result<(NaiveDate, NaiveDate)> {
    let words: Vec<_> = q.text.split_whitespace().collect();
    if let Some(n) = words.windows(2).find_map(|p| {
        if p[1].starts_with("дн") || p[1].starts_with("день") {
            p[0].parse::<u64>().ok()
        } else {
            None
        }
    }) {
        let end = q
            .today
            .checked_add_days(Days::new(n))
            .context("Некорректный диапазон дат")?;
        return Ok((q.today, end));
    }
    if !q.periods_for(Operation::Birthdays).is_empty() {
        let (a, b) = q.range_for(Operation::Birthdays);
        return Ok((a.parse()?, b.parse()?));
    }
    let days = if contains(q, &["ближай", "скоро"]) {
        7
    } else {
        365
    };
    Ok((
        q.today,
        q.today
            .checked_add_days(Days::new(days))
            .context("Некорректная дата")?,
    ))
}

async fn directory(db: &SqlitePool, q: &Request, birthdays: bool) -> Result<LocalFact> {
    if !birthdays
        && q.is_count(Operation::Contacts)
        && (q.text.contains("уникальн")
            || !q.periods_for(Operation::Contacts).is_empty()
            || q.ops.contains(&Operation::Orders))
    {
        let (from, to) = q.range_for(Operation::Contacts);
        let n: i64 = sqlx::query_scalar(
            "
            SELECT COUNT(DISTINCT o.Контрагент_Key)
            FROM Document_ЗаказКлиента o
            JOIN Catalog_Контрагенты c ON c.Ref_Key=o.Контрагент_Key
            WHERE lower(cast(o.Posted AS TEXT)) IN ('1','true')
              AND lower(cast(o.DeletionMark AS TEXT)) IN ('0','false')
              AND lower(cast(c.DeletionMark AS TEXT)) IN ('0','false')
              AND substr(o.Date,1,10) BETWEEN ?1 AND ?2
              AND (?3 IS NULL OR o.Организация_Key=?3)
              AND c.ТипКонтрагента LIKE ?4",
        )
        .bind(from)
        .bind(to)
        .bind(&q.org)
        .bind(customer_kind(q))
        .fetch_one(db)
        .await?;
        let mut fact = LocalFact::table(&["Уникальных клиентов"], &[ORDERS, CUSTOMERS]);
        count(
            &mut fact,
            Operation::Contacts,
            q,
            "Уникальных клиентов",
            n.max(0) as usize,
        );
        return Ok(fact);
    }
    let address =
        !birthdays && q.text.contains("адрес") && !contains(q, &["почт", "email", "e-mail"]);
    if address && q.customer.is_none() {
        return Ok(LocalFact::clarify(
            "Уточните контрагента для поиска адреса.",
        ));
    }
    if !birthdays && q.text.contains("оклад") && q.employee.is_none() {
        return Ok(LocalFact::clarify("Уточните сотрудника для поиска оклада."));
    }
    let staff = q.employee.is_some()
        || (q.customer.is_none()
            && contains(
                q,
                &[
                    "сотрудник",
                    "работник",
                    "коллег",
                    "должност",
                    "оклад",
                    "персонал",
                ],
            ));
    let clients = q.customer.is_some()
        || (q.employee.is_none()
            && (!staff || birthdays && contains(q, &["клиент", "контрагент", "покупател"])));
    let salary = !birthdays && q.employee.is_some() && q.text.contains("оклад");
    let mut fact = LocalFact::table(
        if birthdays {
            &["Дата", "Имя", "Категория"]
        } else if staff {
            &["Сотрудник", "Должность", "Телефон"]
        } else {
            &["Контрагент", "Контактное лицо", "Телефон", "Почта"]
        },
        &[],
    );
    fact.disclosure.has_pii_scope = true;
    if salary {
        fact.columns.push("Оклад".into());
    }
    if address {
        fact.columns.push("Адрес".into());
    }
    let mut people = vec![];
    if staff {
        fact.sources
            .extend(["Catalog_Сотрудники".into(), "Catalog_ФизическиеЛица".into()]);
        people = sqlx::query("
            SELECT s.Description, s.Должность AS role, coalesce(p.Телефон,'') AS phone,
                   substr(p.ДатаРождения,1,10) AS dob, 'Сотрудник' AS kind,
                   CASE WHEN ?3 THEN cast(s.Оклад AS TEXT) END AS salary
            FROM Catalog_Сотрудники s LEFT JOIN Catalog_ФизическиеЛица p ON p.Ref_Key=s.ФизическоеЛицо_Key
            WHERE (?1 IS NULL OR s.Ref_Key=?1) AND (?2 IS NULL OR s.Организация_Key=?2)
            ORDER BY s.Description")
            .bind(&q.employee).bind(&q.org).bind(salary).fetch_all(db).await?;
    }
    if clients {
        fact.sources.push(CUSTOMERS.into());
        if q.org.is_some() {
            fact.sources.push(ORDERS.into());
        }
        let contact_only =
            contains(q, &["контактн", "организац"]) && q.customer.is_none() && !birthdays;
        people.extend(sqlx::query("
            SELECT c.Description, coalesce(c.КонтактноеЛицо,'') AS role, coalesce(c.Телефон,'') AS phone,
                   coalesce(c.ЭлектроннаяПочта,'') AS email, substr(c.ДатаРождения,1,10) AS dob, 'Клиент' AS kind,
                   CASE WHEN ?5 THEN coalesce(c.Адрес,'') END AS address
            FROM Catalog_Контрагенты c
            WHERE lower(cast(c.DeletionMark AS TEXT)) IN ('0','false')
              AND (?1 IS NULL OR c.Ref_Key=?1) AND c.ТипКонтрагента LIKE ?2
              AND (NOT ?3 OR trim(c.КонтактноеЛицо)<>'')
              AND (?4 IS NULL OR EXISTS (SELECT 1 FROM Document_ЗаказКлиента o
                   WHERE o.Контрагент_Key=c.Ref_Key AND o.Организация_Key=?4
                     AND lower(cast(o.Posted AS TEXT)) IN ('1','true')
                     AND lower(cast(o.DeletionMark AS TEXT)) IN ('0','false')))
            ORDER BY c.Description")
            .bind(&q.customer).bind(customer_kind(q)).bind(contact_only).bind(&q.org).bind(address)
            .fetch_all(db).await?);
    }
    if birthdays {
        let (start, end) = birthday_range(q)?;
        let phones = contains(q, &["телефон", "контакт"]);
        if phones {
            fact.columns.push("Телефон".into());
        }
        for person in people {
            let Some(dob) = person
                .try_get::<Option<&str>, _>("dob")?
                .and_then(|s| s.parse::<NaiveDate>().ok())
            else {
                continue;
            };
            if dob.year() <= 1 {
                continue;
            }
            if let Some(date) = (start.year()..=end.year())
                .filter_map(|year| dob.with_year(year))
                .find(|d| *d >= start && *d <= end && *d >= dob)
            {
                let mut row = vec![
                    date.to_string(),
                    person.try_get("Description")?,
                    person.try_get("kind")?,
                ];
                if phones {
                    row.push(person.try_get("phone")?);
                }
                fact.rows.push(row);
            }
        }
        fact.rows.sort();
        fact.answer = format!("Дни рождения с {start} по {end}: {}.", fact.rows.len());
    } else {
        for person in people {
            let mut row = vec![
                person.try_get("Description")?,
                person.try_get("role")?,
                person.try_get("phone")?,
            ];
            if !staff {
                row.push(person.try_get("email")?);
            }
            if address {
                row.push(person.try_get("address")?);
            }
            if salary {
                let amount = Decimal::from_str_exact(person.try_get("salary")?)?;
                row.push(format!("{amount:.2}"));
            }
            fact.rows.push(row);
        }
        fact.answer = format!("Найдено контактов: {}.", fact.rows.len());
    }
    if q.is_count(if birthdays {
        Operation::Birthdays
    } else {
        Operation::Contacts
    }) {
        let n = fact.rows.len();
        count(
            &mut fact,
            if birthdays {
                Operation::Birthdays
            } else {
                Operation::Contacts
            },
            q,
            "Всего",
            n,
        );
    } else {
        if let Some(n) = q.limit {
            fact.rows.truncate(n);
        }
        if fact.rows.len() == 1 {
            fact.answer
                .push_str(&format!(" {}", fact.rows[0].join(" · ")));
        }
    }
    Ok(fact)
}

async fn duplicates(db: &SqlitePool, q: &Request) -> Result<LocalFact> {
    let rows = sqlx::query(
        "
        SELECT Ref_Key, Description, coalesce(Телефон,'') AS phone,
               coalesce(ЭлектроннаяПочта,'') AS email, coalesce(cast(ИНН AS TEXT),'') AS tax_id
        FROM Catalog_Контрагенты WHERE lower(cast(DeletionMark AS TEXT)) IN ('0','false')
        ORDER BY Description,Ref_Key",
    )
    .fetch_all(db)
    .await?;
    let by_card = contains(
        q,
        &[
            "по строке на карточ",
            "на каждую карточ",
            "список карточек",
            "название и телефон",
        ],
    );
    let phone_only = contains(q, &["совпадающему телефон", "одинаковому телефон"]);
    let mut fact = if by_card {
        LocalFact::table(&["Контрагент", "Телефон", "Совпадение"], &[CUSTOMERS])
    } else {
        LocalFact::table(&["Карточка 1", "Карточка 2", "Совпадение"], &[CUSTOMERS])
    };
    fact.disclosure.has_pii_scope = true;
    let mut index = BTreeMap::<_, Vec<usize>>::new();
    let mut pairs = BTreeMap::<_, Vec<_>>::new();
    for (i, r) in rows.iter().enumerate() {
        let mut phone: String = r
            .try_get::<&str, _>("phone")?
            .chars()
            .filter(char::is_ascii_digit)
            .collect();
        if phone.len() == 11 && phone.starts_with(['7', '8']) {
            phone.remove(0);
        }
        let email = if phone_only {
            String::new()
        } else {
            r.try_get::<&str, _>("email")?.trim().to_lowercase()
        };
        let tax_id = if phone_only {
            String::new()
        } else {
            r.try_get::<&str, _>("tax_id")?.trim().to_owned()
        };
        for (field, key) in [("телефон", phone), ("почта", email), ("ИНН", tax_id)] {
            if key.is_empty() {
                continue;
            }
            let previous = index.entry((field, key)).or_default();
            for &j in previous.iter() {
                pairs.entry((j, i)).or_default().push(field);
            }
            previous.push(i);
        }
    }
    if by_card {
        let mut cards = BTreeMap::<usize, Vec<&'static str>>::new();
        for ((a, b), reasons) in pairs {
            if let Some(key) = &q.customer
                && rows[a].try_get::<&str, _>("Ref_Key")? != key
                && rows[b].try_get::<&str, _>("Ref_Key")? != key
            {
                continue;
            }
            for idx in [a, b] {
                let entry = cards.entry(idx).or_default();
                for &reason in &reasons {
                    if !entry.contains(&reason) {
                        entry.push(reason);
                    }
                }
            }
        }
        for (idx, reasons) in cards {
            fact.rows.push(vec![
                rows[idx].try_get("Description")?,
                rows[idx].try_get("phone")?,
                reasons.join(", "),
            ]);
        }
        fact.answer = format!(
            "Возможные дубли: {} карточек. Проверьте вручную перед объединением.",
            fact.rows.len()
        );
    } else {
        for ((a, b), reasons) in pairs {
            if let Some(key) = &q.customer
                && rows[a].try_get::<&str, _>("Ref_Key")? != key
                && rows[b].try_get::<&str, _>("Ref_Key")? != key
            {
                continue;
            }
            fact.rows.push(vec![
                rows[a].try_get("Description")?,
                rows[b].try_get("Description")?,
                reasons.join(", "),
            ]);
        }
        fact.answer = format!(
            "Возможные дубли: {} пар. Проверьте вручную перед объединением.",
            fact.rows.len()
        );
    }
    if let Some(n) = q.limit {
        fact.rows.truncate(n);
    }
    Ok(fact)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sensitive;

    fn request(text: &str) -> Request {
        Request {
            semantic: Default::default(),
            text: text.into(),
            raw: Sensitive::new(text.into()),
            ops: vec![],
            categories: vec![],
            today: "2030-12-30".parse().unwrap(),
            periods: vec![],
            op_periods: vec![],
            op_counts: vec![],
            unsupported: vec![],
            org: None,
            customer: None,
            employee: None,
            warehouse: None,
            product: None,
            group: None,
            order: None,
            limit: None,
            count: false,
            clarify: None,
            missing_entity: false,
        }
    }

    async fn fixture() -> Result<SqlitePool> {
        let db = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await?;
        sqlx::raw_sql("
            CREATE TABLE Catalog_Контрагенты(Ref_Key,Description,ТипКонтрагента,Телефон,КонтактноеЛицо,
                ЭлектроннаяПочта,ИНН,ДатаРождения,DeletionMark);
            INSERT INTO Catalog_Контрагенты VALUES
                ('a','Alpha','ЮрЛицо','+7(000)000-00-01','A-contact','a@example.test','1',NULL,'False'),
                ('b','Beta','ФизЛицо','70000000002','','','','2000-01-01',0),
                ('c','Gamma','ФизЛицо','8 000 000 00 02','','','','2000-01-02',0),
                ('z','Deleted','ЮрЛицо','70000000002','','','','2000-01-01',1);
            ALTER TABLE Catalog_Контрагенты ADD COLUMN Адрес;
            UPDATE Catalog_Контрагенты SET Адрес='Test street' WHERE Ref_Key='a';
            CREATE TABLE Document_ЗаказКлиента(Ref_Key,Number,Date,Posted,DeletionMark,
                Организация_Key,Контрагент_Key,Статус,СуммаДокумента);
            INSERT INTO Document_ЗаказКлиента VALUES
                ('1','A1','2030-12-30T23:59:59','True',0,'x','a','open','101.20'),
                ('2','A2','2030-12-01',1,'false','x','a','open',99),
                ('3','B1','2030-12-02',1,0,'x','b','open',200),
                ('4','A3','2030-12-03',0,0,'x','a','draft',500),
                ('5','A4','2030-12-04',1,1,'x','a','open',400),
                ('6','A5','2030-12-04',1,0,'y','a','open',300);
        ").execute(&db).await?;
        Ok(db)
    }

    #[tokio::test]
    async fn customer_ties_missing_contacts_and_having() -> Result<()> {
        let db = fixture().await?;
        sqlx::raw_sql(
            "UPDATE Catalog_Контрагенты SET Телефон=NULL WHERE Ref_Key='b';
          UPDATE Document_ЗаказКлиента SET СуммаДокумента='200.20' WHERE Ref_Key='3';",
        )
        .execute(&db)
        .await?;
        let mut q = crate::parse(
            "Первые пять клиентов по сумме заказов не менее 200, телефон и почта".into(),
            "2030-12-31".parse()?,
        );
        q.org = Some("x".into());
        let f = run(&db, &q, Operation::Orders).await?;
        assert_eq!(f.rows.len(), 2);
        assert_eq!(f.rows[0][0], "Alpha");
        assert_eq!(f.rows[1], ["Beta", "нет данных", "нет данных", "200.20"]);
        let q = crate::parse(
            "Сравни количество заказов и выручку за ноябрь и декабрь 2030 года".into(),
            "2030-12-31".parse()?,
        );
        let f = run(&db, &q, Operation::Orders).await?;
        assert_eq!(f.rows[0][1], "0");
        assert_eq!(f.rows[1][1], "4");
        assert!(f.rows[1][2].contains("не определён"));
        Ok(())
    }

    #[tokio::test]
    async fn largest_legal_and_customer_history_use_exact_amounts_and_scoped_count() -> Result<()> {
        let db = fixture().await?;
        let mut q = request("крупнейший заказ юрлица с телефоном");
        q.org = Some("x".into());
        let result = run(&db, &q, Operation::Largest).await?;
        assert_eq!(result.rows.len(), 1);
        for field in ["A1", "Alpha", "A-contact", "+7(000)000-00-01", "101.20"] {
            assert!(result.rows[0].iter().any(|v| v == field));
        }
        q.customer = Some("a".into());
        q.text = "история заказов".into();
        let history = run(&db, &q, Operation::Orders).await?;
        assert_eq!(history.rows.len(), 2);
        assert!(history.answer.contains("200.20"));
        q.periods.push(("2030-12-30".into(), "2030-12-30".into()));
        q.count = true;
        assert_eq!(run(&db, &q, Operation::Orders).await?.rows, [["1"]]);
        Ok(())
    }

    async fn ledger_fixture() -> Result<SqlitePool> {
        let db = fixture().await?;
        sqlx::raw_sql(
            "
            CREATE TABLE Document_РеализацияТоваровУслуг(Number,Date,Posted,DeletionMark,
                Организация_Key,Контрагент_Key,ЗаказКлиента_Key,СуммаДокумента);
            INSERT INTO Document_РеализацияТоваровУслуг VALUES
                ('R0','2030-12-01',1,0,'x','a','2',5),
                ('R1','2030-12-30',1,0,'x','a','1','60.20'),
                ('R2','2030-12-30',1,0,'x','a','1',41),
                ('R3','2030-12-30',1,1,'x','a','1',50),
                ('R4','2030-12-30',0,0,'x','a','1',20);
            CREATE TABLE Document_ПоступлениеДенежныхСредств(Number,Date,Posted,
                Организация_Key,Контрагент_Key,ЗаказКлиента_Key,СуммаДокумента);
            INSERT INTO Document_ПоступлениеДенежныхСредств VALUES
                ('P1','2030-12-30',1,'x','a','1',25.1),
                ('P2','2030-12-30',1,'x','a','1',35),
                ('P3','2030-12-30',0,'x','a','1',35),
                ('P4','2030-12-30',1,'x','b','3',15);
        ",
        )
        .execute(&db)
        .await?;
        Ok(db)
    }

    #[tokio::test]
    async fn ledger_keeps_payments_independent_and_distinguishes_credit() -> Result<()> {
        let db = ledger_fixture().await?;
        let mut q = request("должники с телефонами");
        let debt = run(&db, &q, Operation::Debt).await?;
        assert_eq!(debt.rows.len(), 1);
        assert!(debt.rows[0].contains(&"46.10".into()));
        assert!(debt.rows[0].contains(&"+7(000)000-00-01".into()));
        assert!(run(&db, &q, Operation::Reminder).await?.clarify);
        q.customer = Some("b".into());
        assert!(
            run(&db, &q, Operation::Reminder)
                .await?
                .answer
                .contains("переплата")
        );
        q.customer = Some("a".into());
        q.periods.push(("2030-12-30".into(), "2030-12-30".into()));
        let act = run(&db, &q, Operation::Reconciliation).await?;
        assert_eq!(act.rows.len(), 4);
        for field in ["5.00", "101.20", "60.10", "46.10"] {
            assert!(act.answer.contains(field));
        }
        q.periods.clear();
        q.order = Some("A1".into());
        let draft = run(&db, &q, Operation::Reminder).await?;
        assert!(draft.answer.contains("41.10") && draft.answer.contains("A1"));
        Ok(())
    }

    #[tokio::test]
    async fn order_details_keep_lines_separate_from_linked_documents() -> Result<()> {
        let db = ledger_fixture().await?;
        sqlx::raw_sql("
            CREATE TABLE Catalog_Номенклатура(Ref_Key,Description,DeletionMark);
            CREATE TABLE Document_ЗаказКлиента_Товары(Ref_Key,LineNumber,Номенклатура_Key,Количество,Цена,Сумма);
            INSERT INTO Catalog_Номенклатура VALUES ('sku','Widget',0);
            INSERT INTO Document_ЗаказКлиента_Товары VALUES ('1',1,'sku',2,50.6,101.2);
        ").execute(&db).await?;
        let mut q = request("сводка по заказу");
        q.order = Some("A1".into());
        let result = run(&db, &q, Operation::Orders).await?;
        assert!(result.rows.iter().flatten().any(|v| v == "Widget"));
        for field in ["R1", "P2", "41.10"] {
            assert!(result.answer.contains(field));
        }
        Ok(())
    }

    #[tokio::test]
    async fn directory_scopes_employees_and_birthdays_across_new_year() -> Result<()> {
        let db = fixture().await?;
        sqlx::raw_sql("
            CREATE TABLE Catalog_Сотрудники(Ref_Key,Description,ФизическоеЛицо_Key,Организация_Key,Должность,Оклад);
            CREATE TABLE Catalog_ФизическиеЛица(Ref_Key,ДатаРождения,Телефон);
            INSERT INTO Catalog_Сотрудники VALUES ('e','Employee','p','x','Designer',100);
            INSERT INTO Catalog_ФизическиеЛица VALUES ('p','1990-12-31','70000000003');
        ").execute(&db).await?;
        let mut q = request("дни рождения сотрудников и клиентов");
        q.periods.push(("2030-12-30".into(), "2031-01-01".into()));
        let result = run(&db, &q, Operation::Birthdays).await?;
        assert_eq!(result.rows.len(), 2);
        assert!(result.rows[0].contains(&"Employee".into()));
        assert!(result.rows[1].contains(&"Beta".into()));
        q.employee = Some("e".into());
        q.text = "телефон и должность".into();
        let staff = run(&db, &q, Operation::Contacts).await?;
        assert!(staff.rows[0].contains(&"Designer".into()));
        assert!(staff.rows[0].contains(&"70000000003".into()));
        assert!(!staff.answer.contains("100.00"));
        q.employee = None;
        q.text = "контактные лица организаций".into();
        let orgs = run(&db, &q, Operation::Contacts).await?;
        assert_eq!(orgs.rows.len(), 1);
        assert!(orgs.rows[0].contains(&"A-contact".into()));
        Ok(())
    }

    #[tokio::test]
    async fn customer_address_is_returned_only_for_a_targeted_request() -> Result<()> {
        let db = fixture().await?;
        let mut q = request("адрес клиента");
        assert!(run(&db, &q, Operation::Contacts).await?.clarify);
        q.customer = Some("a".into());
        assert!(run(&db, &q, Operation::Contacts).await?.rows[0].contains(&"Test street".into()));
        q.text = "телефон клиента".into();
        assert!(!run(&db, &q, Operation::Contacts).await?.rows[0].contains(&"Test street".into()));
        Ok(())
    }

    #[tokio::test]
    async fn duplicate_pairs_ignore_empty_values_and_deleted_cards() -> Result<()> {
        let db = fixture().await?;
        let result = run(&db, &request("дубли"), Operation::Duplicates).await?;
        assert_eq!(result.rows.len(), 1);
        for name in ["Beta", "Gamma"] {
            assert!(result.rows[0].contains(&name.into()));
        }
        Ok(())
    }
}

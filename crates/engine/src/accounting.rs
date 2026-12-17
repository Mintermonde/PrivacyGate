use crate::{LocalFact, Operation, Operation::*, Request};
use anyhow::Result;
use chrono::{Datelike, NaiveDate};
use rust_decimal::{Decimal, RoundingStrategy};
use sqlx::{Row, SqlitePool, sqlite::SqliteRow};
use std::collections::{BTreeMap, HashSet};

const REALIZATIONS: &str = "Document_РеализацияТоваровУслуг";
const ORDERS: &str = "Document_ЗаказКлиента";
const LINES: &str = "Document_ЗаказКлиента_Товары";
const ITEMS: &str = "Catalog_Номенклатура";
const ORGANIZATIONS: &str = "Catalog_Организации";
const EMPLOYEES: &str = "Catalog_Сотрудники";
const WAREHOUSES: &str = "Catalog_Склады";
const STOCK: &str = "AccumulationRegister_ТоварыНаСкладах";
const PAYROLL: &str = "Document_НачислениеЗарплаты";

pub(crate) async fn active(db: &SqlitePool, table: &str, alias: &str) -> Result<String> {
    let columns = sqlx::query_scalar::<_, String>("SELECT lower(name) FROM pragma_table_info(?)")
        .bind(table)
        .fetch_all(db)
        .await?;
    let mut predicate = String::new();
    for column in columns {
        let valid = match column.as_str() {
            "posted" => "('1','1.0','true')",
            "deletionmark" => "('0','0.0','false')",
            _ => continue,
        };
        predicate.push_str(&format!(
            " AND lower(CAST({alias}.{column} AS TEXT)) IN {valid}"
        ));
    }
    Ok(predicate)
}

fn number(row: &SqliteRow, field: &str) -> Result<Decimal> {
    Ok(row.try_get::<&str, _>(field)?.parse()?)
}

fn money(value: Decimal) -> String {
    format!(
        "{:.2}",
        value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
    )
}

fn periods(q: &Request, op: Operation) -> Vec<(&str, &str)> {
    let list = q.periods_for(op);
    if list.is_empty() {
        vec![q.range_for(op)]
    } else {
        list.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect()
    }
}

fn summary(fact: &mut LocalFact, definition: &str) {
    let mut lines = Vec::new();
    if fact.rows.is_empty() {
        lines.push(definition.to_owned());
        lines.push("За выбранный период подходящих записей не найдено.".into());
    } else if fact.rows.len() == 1 {
        let row = &fact.rows[0];
        let mut parts = Vec::new();
        for (k, v) in fact.columns.iter().zip(row) {
            parts.push(format!("{k}: {v}"));
        }
        lines.push(parts.join("; "));
        lines.push(definition.to_owned());
    } else {
        lines.push(definition.to_owned());
        for row in fact.rows.iter().take(5) {
            lines.push(
                fact.columns
                    .iter()
                    .zip(row)
                    .map(|(k, v)| format!("{k}: {v}"))
                    .collect::<Vec<_>>()
                    .join("; "),
            );
        }
        if fact.rows.len() > 5 {
            lines.push(format!("Всего строк в таблице: {}.", fact.rows.len()));
        }
    }
    fact.answer = lines.join("\n");
}

#[derive(Default)]
struct Totals {
    amount: Decimal,
    cost: Decimal,
    quantity: Decimal,
    documents: HashSet<String>,
    parties: BTreeMap<String, Decimal>,
}

fn has(q: &Request, terms: &[&str]) -> bool {
    terms.iter().any(|term| q.text.contains(term))
}

fn by_org(q: &Request) -> bool {
    q.org.is_none()
        && has(
            q,
            &[
                "по организац",
                "организациям",
                "по компаниям",
                "обеих организац",
                "каждой организац",
                "между организац",
            ],
        )
}

fn bucket(q: &Request, op: Operation) -> &'static str {
    if has(q, &["по дням", "ежеднев", "поднев"]) {
        "substr(r.Date,1,10)"
    } else if has(q, &["по квартал", "поквартал"]) {
        "substr(r.Date,1,4)||'-Q'||((CAST(substr(r.Date,6,2) AS INTEGER)+2)/3)"
    } else if has(q, &["по годам", "ежегод"]) {
        "substr(r.Date,1,4)"
    } else if has(q, &["по месяц", "помесяч", "ежемесяч", "на месяц"])
        || (op == Trend && q.periods.len() <= 1)
    {
        "substr(r.Date,1,7)"
    } else {
        "''"
    }
}

pub(crate) fn period_label(q: &Request, op: Operation, from: &str, to: &str) -> String {
    if q.periods_for(op).is_empty() {
        "Всё время".into()
    } else if let (Ok(a), Ok(b)) = (
        NaiveDate::parse_from_str(from, "%Y-%m-%d"),
        NaiveDate::parse_from_str(to, "%Y-%m-%d"),
    ) && a.day() == 1
        && a.year() == b.year()
        && a.month() == b.month()
        && b.succ_opt().is_some_and(|next| next.month() != a.month())
    {
        format!("{:04}-{:02}", a.year(), a.month())
    } else {
        format!("{from} — {to}")
    }
}

pub(crate) fn change(before: Decimal, now: Decimal) -> String {
    let delta = now - before;
    let mut result = money(delta);
    if let Some(percent) = (delta * Decimal::ONE_HUNDRED).checked_div(before) {
        result.push_str(&format!(" ({}%)", money(percent)));
    } else {
        result.push_str(" (процент не определён: база равна нулю)");
    }
    result
}

pub async fn run(db: &SqlitePool, q: &Request, op: Operation) -> Result<LocalFact> {
    if matches!(op, Stock | Shortage) {
        return inventory(db, q, op == Shortage).await;
    }
    if op == Payroll {
        return payroll(db, q).await;
    }
    let orig_op = op;
    let bucket = bucket(q, op);
    let op = if op == Trend && q.text.contains("прибыл") {
        Profit
    } else if op == Trend && q.text.contains("марж") {
        Margin
    } else if op == Trend && q.text.contains("нацен") {
        Markup
    } else {
        op
    };
    let (title, definition) = match op {
        Average => ("Средний чек, ₽", "Сумма реализаций / число реализаций."),
        Revenue | Trend => ("Выручка, ₽", "По дате проведённых реализаций."),
        Profit => (
            "Валовая прибыль, ₽",
            "По строкам связанных заказов на дату реализации, за вычетом закупочной стоимости.",
        ),
        Margin => ("Маржинальность, %", "Валовая прибыль / выручка × 100%."),
        Markup => ("Наценка, %", "Валовая прибыль / стоимость закупки × 100%."),
        Sales => (
            "Сумма, ₽",
            "Продажи по строкам связанных заказов на дату реализации.",
        ),
        _ => anyhow::bail!("Неизвестный показатель"),
    };
    let by_qty = has(
        q,
        &[
            "по количеств",
            "по штук",
            "по единиц",
            "ходов",
            "популярн",
            "чаще",
        ],
    ) || (has(q, &["количеств", "штук", "единиц"])
        && !has(q, &["по сумм", "по выруч", "по стоимост"]));
    let (dimension, key, name, catalog) = if by_org(q) {
        (
            "Организация",
            "r.Организация_Key",
            "d.Description",
            ORGANIZATIONS,
        )
    } else if q.semantic.group == crate::Group::Customer
        || has(
            q,
            &[
                "по клиент",
                "по контрагент",
                "топ клиент",
                "топ контрагент",
                "покупателям",
            ],
        )
    {
        (
            "Контрагент",
            "r.Контрагент_Key",
            "d.Description",
            "Catalog_Контрагенты",
        )
    } else if has(q, &["по менеджер", "по сотрудник", "топ менеджер"])
    {
        ("Менеджер", "o.Менеджер_Key", "d.Description", EMPLOYEES)
    } else if has(q, &["по склад", "каждом склад"]) {
        ("Склад", "l.Склад_Key", "d.Description", WAREHOUSES)
    } else if has(
        q,
        &["по групп", "по категор", "категори", "группам", "топ групп"],
    ) && q.group.is_none()
    {
        ("Группа", "i.Группа", "i.Группа", "")
    } else if has(
        q,
        &[
            "по товар",
            "по номенклатур",
            "топ товар",
            "рейтинг товар",
            "какие товар",
            "какой товар",
        ],
    ) || (op == Sales && (q.group.is_none() || q.limit.is_some()))
    {
        ("Товар", "i.Ref_Key", "i.Description", "")
    } else {
        ("", "''", "''", "")
    };
    let grouped = !dimension.is_empty();
    let lines = matches!(op, Profit | Margin | Markup | Sales)
        || q.product.is_some()
        || q.group.is_some()
        || q.warehouse.is_some()
        || q.semantic.scenario.is_some()
        || matches!(dimension, "Товар" | "Группа" | "Склад");
    let ordered = lines || q.order.is_some() || q.employee.is_some() || catalog == EMPLOYEES;
    let compare = q.periods_for(orig_op).len() > 1 || bucket != "''";
    let show_doc_count = op == Revenue && q.is_count(Revenue);
    let mut fact = LocalFact::table(&["Период"], &[REALIZATIONS]);
    let main_unit = match op {
        Margin | Markup => crate::ColumnUnit::Percent,
        Sales if by_qty => crate::ColumnUnit::Quantity,
        _ => crate::ColumnUnit::Rubles,
    };
    let delta_unit = if op == Margin {
        crate::ColumnUnit::PercentPoints
    } else {
        crate::ColumnUnit::Text
    };
    fact.column_units.push(crate::ColumnUnit::Text);
    if grouped {
        fact.columns.push(dimension.into());
        fact.column_units.push(crate::ColumnUnit::Text);
    }
    fact.metric = Some(fact.columns.len() + usize::from(op == Sales && by_qty));
    fact.columns.push(title.into());
    fact.column_units.push(main_unit);
    if show_doc_count {
        fact.columns.push("Количество реализаций".into());
        fact.column_units.push(crate::ColumnUnit::Count);
    }
    if op == Sales {
        fact.columns.push("Количество".into());
        fact.column_units.push(crate::ColumnUnit::Quantity);
    }
    if compare {
        fact.columns.push(format!("Изменение ({title})"));
        fact.column_units.push(delta_unit);
    }
    let cost = q.semantic.cost && op == Profit;
    if cost {
        fact.columns.push("Себестоимость, ₽".into());
        fact.column_units.push(crate::ColumnUnit::Rubles);
        if compare {
            fact.columns.push("Изменение (себестоимость, ₽)".into());
            fact.column_units.push(crate::ColumnUnit::Text);
        }
    }

    // Keep header measures independent of the number of order lines.
    let mut joins = String::new();
    let mut predicates = active(db, REALIZATIONS, "r").await?;
    let mut fields = "CAST(r.СуммаДокумента AS TEXT) amount";
    if ordered {
        fact.sources.push(ORDERS.into());
        joins.push_str(&format!(" JOIN {ORDERS} o ON o.Ref_Key=r.ЗаказКлиента_Key"));
        predicates.push_str(&active(db, ORDERS, "o").await?);
        predicates
            .push_str(" AND (?5 IS NULL OR o.Number=?5) AND (?6 IS NULL OR o.Менеджер_Key=?6)");
    }
    if lines {
        fact.sources.extend([LINES.into(), ITEMS.into()]);
        joins.push_str(&format!(
            " JOIN {LINES} l ON l.Ref_Key=o.Ref_Key JOIN {ITEMS} i ON i.Ref_Key=l.Номенклатура_Key"
        ));
        predicates.push_str(&active(db, LINES, "l").await?);
        predicates.push_str(&active(db, ITEMS, "i").await?);
        predicates.push_str(" AND (?7 IS NULL OR i.Ref_Key=?7) AND (?8 IS NULL OR i.Группа=?8) AND (?9 IS NULL OR l.Склад_Key=?9)");
        fields = "CAST(l.Сумма AS TEXT) amount, CAST(l.Количество AS TEXT) qty, NULLIF(TRIM(COALESCE(CAST(i.ЦенаЗакупки AS TEXT), '')), '') cost, CAST(i.Ref_Key AS TEXT) item_key";
    }
    if !catalog.is_empty() {
        fact.sources.push(catalog.into());
        joins.push_str(&format!(" LEFT JOIN {catalog} d ON d.Ref_Key={key}"));
        predicates.push_str(&active(db, catalog, "d").await?);
    }
    let sql = format!("SELECT CAST(r.Ref_Key AS TEXT) doc, CAST(r.Контрагент_Key AS TEXT) party, {bucket} period,
        CAST({key} AS TEXT) id, COALESCE(CAST({name} AS TEXT),'Не указан') label, {fields}
        FROM {REALIZATIONS} r {joins} WHERE substr(r.Date,1,10) BETWEEN ?1 AND ?2
        AND (?3 IS NULL OR r.Организация_Key=?3) AND (?4 IS NULL OR r.Контрагент_Key=?4) {predicates}");
    let mut previous = BTreeMap::new();
    let mut previous_cost = BTreeMap::new();
    let mut margins = Vec::new();
    let mut period_totals = BTreeMap::<(String, String), (String, Decimal, Decimal)>::new();
    let mut matched = 0;
    let mut group_parties = Vec::new();
    let mut null_cost_skus = std::collections::BTreeSet::<String>::new();
    let mut zero_cost_skus = std::collections::BTreeSet::<String>::new();
    let mut null_cost_lines: usize = 0;
    let mut zero_cost_lines: usize = 0;
    let mut total_cost_lines: usize = 0;
    let cohort = (q.semantic.revenue_cohort && orig_op != Revenue).then(|| {
        q.semantic
            .selected
            .iter()
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<_>>()
    });
    for (from, to) in periods(q, orig_op) {
        let mut query = sqlx::query(&sql)
            .bind(from)
            .bind(to)
            .bind(&q.org)
            .bind(&q.customer);
        if ordered {
            query = query.bind(&q.order).bind(&q.employee);
        }
        if lines {
            query = query.bind(&q.product).bind(&q.group).bind(&q.warehouse);
        }
        let mut totals = BTreeMap::<(String, String, String), Totals>::new();
        let mut linked = BTreeMap::<String, Decimal>::new();
        let reconcile = matches!(op, Profit | Margin | Markup)
            && (!grouped || dimension == "Контрагент")
            && q.product.is_none()
            && q.group.is_none()
            && q.warehouse.is_none()
            && q.order.is_none()
            && q.employee.is_none();
        for row in query.fetch_all(db).await? {
            let party: String = row.try_get("party")?;
            if cohort
                .as_ref()
                .is_some_and(|ids| !ids.contains(party.as_str()))
            {
                continue;
            }
            let key = (
                row.try_get("period")?,
                row.try_get("label")?,
                row.try_get("id")?,
            );
            let total = totals.entry(key).or_default();
            let row_amount = number(&row, "amount")?;
            if reconcile {
                *linked.entry(row.try_get("doc")?).or_default() += row_amount;
            }
            total.amount += row_amount;
            *total.parties.entry(party).or_default() += row_amount.abs();
            if op == Average || show_doc_count {
                total.documents.insert(row.try_get("doc")?);
            }
            if lines {
                let qty = number(&row, "qty")?;
                total.quantity += qty;
                if matches!(op, Profit | Margin | Markup)
                    || matches!(
                        q.semantic.scenario.as_ref().map(|s| &s.kind),
                        Some(crate::ScenarioKind::RateScenario { .. })
                    )
                {
                    total_cost_lines += 1;
                    let item_key: String = row.try_get("item_key")?;
                    match row.try_get::<Option<&str>, _>("cost")? {
                        None => {
                            null_cost_lines += 1;
                            null_cost_skus.insert(item_key);
                            fact.incomplete = true;
                        }
                        Some(raw_price) => {
                            if let Ok(price) = raw_price.parse::<Decimal>() {
                                if price <= Decimal::ZERO {
                                    zero_cost_lines += 1;
                                    zero_cost_skus.insert(item_key);
                                }
                                total.cost += qty * price;
                            } else {
                                null_cost_lines += 1;
                                null_cost_skus.insert(item_key);
                                fact.incomplete = true;
                            }
                        }
                    }
                }
            }
        }
        if reconcile {
            let mut headers=sqlx::query_as::<_,(String,String,String)>(&format!("SELECT CAST(r.Ref_Key AS TEXT), CAST(r.СуммаДокумента AS TEXT), CAST(r.Контрагент_Key AS TEXT)
                FROM {REALIZATIONS} r WHERE substr(r.Date,1,10) BETWEEN ?1 AND ?2
                AND (?3 IS NULL OR r.Организация_Key=?3) AND (?4 IS NULL OR r.Контрагент_Key=?4) {}",active(db,REALIZATIONS,"r").await?))
                .bind(from).bind(to).bind(&q.org).bind(&q.customer).fetch_all(db).await?;
            if let Some(ids) = &cohort {
                headers.retain(|(_, _, key)| ids.contains(key.as_str()));
            }
            if headers.len() != linked.len()
                || headers.iter().any(|(id, amount, _)| {
                    !linked.contains_key(id)
                        || linked.get(id) != amount.parse::<Decimal>().ok().as_ref()
                })
            {
                fact.incomplete = true;
            }
        }
        if totals.is_empty() && compare {
            previous.clear();
            previous_cost.clear();
        }
        let mut ranked = Vec::new();
        let mut customers = Vec::new();
        for ((period, label, id), total) in totals {
            let lbl = if period.is_empty() {
                period_label(q, orig_op, from, to)
            } else {
                period.clone()
            };
            if !grouped {
                let entry = period_totals
                    .entry((from.to_string(), to.to_string()))
                    .or_insert_with(|| (lbl.clone(), Decimal::ZERO, Decimal::ZERO));
                entry.1 += total.amount;
                entry.2 += total.cost;
            }
            let profit = total.amount - total.cost;
            let value = match op {
                Average => total
                    .amount
                    .checked_div(Decimal::from(total.documents.len() as u64)),
                Profit => Some(profit),
                Margin => (profit * Decimal::ONE_HUNDRED).checked_div(total.amount),
                Markup => (profit * Decimal::ONE_HUNDRED).checked_div(total.cost),
                _ => Some(total.amount),
            };
            let mut cells = vec![if period.is_empty() {
                period_label(q, orig_op, from, to)
            } else {
                period
            }];
            if grouped {
                cells.push(label);
            }
            cells.push(value.map_or_else(|| "не определено".into(), money));
            if show_doc_count {
                cells.push(total.documents.len().to_string());
            }
            if op == Sales {
                cells.push(total.quantity.normalize().to_string());
            }
            if compare {
                cells.push(match (previous.insert(id.clone(), value), value) {
                    (Some(Some(before)), Some(now)) if op == Margin => {
                        change(before, now).replacen(" (", " п.п. (", 1)
                    }
                    (Some(Some(before)), Some(now)) => change(before, now),
                    _ => "—".into(),
                });
            }
            if cost {
                cells.push(money(total.cost));
                if compare {
                    cells.push(
                        previous_cost
                            .insert(id.clone(), total.cost)
                            .map_or_else(|| "—".into(), |before| change(before, total.cost)),
                    );
                }
            }
            if op == Margin && !grouped {
                margins.push((cells[0].clone(), value));
            }
            group_parties.push(total.parties);
            if dimension == "Контрагент" && !compare {
                if let Some(n) = value {
                    customers.push((id, n, cells));
                } else {
                    fact.incomplete = true;
                }
                continue;
            }
            ranked.push((
                if op == Sales && by_qty {
                    Some(total.quantity)
                } else {
                    value
                },
                cells,
            ));
        }
        if dimension == "Контрагент" && !compare {
            let unit = if matches!(op, Margin | Markup) {
                crate::plan::Unit::Percent
            } else {
                crate::plan::Unit::Rubles
            };
            let default =
                (!q.semantic.revenue_cohort || op == Revenue).then_some(crate::Sort::Desc);
            let result = crate::plan::rank(q, unit, customers, default)?;
            matched += result.selection.matched;
            fact.selection = Some(result.selection);
            fact.rows.extend(result.values);
            continue;
        }
        matched += ranked.len();
        if grouped {
            ranked.sort_by(|a, b| {
                a.1[0].cmp(&b.1[0]).then(if q.semantic.ascending() {
                    a.0.cmp(&b.0)
                } else {
                    b.0.cmp(&a.0)
                })
            });
            if let Some(n) = q.limit {
                ranked.truncate(n);
            }
        }
        fact.rows.extend(ranked.into_iter().map(|(_, cells)| cells));
    }
    let has_pii_scope = q.customer.is_some()
        || q.employee.is_some()
        || q.order.is_some()
        || matches!(dimension, "Контрагент" | "Менеджер");
    let has_narrow_filter = q.org.is_some()
        || q.customer.is_some()
        || q.employee.is_some()
        || q.order.is_some()
        || q.product.is_some()
        || q.periods_for(orig_op).iter().any(|(a, b)| a == b);
    fact.disclosure =
        crate::aggregate_disclosure(op, q, &group_parties, has_pii_scope, has_narrow_filter);
    fact.matched = Some(matched);
    if lines && matches!(op, Profit | Margin | Markup) {
        fact.derived_values
            .insert("null_cost_lines".into(), null_cost_lines.to_string());
        fact.derived_values
            .insert("null_cost_skus".into(), null_cost_skus.len().to_string());
        fact.derived_values
            .insert("zero_cost_lines".into(), zero_cost_lines.to_string());
        fact.derived_values
            .insert("zero_cost_skus".into(), zero_cost_skus.len().to_string());
        fact.derived_values
            .insert("total_cost_lines".into(), total_cost_lines.to_string());
    }
    if fact.incomplete {
        fact.rows.clear();
        let audit_detail = if null_cost_lines > 0 {
            format!(
                " Обнаружены строки без закупочной цены (NULL): {} строк по {} позициям номенклатуры (нулевых цен: {} строк / {} SKU).",
                null_cost_lines,
                null_cost_skus.len(),
                zero_cost_lines,
                zero_cost_skus.len()
            )
        } else {
            String::new()
        };
        fact.answer = format!(
            "{title}: недостаточно данных о связанных строках или закупочных ценах.{audit_detail}"
        );
        fact.warnings.push(fact.answer.clone());
    } else {
        summary(&mut fact, definition);
        // Header-only metrics do not inspect purchase prices and would report false zeroes.
        if q.semantic.cost_price_audit && op == Profit {
            let cat_rows = sqlx::query(&format!(
                "SELECT NULLIF(TRIM(COALESCE(CAST(ЦенаЗакупки AS TEXT), '')), '') cost FROM {ITEMS} i WHERE 1=1 {}",
                active(db, ITEMS, "i").await?
            ))
            .fetch_all(db)
            .await?;
            let (mut ok_sku, mut zero_sku, mut null_sku) = (0usize, 0usize, 0usize);
            for r in cat_rows {
                match r.try_get::<Option<&str>, _>("cost")? {
                    None => null_sku += 1,
                    Some(v) => match v.parse::<Decimal>() {
                        Ok(d) if d > Decimal::ZERO => ok_sku += 1,
                        Ok(_) => zero_sku += 1,
                        Err(_) => null_sku += 1,
                    },
                }
            }
            fact.derived_values
                .insert("catalog_ok_cost_skus".into(), ok_sku.to_string());
            fact.derived_values
                .insert("catalog_zero_cost_skus".into(), zero_sku.to_string());
            fact.derived_values
                .insert("catalog_null_cost_skus".into(), null_sku.to_string());
            fact.answer.push_str(&format!(
                "\nАудит закупочных цен ({ITEMS}): заполненных (>0): {ok_sku}, нулевых (0): {zero_sku}, отсутствующих (NULL): {null_sku}. По строкам реализаций: нулевых {zero_cost_lines} ({} SKU), отсутствующих {null_cost_lines} ({} SKU).",
                zero_cost_skus.len(),
                null_cost_skus.len()
            ));
        }
        if compare && !grouped && q.semantic.explain && op == Margin {
            fact.answer = match margins.as_slice() {
                [(a, Some(x)), (b, Some(y))] if x == y => format!(
                    "Эффективность одинакова: доля валовой прибыли в выручке за {a} и {b} совпадает."
                ),
                [(a, Some(x)), (b, Some(y))] => format!(
                    "Эффективнее {}: на каждый рубль выручки получено больше валовой прибыли (разница {} п.п.). Это сравнение валовой, а не чистой рентабельности.",
                    if x > y { a } else { b },
                    money((x - y).abs())
                ),
                _ => "Недостаточно данных для сравнения эффективности по валовой рентабельности."
                    .into(),
            };
        }
        if !grouped {
            apply_accounting_expressions(q, &mut fact, &period_totals)?;
        }
    }
    Ok(fact)
}

fn apply_accounting_expressions(
    q: &Request,
    fact: &mut LocalFact,
    period_totals: &BTreeMap<(String, String), (String, Decimal, Decimal)>,
) -> Result<()> {
    use crate::expr::{Expr, ExprEnv, MetricRef, ScopeLevel, eval};
    if q.semantic.unit_ratio.is_none()
        && !matches!(
            q.semantic.scenario.as_ref().map(|s| &s.kind),
            Some(
                crate::ScenarioKind::MarginCounterfactual { .. }
                    | crate::ScenarioKind::RateScenario { .. }
            )
        )
    {
        return Ok(());
    }
    let mut notes = Vec::new();

    if let Some(ratio) = &q.semantic.unit_ratio {
        let tgt_key = match q.semantic.scenario.as_ref().map(|s| &s.kind) {
            Some(crate::ScenarioKind::MarginCounterfactual {
                target_period: Some(tp),
                ..
            }) => Some(tp),
            _ => None,
        };
        let target = tgt_key
            .and_then(|k| period_totals.get(k))
            .or_else(|| period_totals.values().last());
        if let Some((lbl, rev, cost)) = target {
            if rev.is_zero() {
                fact.warnings.push(
                    "Невозможно рассчитать себестоимость на единицу выручки при нулевой выручке."
                        .into(),
                );
            } else {
                let mut env = ExprEnv::default();
                env.set(MetricRef::Cost, ScopeLevel::Population, *cost);
                env.set(MetricRef::Revenue, ScopeLevel::Population, *rev);
                let per_val = eval(
                    &Expr::Ratio {
                        num: Box::new(Expr::Metric(MetricRef::Cost, ScopeLevel::Population)),
                        den: Box::new(Expr::Metric(MetricRef::Revenue, ScopeLevel::Population)),
                        per: ratio.per,
                    },
                    &env,
                )?;
                let formatted = money(per_val);
                let col_name = format!(
                    "Себестоимость на {} ₽ {}, ₽",
                    ratio.per.normalize(),
                    ratio.base_label
                );
                fact.columns.push(col_name);
                fact.column_units.push(crate::ColumnUnit::Rubles);
                for row in &mut fact.rows {
                    if row.first().is_some_and(|c| c == lbl) {
                        row.push(formatted.clone());
                    } else {
                        row.push("—".into());
                    }
                }
                fact.derived_values
                    .insert("unit_ratio_cost".into(), formatted.clone());
                notes.push(format!(
                    "За {lbl} на каждые {} ₽ {} приходилось {formatted} ₽ себестоимости (выручка: {} ₽, себестоимость: {} ₽).",
                    ratio.per.normalize(),
                    ratio.base_label,
                    money(*rev),
                    money(*cost)
                ));
            }
        }
    }

    if let Some(crate::ScenarioSpec {
        kind:
            crate::ScenarioKind::MarginCounterfactual {
                metric,
                target_period,
                ref_period,
            },
    }) = &q.semantic.scenario
    {
        let tgt = target_period
            .as_ref()
            .and_then(|k| period_totals.get(k))
            .or_else(|| period_totals.values().last());
        let rfp = ref_period
            .as_ref()
            .and_then(|k| period_totals.get(k))
            .or_else(|| {
                let vals: Vec<_> = period_totals.values().collect();
                (vals.len() >= 2).then_some(vals[0])
            });
        match (tgt, rfp) {
            (Some((t_lbl, t_rev, t_cost)), Some((r_lbl, r_rev, r_cost)))
                if !t_rev.is_zero() && !r_rev.is_zero() =>
            {
                let t_profit = *t_rev - *t_cost;
                let r_profit = *r_rev - *r_cost;
                let r_margin_ratio = r_profit / *r_rev;
                let r_margin_pct = r_margin_ratio * Decimal::ONE_HUNDRED;
                let t_margin_pct = (t_profit / *t_rev) * Decimal::ONE_HUNDRED;
                let mut env = ExprEnv::default();
                env.set(MetricRef::Revenue, ScopeLevel::Population, *t_rev);
                env.set(MetricRef::Profit, ScopeLevel::Population, t_profit);
                match metric {
                    crate::CounterfactualTarget::ProfitAtRefMargin => {
                        let projected = eval(
                            &Expr::ScenarioProjection {
                                base: Box::new(Expr::Metric(
                                    MetricRef::Revenue,
                                    ScopeLevel::Population,
                                )),
                                factor: r_margin_ratio,
                                label: r_lbl.clone(),
                            },
                            &env,
                        )?;
                        let r_cost_ratio = *r_cost / *r_rev;
                        let projected_cost = *t_rev * r_cost_ratio;
                        let r_cost_pct = r_cost_ratio * Decimal::ONE_HUNDRED;
                        let t_cost_pct = (*t_cost / *t_rev) * Decimal::ONE_HUNDRED;
                        let delta = projected - t_profit;
                        let cost_delta = projected_cost - *t_cost;
                        fact.derived_values
                            .insert("counterfactual_profit".into(), money(projected));
                        fact.derived_values
                            .insert("counterfactual_cost".into(), money(projected_cost));
                        fact.derived_values
                            .insert("ref_cost_pct".into(), money(r_cost_pct));
                        fact.derived_values
                            .insert("actual_cost_pct".into(), money(t_cost_pct));
                        fact.derived_values
                            .insert("ref_margin_pct".into(), money(r_margin_pct));
                        fact.derived_values
                            .insert("actual_margin_pct".into(), money(t_margin_pct));
                        fact.derived_values
                            .insert("counterfactual_delta".into(), money(delta));
                        notes.push(format!(
                            "При сохранении структуры затрат и маржи периода {r_lbl} (доля себестоимости {}%, маржа {}%) гипотетическая себестоимость за {t_lbl} составила бы {} ₽ (факт: {} ₽, отклонение: {:+} ₽; факт доли затрат: {}%), а валовая прибыль — {} ₽ (факт: {} ₽, отклонение: {:+} ₽).",
                            money(r_cost_pct),
                            money(r_margin_pct),
                            money(projected_cost),
                            money(*t_cost),
                            crate::expr::round2(cost_delta),
                            money(t_cost_pct),
                            money(projected),
                            money(t_profit),
                            crate::expr::round2(delta)
                        ));
                    }
                    crate::CounterfactualTarget::RevenueForRefProfit => {
                        if t_profit <= Decimal::ZERO {
                            fact.warnings.push(
                                "Невозможно оценить необходимую выручку при неположительной марже целевого периода."
                                    .into(),
                            );
                        } else {
                            let t_margin_ratio = t_profit / *t_rev;
                            let needed_rev = r_profit / t_margin_ratio;
                            fact.derived_values
                                .insert("needed_revenue".into(), money(needed_rev));
                            notes.push(format!(
                                "Для получения прибыли периода {r_lbl} ({} ₽) при марже {t_lbl} ({}%) потребовалась бы выручка {} ₽.",
                                money(r_profit),
                                money(t_margin_pct),
                                money(needed_rev)
                            ));
                        }
                    }
                }
            }
            _ => {
                fact.warnings.push(
                    "Недостаточно данных по базовому или целевому периоду для контрфактического расчёта."
                        .into(),
                );
            }
        }
    }

    if let Some(crate::ScenarioSpec {
        kind:
            crate::ScenarioKind::RateScenario {
                variants,
                compare_alternatives: _,
            },
    }) = &q.semantic.scenario
    {
        if !fact.incomplete
            && period_totals.len() == 1
            && let Some((lbl, base_rev, base_cost)) = period_totals.values().next()
            && *base_rev > Decimal::ZERO
        {
            let base_profit = *base_rev - *base_cost;
            let base_margin_pct = (base_profit * Decimal::ONE_HUNDRED).checked_div(*base_rev);
            fact.derived_values
                .insert("baseline_revenue".into(), money(*base_rev));
            fact.derived_values
                .insert("baseline_cost".into(), money(*base_cost));
            fact.derived_values
                .insert("baseline_profit".into(), money(base_profit));
            if let Some(bm) = base_margin_pct {
                fact.derived_values
                    .insert("baseline_margin_pct".into(), money(bm));
            }
            fact.derived_values
                .insert("rate_scenario_expected".into(), variants.len().to_string());

            let fmt_pct = |d: Decimal| -> String {
                let p = (d * Decimal::ONE_HUNDRED).normalize();
                if p.is_zero() {
                    "без изменений (0%)".into()
                } else {
                    format!("{:+}%", p)
                }
            };
            let mut computed = 0usize;
            let mut first_profit = None;
            let mut best: Option<(usize, Decimal, Option<Decimal>)> = None;
            let mut tied = false;
            for (idx, v) in variants.iter().enumerate() {
                let proj_rev = *base_rev * (Decimal::ONE + v.sales_delta);
                let proj_cost = *base_cost * (Decimal::ONE + v.cost_delta);
                if proj_rev <= Decimal::ZERO || proj_cost < Decimal::ZERO {
                    fact.warnings
                        .push("Сценарий даёт недопустимую отрицательную или нулевую базу.".into());
                    continue;
                }
                let proj_profit = proj_rev - proj_cost;
                let first = *first_profit.get_or_insert(proj_profit);
                if idx == 1 {
                    fact.derived_values.insert(
                        "rate_scenario_gap".into(),
                        money((proj_profit - first).abs()),
                    );
                }
                let profit_delta = proj_profit - base_profit;
                let proj_margin_pct = (proj_profit / proj_rev) * Decimal::ONE_HUNDRED;
                let prefix = format!("scenario_{idx}");
                fact.derived_values
                    .insert(format!("{prefix}_revenue"), money(proj_rev));
                fact.derived_values
                    .insert(format!("{prefix}_cost"), money(proj_cost));
                fact.derived_values
                    .insert(format!("{prefix}_profit"), money(proj_profit));
                fact.derived_values
                    .insert(format!("{prefix}_delta"), money(profit_delta));
                fact.derived_values
                    .insert(format!("{prefix}_margin_pct"), money(proj_margin_pct));
                if let Some(bm) = base_margin_pct {
                    fact.derived_values.insert(
                        format!("{prefix}_margin_delta_pp"),
                        money(proj_margin_pct - bm),
                    );
                }
                if idx == 0 {
                    fact.derived_values
                        .insert("projected_revenue".into(), money(proj_rev));
                    fact.derived_values
                        .insert("projected_cost".into(), money(proj_cost));
                    fact.derived_values
                        .insert("counterfactual_profit".into(), money(proj_profit));
                    fact.derived_values
                        .insert("counterfactual_delta".into(), money(profit_delta));
                    fact.derived_values
                        .insert("projected_margin_pct".into(), money(proj_margin_pct));
                }
                computed += 1;
                match best {
                    None => best = Some((idx, proj_profit, Some(proj_margin_pct))),
                    Some((_, best_p, _)) if proj_profit > best_p => {
                        best = Some((idx, proj_profit, Some(proj_margin_pct)));
                        tied = false;
                    }
                    Some((_, best_p, _)) if proj_profit == best_p => {
                        tied = true;
                    }
                    _ => {}
                }
                notes.push(format!(
                    "Сценарий {} ({lbl}, выручка: {}, затраты: {}): прогнозная выручка — {} ₽, себестоимость — {} ₽, валовая прибыль — {} ₽ (отклонение: {:+} ₽), маржинальность — {}%.",
                    idx + 1,
                    fmt_pct(v.sales_delta),
                    fmt_pct(v.cost_delta),
                    money(proj_rev),
                    money(proj_cost),
                    money(proj_profit),
                    crate::expr::round2(profit_delta),
                    money(proj_margin_pct),
                ));
            }
            fact.derived_values
                .insert("rate_scenario_count".into(), computed.to_string());
            if variants.len() >= 2 && computed == variants.len() {
                if tied {
                    fact.derived_values
                        .insert("rate_scenario_winner".into(), "tie".into());
                    notes.push(
                        "Сравнение альтернатив: оба сценария дают одинаковую валовую прибыль. Разница: 0.00 ₽."
                            .into(),
                    );
                } else if let Some((win_idx, win_p, _)) = best {
                    fact.derived_values
                        .insert("rate_scenario_winner".into(), win_idx.to_string());
                    notes.push(format!(
                        "Сравнение альтернатив: выгоднее сценарий {} с прогнозной прибылью {} ₽. Разница: {} ₽.",
                        win_idx + 1,
                        money(win_p),
                        fact.derived_values["rate_scenario_gap"]
                    ));
                }
            }
        } else {
            fact.warnings.push(
                "Недостаточно данных по базовому периоду для расчёта сценарного прогноза.".into(),
            );
        }
    }

    if !notes.is_empty() {
        fact.answer = format!("{}\n{}", fact.answer, notes.join("\n"));
    }
    Ok(())
}

async fn payroll(db: &SqlitePool, q: &Request) -> Result<LocalFact> {
    let mut fact = LocalFact::table(&["Период"], &[PAYROLL]);
    let mut join = String::new();
    let mut group = "'' id, '' label";
    let by_employee = has(
        q,
        &[
            "по сотрудник",
            "каждому",
            "каждого",
            "сотрудникам",
            "по людям",
            "по работник",
            "кто ",
            "у кого",
            "сравни сотрудник",
        ],
    ) || q.limit.is_some();
    if by_org(q) || by_employee {
        let (table, key, label) = if by_org(q) {
            (ORGANIZATIONS, "Организация_Key", "Организация")
        } else {
            (EMPLOYEES, "Сотрудник_Key", "Сотрудник")
        };
        fact.sources.push(table.into());
        fact.columns.push(label.into());
        group = "CAST(d.Ref_Key AS TEXT) id, d.Description label";
        join = format!(
            " JOIN {table} d ON d.Ref_Key=r.{key} {}",
            active(db, table, "d").await?
        );
    }
    let bucket = bucket(q, Payroll).replace("r.Date", "r.Период");
    let compare = q.periods_for(Payroll).len() > 1 || bucket != "''";
    let titles = ["Начислено, ₽", "НДФЛ, ₽", "К выплате, ₽"];
    let metric = if has(q, &["на руки", "к выплат"]) {
        2
    } else if q.text.contains("ндфл") {
        1
    } else {
        0
    };
    fact.metric = Some(fact.columns.len() + metric);
    fact.columns.extend(titles.map(str::to_owned));
    if compare {
        fact.columns.push(format!("Изменение ({})", titles[metric]));
    }
    let sql = format!(
        "SELECT {bucket} period, {group}, CAST(r.Сотрудник_Key AS TEXT) party, CAST(r.Начислено AS TEXT) gross,
        CAST(r.НДФЛ AS TEXT) tax, CAST(r.КВыплате AS TEXT) net FROM {PAYROLL} r {join}
        WHERE substr(r.Период,1,10) BETWEEN ?1 AND ?2 AND (?3 IS NULL OR r.Организация_Key=?3)
        AND (?4 IS NULL OR r.Сотрудник_Key=?4) {}",
        active(db, PAYROLL, "r").await?
    );
    let mut previous = BTreeMap::new();
    let mut group_parties = Vec::new();
    for (from, to) in periods(q, Payroll) {
        let mut totals =
            BTreeMap::<(String, String, String), ([Decimal; 3], BTreeMap<String, Decimal>)>::new();
        let rows = sqlx::query(&sql)
            .bind(from)
            .bind(to)
            .bind(&q.org)
            .bind(&q.employee)
            .fetch_all(db)
            .await?;
        for row in rows {
            let key = (
                row.try_get("period")?,
                row.try_get("label")?,
                row.try_get("id")?,
            );
            let (total, parties) = totals.entry(key).or_default();
            let row_gross = number(&row, "gross")?;
            total[0] += row_gross;
            total[1] += number(&row, "tax")?;
            total[2] += number(&row, "net")?;
            let party: String = row.try_get("party")?;
            *parties.entry(party).or_default() += row_gross.abs();
        }
        let mut ranked = Vec::new();
        for ((period, label, id), (total, parties)) in totals {
            let mut cells = vec![if period.is_empty() {
                period_label(q, Payroll, from, to)
            } else {
                period
            }];
            if !join.is_empty() {
                cells.push(label);
            }
            cells.extend(total.map(money));
            let value = total[metric];
            if compare {
                cells.push(
                    previous
                        .insert(id, value)
                        .map_or_else(|| "—".into(), |before| change(before, value)),
                );
            }
            group_parties.push(parties);
            ranked.push((value, cells));
        }
        ranked.sort_by(|a, b| a.1[0].cmp(&b.1[0]).then(b.0.cmp(&a.0)));
        if let Some(n) = q.limit {
            ranked.truncate(n);
        }
        fact.rows.extend(ranked.into_iter().map(|(_, cells)| cells));
    }
    fact.disclosure = crate::aggregate_disclosure(
        Payroll,
        q,
        &group_parties,
        q.employee.is_some() || by_employee,
        q.org.is_some() || q.employee.is_some(),
    );
    summary(
        &mut fact,
        "Фактические начисления по периоду начисления. ФОТ — сумма начисленного до НДФЛ.",
    );
    Ok(fact)
}

async fn inventory(db: &SqlitePool, q: &Request, shortage: bool) -> Result<LocalFact> {
    if !shortage
        && (q.org.is_some() || q.customer.is_some() || q.employee.is_some() || q.order.is_some())
    {
        return Ok(LocalFact::clarify(
            "В регистре нет разбивки по организациям, клиентам или заказам. Показать общий остаток по складам?",
        ));
    }
    let mut fact = LocalFact::table(
        &["На конец дня", "Склад", "Товар", "Остаток"],
        &[STOCK, ITEMS, WAREHOUSES],
    );
    let mut movements = format!(
        "SELECT a.Склад_Key, a.Номенклатура_Key, a.RecordType kind,
        CAST(a.Количество AS TEXT) qty FROM {STOCK} a WHERE substr(a.Period,1,10)<=?1 {}",
        active(db, STOCK, "a").await?
    );
    if shortage {
        fact.sources
            .extend([ORDERS.into(), LINES.into(), REALIZATIONS.into()]);
        fact.columns
            .extend(["Потребность".into(), "К закупке".into()]);
        // Union movements with demand instead of multiplying movements by open lines.
        movements.push_str(&format!(
            " UNION ALL SELECT l.Склад_Key, l.Номенклатура_Key, 'Demand',
            CAST(l.Количество AS TEXT) FROM {ORDERS} o JOIN {LINES} l ON l.Ref_Key=o.Ref_Key
            WHERE substr(o.Date,1,10)<=?1 {} {}
            AND o.Статус NOT IN ('Отменен','Отменён','Закрыт','Выполнен','Отгружен')
            AND NOT EXISTS (SELECT 1 FROM {REALIZATIONS} r WHERE r.ЗаказКлиента_Key=o.Ref_Key
                AND substr(r.Date,1,10)<=?1 {})
            AND (?5 IS NULL OR o.Организация_Key=?5) AND (?6 IS NULL OR o.Контрагент_Key=?6)
            AND (?7 IS NULL OR o.Менеджер_Key=?7) AND (?8 IS NULL OR o.Number=?8)",
            active(db, ORDERS, "o").await?,
            active(db, LINES, "l").await?,
            active(db, REALIZATIONS, "r").await?
        ));
    }
    let sql = format!(
        "SELECT CAST(w.Ref_Key AS TEXT) warehouse, CAST(i.Ref_Key AS TEXT) product,
        w.Description place, i.Description item, m.kind, m.qty FROM ({movements}) m
        JOIN {ITEMS} i ON i.Ref_Key=m.Номенклатура_Key JOIN {WAREHOUSES} w ON w.Ref_Key=m.Склад_Key
        WHERE (?2 IS NULL OR w.Ref_Key=?2) AND (?3 IS NULL OR i.Ref_Key=?3)
        AND (?4 IS NULL OR i.Группа=?4) AND i.Группа!='Услуги' {} {}",
        active(db, ITEMS, "i").await?,
        active(db, WAREHOUSES, "w").await?
    );
    let today = q.today.to_string();
    let mut definition = if shortage {
        "К закупке — положительная разница потребности и общего остатка по товару на каждом складе. Учитываются открытые заказы без проведённой реализации по текущему статусу, без услуг и страхового запаса."
    } else {"Остаток на конец дня: приход минус расход."}.to_owned();
    let inv_op = if shortage { Shortage } else { Stock };
    for (_, end) in periods(q, inv_op) {
        let day = if q.periods_for(inv_op).is_empty() {
            today.as_str()
        } else {
            end
        };
        let mut query = sqlx::query(&sql)
            .bind(day)
            .bind(&q.warehouse)
            .bind(&q.product)
            .bind(&q.group);
        if shortage {
            query = query
                .bind(&q.org)
                .bind(&q.customer)
                .bind(&q.employee)
                .bind(&q.order);
        }
        let mut balances = BTreeMap::<(String, String, String, String), (Decimal, Decimal)>::new();
        for row in query.fetch_all(db).await? {
            let key = (
                row.try_get("place")?,
                row.try_get("item")?,
                row.try_get("warehouse")?,
                row.try_get("product")?,
            );
            let (on_hand, need) = balances.entry(key).or_default();
            let qty = number(&row, "qty")?;
            match row.try_get::<&str, _>("kind")? {
                "Receipt" => *on_hand += qty,
                "Expense" => *on_hand -= qty,
                "Demand" => *need += qty,
                _ => anyhow::bail!("Неизвестный вид движения"),
            }
        }
        let mut rows = Vec::new();
        for ((place, item, warehouse, product), (on_hand, need)) in balances {
            if q.semantic.exclude_warehouse.as_ref() == Some(&warehouse)
                || shortage && (need <= Decimal::ZERO || need <= on_hand)
            {
                continue;
            }
            let mut cells = vec![day.into(), place, item, on_hand.normalize().to_string()];
            if shortage {
                cells.extend([
                    need.normalize().to_string(),
                    (need - on_hand).normalize().to_string(),
                ]);
            }
            rows.push((
                format!("{}:{warehouse}{product}", warehouse.len()),
                if shortage { need - on_hand } else { on_hand },
                cells,
            ));
        }
        let count_only = !shortage
            && !q.ops.contains(&Shortage)
            && q.product.is_none()
            && (q.is_count(Stock)
                || (q.semantic.goals.count && has(q, &["позици", "наименован", "видов", "товар"])))
            && q.limit.is_none()
            && !q.semantic.goals.selected_sum
            && !has(
                q,
                &[
                    "список",
                    "таблиц",
                    "какие",
                    "каких",
                    "перечисли",
                    "покажи позиц",
                    "выведи позиц",
                    "не хват",
                    "закуп",
                ],
            );
        let ranked = crate::plan::rank(
            q,
            crate::plan::Unit::Quantity,
            rows,
            (shortage || q.limit.is_some()).then_some(crate::Sort::Desc),
        )?;
        *fact.matched.get_or_insert(0) += ranked.selection.matched;
        let sum = ranked.selection.matched_sum;
        let matched_day = ranked.selection.matched;
        if q.periods_for(inv_op).len() <= 1 {
            fact.selection = Some(ranked.selection);
        }
        if !shortage && q.product.is_some() {
            definition.push_str(&format!(" Всего на {day}: {}.", sum.normalize()));
        }
        if count_only {
            fact.columns = vec![
                "Дата".into(),
                "Количество позиций".into(),
                "Суммарный остаток".into(),
            ];
            fact.column_units = vec![
                crate::ColumnUnit::Text,
                crate::ColumnUnit::Count,
                crate::ColumnUnit::Quantity,
            ];
            fact.rows.push(vec![
                day.into(),
                matched_day.to_string(),
                sum.normalize().to_string(),
            ]);
            fact.metric = Some(1);
        } else {
            fact.column_units = if shortage {
                vec![
                    crate::ColumnUnit::Text,
                    crate::ColumnUnit::Text,
                    crate::ColumnUnit::Text,
                    crate::ColumnUnit::Quantity,
                    crate::ColumnUnit::Quantity,
                    crate::ColumnUnit::Quantity,
                ]
            } else {
                vec![
                    crate::ColumnUnit::Text,
                    crate::ColumnUnit::Text,
                    crate::ColumnUnit::Text,
                    crate::ColumnUnit::Quantity,
                ]
            };
            fact.rows.extend(ranked.values);
        }
    }
    fact.disclosure = crate::DisclosureMeta {
        is_aggregate: true,
        min_group_size: fact.matched.unwrap_or(fact.rows.len()),
        max_contributor_share: None,
        has_narrow_filter: q.warehouse.is_some()
            || q.product.is_some()
            || q.org.is_some()
            || q.customer.is_some()
            || q.order.is_some(),
        has_pii_scope: q.customer.is_some() || q.order.is_some(),
        scope_key: Some(crate::ScopeFingerprint::new(
            if shortage { Shortage } else { Stock },
            q,
        )),
    };
    if fact.metric.is_none() {
        fact.metric = Some(if shortage { 5 } else { 3 });
    }
    if !shortage && q.semantic.filtered() {
        let shown_count = if fact
            .columns
            .get(1)
            .is_some_and(|c| c == "Количество позиций")
        {
            fact.matched.unwrap_or(0)
        } else {
            fact.rows.len()
        };
        definition = format!(
            "Найдено позиций: {} (товар на конкретном складе). Показано: {}.",
            fact.matched.unwrap_or(0),
            shown_count
        );
    }
    summary(&mut fact, &definition);
    Ok(fact)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(text: &str) -> Request {
        Request {
            semantic: Default::default(),
            text: text.into(),
            raw: crate::Sensitive::new(text.into()),
            ops: vec![],
            categories: vec![],
            today: "2025-02-01".parse().unwrap(),
            periods: vec![("2025-01-01".into(), "2025-01-31".into())],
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

    async fn database(sql: &str) -> Result<SqlitePool> {
        let db = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await?;
        sqlx::raw_sql(sql).execute(&db).await?;
        Ok(db)
    }

    const SALES: &str = "
        CREATE TABLE Document_РеализацияТоваровУслуг(Ref_Key, Date, Posted, DeletionMark,
            ЗаказКлиента_Key, Организация_Key, Контрагент_Key, СуммаДокумента);
        INSERT INTO Document_РеализацияТоваровУслуг VALUES
            ('r1','2025-01-31T23:59:59',1,0,'o1','a','c','110.10'),
            ('r2','2025-01-01',1,0,'o2','b','c','0.20'),
            ('r3','2025-01-31',0,0,'o3','a','c',900),
            ('r4','2025-01-31',1,1,'o4','a','c',900),
            ('r5','2025-02-01',1,0,'o5','a','c',100);";

    const LINES: &str = "
        CREATE TABLE Document_ЗаказКлиента(Ref_Key, Number, Date, Posted, DeletionMark,
            Статус, Организация_Key, Контрагент_Key, Менеджер_Key);
        INSERT INTO Document_ЗаказКлиента VALUES
            ('o1','001','2024-12-01',1,0,'Закрыт','a','c','m'),
            ('o2','002','2024-12-01',1,0,'Закрыт','b','c','m');
        CREATE TABLE Catalog_Номенклатура(Ref_Key, Description, Группа, ЦенаЗакупки, DeletionMark);
        INSERT INTO Catalog_Номенклатура VALUES
            ('p','Тест','Товары','15.025',0),('s','Работа','Услуги',0,0),('x','Удалён','Товары',1,1);
        CREATE TABLE Document_ЗаказКлиента_Товары(Ref_Key, Номенклатура_Key, Склад_Key, Количество, Сумма);
        INSERT INTO Document_ЗаказКлиента_Товары VALUES
            ('o1','p','w',2,'60.10'),('o1','s','',1,50),('o2','s','',3,'0.20'),('o1','x','w',100,999);";

    #[tokio::test]
    async fn profit_and_ratios_use_linked_lines_and_sales_rank_numerically() -> Result<()> {
        let db = database(&format!("{SALES}{LINES}")).await?;
        let mut q = request("валовая прибыль");
        assert!(run(&db, &q, Profit).await?.answer.contains("80.25"));
        assert!(run(&db, &q, Revenue).await?.answer.contains("110.30"));
        q.text = "топ товаров по количеству".into();
        q.limit = Some(1);
        let sales = run(&db, &q, Sales).await?;
        assert_eq!(sales.rows.len(), 1);
        assert!(sales.rows[0].contains(&"Работа".to_string()));
        q.text = "по сумме".into();
        assert!(run(&db, &q, Sales).await?.rows[0].contains(&"Тест".to_string()));
        q.product = Some("p".into());
        assert!(run(&db, &q, Margin).await?.answer.contains("50.00"));
        assert!(run(&db, &q, Markup).await?.answer.contains("100.00"));
        q.product = None;
        q.group = Some("Услуги".into());
        assert!(run(&db, &q, Markup).await?.answer.contains("не определено"));
        q.warehouse = Some("w".into());
        let n:i64=sqlx::query_scalar("SELECT count(*) FROM Document_ЗаказКлиента_Товары l JOIN Catalog_Номенклатура i ON i.Ref_Key=l.Номенклатура_Key WHERE i.Группа='Услуги' AND l.Склад_Key='w'").fetch_one(&db).await?;
        assert_eq!(n, 0);
        assert!(run(&db, &q, Revenue).await?.rows.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn empty_period_is_not_a_zero_amount() -> Result<()> {
        let db = database(SALES).await?;
        let today = "2026-01-01".parse()?;
        for text in [
            "Оборот за май 2030",
            "Выручка за 2031 год",
            "Средний чек за ноябрь 2035",
        ] {
            let q = crate::parse(text.into(), today);
            assert_eq!(run(&db, &q, q.ops[0]).await?.matched, Some(0));
        }
        sqlx::query("UPDATE Document_РеализацияТоваровУслуг SET СуммаДокумента=0 WHERE Date LIKE '2025-01%'").execute(&db).await?;
        let q = crate::parse("Выручка за январь и февраль 2025 года".into(), today);
        let f = run(&db, &q, Revenue).await?;
        assert_eq!(f.rows[0][1], "0.00");
        assert!(f.rows[1][2].contains("не определён"));
        Ok(())
    }

    #[tokio::test]
    async fn revenue_uses_posted_headers_and_inclusive_dates() -> Result<()> {
        let db = database(SALES).await?;
        let mut q = request("выручка");
        assert!(run(&db, &q, Revenue).await?.answer.contains("110.30"));
        assert!(run(&db, &q, Average).await?.answer.contains("55.15"));
        q.org = Some("a".into());
        assert!(run(&db, &q, Revenue).await?.answer.contains("110.10"));
        q.periods.push(("2025-02-01".into(), "2025-02-28".into()));
        let comparison = run(&db, &q, Trend).await?;
        assert_eq!(comparison.rows.len(), 2);
        assert!(comparison.answer.contains("-10.10"));
        Ok(())
    }

    #[tokio::test]
    async fn stock_uses_all_movements_to_end_of_day_and_shortage_is_per_warehouse() -> Result<()> {
        let db = database(&format!("{SALES}{LINES}
            CREATE TABLE Catalog_Склады(Ref_Key,Description);
            INSERT INTO Catalog_Склады VALUES ('w','Первый'),('z','Второй');
            CREATE TABLE AccumulationRegister_ТоварыНаСкладах(Period,RecordType,Номенклатура_Key,Склад_Key,Количество);
            INSERT INTO AccumulationRegister_ТоварыНаСкладах VALUES
                ('2024-12-01','Receipt','p','w',4),('2025-01-31 23:59:59','Expense','p','w','1.25'),
                ('2025-01-31','Receipt','p','z',40),('2025-02-01','Receipt','p','w',90);
            INSERT INTO Document_ЗаказКлиента VALUES
                ('new','003','2025-01-01',1,0,'Открыт','a','c','m'),
                ('void','004','2025-01-01',0,0,'Открыт','a','c','m');
            INSERT INTO Document_ЗаказКлиента_Товары VALUES
                ('new','p','w',3,90),('new','p','w',2,60),('new','s','',9,90),('void','p','w',100,1);")).await?;
        let mut q = request("остатки по складам");
        let stock = run(&db, &q, Stock).await?;
        assert_eq!(stock.rows.len(), 2);
        assert!(stock.answer.contains("2.75"));
        let shortage = run(&db, &q, Shortage).await?;
        assert_eq!(shortage.rows.len(), 1);
        assert_eq!(shortage.rows[0].last().unwrap(), "2.25");
        q.warehouse = Some("z".into());
        assert!(run(&db, &q, Shortage).await?.rows.is_empty());
        q.warehouse = Some("w".into());
        q.periods.clear();
        assert!(run(&db, &q, Stock).await?.answer.contains("92.75"));
        sqlx::raw_sql("INSERT INTO Catalog_Склады VALUES ('third','Третий');
        INSERT INTO AccumulationRegister_ТоварыНаСкладах VALUES
        ('2025-02-01','Expense','p','w',92.75),('2025-02-01','Expense','p','z',30),('2025-02-01','Expense','p','third',1);").execute(&db).await?;
        let q = crate::parse("Остатки меньше 10 по возрастанию".into(), q.today);
        let f = run(&db, &q, Stock).await?;
        assert_eq!(
            f.rows.iter().map(|r| r[3].as_str()).collect::<Vec<_>>(),
            ["-1", "0"]
        );
        Ok(())
    }

    #[tokio::test]
    async fn payroll_uses_accruals_without_flags_or_catalog_salary() -> Result<()> {
        let db = database("
            CREATE TABLE Catalog_Сотрудники(Ref_Key,Description,Оклад);
            INSERT INTO Catalog_Сотрудники VALUES ('e','Первый',999),('f','Второй',900);
            CREATE TABLE Document_НачислениеЗарплаты(Период,Организация_Key,Сотрудник_Key,Начислено,НДФЛ,КВыплате);
            INSERT INTO Document_НачислениеЗарплаты VALUES
                ('2025-01-01','a','e',100,13,87),('2025-01-01','b','f',200,26,174),
                ('2025-02-01','a','e',120,16,104);").await?;
        let mut q = request("зарплата по сотрудникам");
        let pay = run(&db, &q, Payroll).await?;
        assert_eq!(pay.rows.len(), 2);
        assert!(pay.rows[0].contains(&"Второй".to_string()));
        q.text = "фот".into();
        assert!(run(&db, &q, Payroll).await?.answer.contains("300.00"));
        q.org = Some("a".into());
        q.employee = Some("e".into());
        q.periods.push(("2025-02-01".into(), "2025-02-28".into()));
        let pay = run(&db, &q, Payroll).await?;
        assert!(pay.answer.contains("87.00"));
        assert!(pay.answer.contains("16.00"));
        assert!(pay.answer.contains("104.00"));
        assert!(pay.answer.contains("20.00"));
        Ok(())
    }
}

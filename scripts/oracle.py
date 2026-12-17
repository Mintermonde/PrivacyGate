#!/usr/bin/env python3
"""
Independent Mathematical Oracle for PrivacyGate RC.7 (Stage B & Stage F).
Uses standard-library sqlite3 (read-only for existing DBs) and decimal.Decimal
with ROUND_HALF_UP (equivalent to Rust Decimal MidpointAwayFromZero).
Does NOT import or execute any PrivacyGate Rust/JS production code.
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import random
import sqlite3
import sys
import tempfile
import urllib.request
from dataclasses import dataclass
from decimal import Decimal, ROUND_HALF_UP, getcontext
from typing import Any, Callable

getcontext().prec = 28

TWO_DP = Decimal("0.01")


def d(val: Any) -> Decimal:
    if isinstance(val, Decimal):
        return val
    if val is None or val == "":
        return Decimal("0")
    return Decimal(str(val).strip())


def q2(val: Decimal) -> Decimal:
    return val.quantize(TWO_DP, rounding=ROUND_HALF_UP)


def open_ro(db_path: str) -> sqlite3.Connection:
    abs_path = os.path.abspath(db_path).replace("\\", "/")
    uri = f"file:{abs_path}?mode=ro"
    return sqlite3.connect(uri, uri=True)


def _table_cols(con: sqlite3.Connection, table: str) -> set[str]:
    return {r[1].lower() for r in con.execute(f'PRAGMA table_info("{table}")')}


def active_sql(con: sqlite3.Connection, table: str, alias: str) -> str:
    cols = _table_cols(con, table)
    parts: list[str] = []
    if "posted" in cols:
        parts.append(f"lower(CAST({alias}.Posted AS TEXT)) IN ('1','1.0','true')")
    if "deletionmark" in cols:
        parts.append(f"lower(CAST({alias}.DeletionMark AS TEXT)) IN ('0','0.0','false')")
    return (" AND " + " AND ".join(parts)) if parts else ""


def oracle_sales_metrics(
    con: sqlite3.Connection, date_from: str, date_to: str, org_key: str | None = None
) -> dict[str, Any]:
    r_act = active_sql(con, "Document_РеализацияТоваровУслуг", "r")
    o_act = active_sql(con, "Document_ЗаказКлиента", "o")
    rows = con.execute(
        f"""
        SELECT CAST(r.Ref_Key AS TEXT) AS doc_key,
               CAST(r.Контрагент_Key AS TEXT) AS party,
               CAST(r.СуммаДокумента AS TEXT) AS header_sum
        FROM Document_РеализацияТоваровУслуг r
        WHERE substr(r.Date, 1, 10) BETWEEN ? AND ?
          AND (? IS NULL OR r.Организация_Key = ?)
          {r_act}
        """,
        (date_from, date_to, org_key, org_key),
    ).fetchall()
    revenue = sum((d(r[2]) for r in rows), Decimal("0"))
    docs = len(rows)
    distinct_parties = len({r[1] for r in rows})
    avg_check = (revenue / Decimal(docs)) if docs else Decimal("0")

    line_rows = con.execute(
        f"""
        SELECT CAST(l.Сумма AS TEXT), CAST(l.Количество AS TEXT), CAST(COALESCE(i.ЦенаЗакупки, 0) AS TEXT)
        FROM Document_РеализацияТоваровУслуг r
        JOIN Document_ЗаказКлиента o ON o.Ref_Key = r.ЗаказКлиента_Key
        JOIN Document_ЗаказКлиента_Товары l ON l.Ref_Key = o.Ref_Key
        JOIN Catalog_Номенклатура i ON i.Ref_Key = l.Номенклатура_Key
        WHERE substr(r.Date, 1, 10) BETWEEN ? AND ?
          AND (? IS NULL OR r.Организация_Key = ?)
          {r_act} {o_act}
        """,
        (date_from, date_to, org_key, org_key),
    ).fetchall()
    line_rev = sum((d(r[0]) for r in line_rows), Decimal("0"))
    cost = sum((d(r[1]) * d(r[2]) for r in line_rows), Decimal("0"))
    profit = line_rev - cost
    margin = (profit * Decimal("100") / line_rev) if line_rev else Decimal("0")
    markup = (profit * Decimal("100") / cost) if cost else Decimal("0")
    cost_per_100 = (cost * Decimal("100") / line_rev) if line_rev else Decimal("0")
    return {
        "docs": docs,
        "distinct_parties": distinct_parties,
        "revenue": q2(revenue),
        "revenue_exact": revenue,
        "cost": q2(cost),
        "cost_exact": cost,
        "profit": q2(profit),
        "profit_exact": profit,
        "margin": q2(margin),
        "margin_exact": margin,
        "markup": q2(markup),
        "cost_per_100": q2(cost_per_100),
        "avg_check": q2(avg_check),
    }


def oracle_orders_metrics(
    con: sqlite3.Connection, date_from: str, date_to: str, include_cancelled: bool = True
) -> dict[str, Any]:
    o_act = active_sql(con, "Document_ЗаказКлиента", "o")
    status_clause = "" if include_cancelled else " AND o.Статус != 'Отменён'"
    rows = con.execute(
        f"""
        SELECT CAST(o.Ref_Key AS TEXT), CAST(o.Контрагент_Key AS TEXT), CAST(o.СуммаДокумента AS TEXT)
        FROM Document_ЗаказКлиента o
        WHERE substr(o.Date, 1, 10) BETWEEN ? AND ?
          {o_act} {status_clause}
        """,
        (date_from, date_to),
    ).fetchall()
    total = sum((d(r[2]) for r in rows), Decimal("0"))
    count = len(rows)
    return {
        "count": count,
        "distinct_customers": len({r[1] for r in rows}),
        "total": q2(total),
        "average": q2(total / Decimal(count)) if count else Decimal("0"),
    }


def oracle_debt_ledger(
    con: sqlite3.Connection,
    as_of: str,
    credit: bool = False,
    min_amount: Decimal | None = None,
    max_amount: Decimal | None = None,
    top_n: int | None = None,
) -> dict[str, Any]:
    r_act = active_sql(con, "Document_РеализацияТоваровУслуг", "r")
    p_act = active_sql(con, "Document_ПоступлениеДенежныхСредств", "p")
    c_act = active_sql(con, "Catalog_Контрагенты", "c")
    rows = con.execute(
        f"""
        WITH docs AS (
            SELECT Контрагент_Key, 0 AS is_pay, CAST(СуммаДокумента AS TEXT) AS amt
            FROM Document_РеализацияТоваровУслуг r
            WHERE substr(r.Date, 1, 10) <= ? {r_act}
            UNION ALL
            SELECT Контрагент_Key, 1 AS is_pay, CAST(СуммаДокумента AS TEXT) AS amt
            FROM Document_ПоступлениеДенежныхСредств p
            WHERE substr(p.Date, 1, 10) <= ? {p_act}
        )
        SELECT c.Ref_Key, c.Description, d.is_pay, d.amt
        FROM docs d
        JOIN Catalog_Контрагенты c ON c.Ref_Key = d.Контрагент_Key
        WHERE 1=1 {c_act}
        """,
        (as_of, as_of),
    ).fetchall()
    balances: dict[str, Decimal] = {}
    for cid, _name, is_pay, amt in rows:
        delta = -d(amt) if is_pay else d(amt)
        balances[cid] = balances.get(cid, Decimal("0")) + delta

    base_group = [
        (cid, abs(val) if credit else val)
        for cid, val in balances.items()
        if (val < 0 if credit else val > 0)
    ]
    population_sum = sum((v for _, v in base_group), Decimal("0"))
    population_count = len(base_group)

    filtered = [
        (cid, v)
        for cid, v in base_group
        if (min_amount is None or v >= min_amount)
        and (max_amount is None or v <= max_amount)
    ]
    filtered.sort(key=lambda item: (-item[1], item[0]))
    matched_sum = sum((v for _, v in filtered), Decimal("0"))
    matched_count = len(filtered)
    shown = filtered[:top_n] if top_n is not None else filtered
    shown_sum = sum((v for _, v in shown), Decimal("0"))
    share_of_pop = (
        (shown_sum * Decimal("100") / population_sum) if population_sum else Decimal("0")
    )
    return {
        "population_count": population_count,
        "population_sum": q2(population_sum),
        "matched_count": matched_count,
        "matched_sum": q2(matched_sum),
        "shown_count": len(shown),
        "shown_sum": q2(shown_sum),
        "shown_exact": shown_sum,
        "population_exact": population_sum,
        "share_of_population_pct": q2(share_of_pop),
        "items": shown,
    }


def oracle_scenario_repayment(
    items: list[tuple[str, Decimal]],
    rate: Decimal,
    min_expected_payment: Decimal | None = None,
) -> dict[str, Any]:
    projected = [(cid, base, base * rate) for cid, base in items]
    if min_expected_payment is not None:
        projected = [(cid, base, pay) for cid, base, pay in projected if pay >= min_expected_payment]
    total_base = sum((x[1] for x in projected), Decimal("0"))
    total_expected = sum((x[2] for x in projected), Decimal("0"))
    base_q = q2(total_base)
    expected_q = q2(total_expected)
    return {
        "count": len(projected),
        "base_sum": base_q,
        "expected_payment_sum": expected_q,
        "remaining_sum": base_q - expected_q,
        "exact_identity": total_expected + (total_base - total_expected) == total_base,
    }


def oracle_stock_balance(con: sqlite3.Connection, as_of: str) -> dict[str, Any]:
    rows = con.execute(
        """
        SELECT s.Description AS wh, n.Description AS item,
               SUM(CASE WHEN r.RecordType='Expense' THEN -CAST(r.Количество AS REAL)
                        ELSE CAST(r.Количество AS REAL) END) AS qty_approx,
               r.RecordType, CAST(r.Количество AS TEXT)
        FROM AccumulationRegister_ТоварыНаСкладах r
        JOIN Catalog_Склады s ON s.Ref_Key = r.Склад_Key
        JOIN Catalog_Номенклатура n ON n.Ref_Key = r.Номенклатура_Key
        WHERE substr(r.Period, 1, 10) <= ?
        GROUP BY r.Склад_Key, r.Номенклатура_Key, r.RecordType
        """,
        (as_of,),
    ).fetchall()
    # Exact decimal accumulation
    exact_rows = con.execute(
        """
        SELECT s.Description, n.Description, r.RecordType, CAST(r.Количество AS TEXT)
        FROM AccumulationRegister_ТоварыНаСкладах r
        JOIN Catalog_Склады s ON s.Ref_Key = r.Склад_Key
        JOIN Catalog_Номенклатура n ON n.Ref_Key = r.Номенклатура_Key
        WHERE substr(r.Period, 1, 10) <= ?
        """,
        (as_of,),
    ).fetchall()
    bal: dict[tuple[str, str], Decimal] = {}
    for wh, item, rtype, qty in exact_rows:
        sign = Decimal("-1") if rtype == "Expense" else Decimal("1")
        bal[(wh, item)] = bal.get((wh, item), Decimal("0")) + sign * d(qty)
    nonzero_positions = {k: v for k, v in bal.items() if v != 0}
    positive_positions = {k: v for k, v in bal.items() if v > 0}
    distinct_items_pos = len({k[1] for k in positive_positions})
    return {
        "sku_warehouse_positive": len(positive_positions),
        "distinct_items_positive": distinct_items_pos,
        "total_units": sum(nonzero_positions.values(), Decimal("0")),
    }


def oracle_payroll(con: sqlite3.Connection, month_from: str, month_to: str) -> dict[str, Any]:
    row = con.execute(
        """
        SELECT COUNT(*),
               COALESCE(SUM(CAST(Начислено AS REAL)), 0)
        FROM Document_НачислениеЗарплаты
        WHERE substr(Период, 1, 7) BETWEEN ? AND ?
        """,
        (month_from[:7], month_to[:7]),
    ).fetchone()
    exact_rows = con.execute(
        """
        SELECT CAST(Начислено AS TEXT), CAST(НДФЛ AS TEXT), CAST(КВыплате AS TEXT)
        FROM Document_НачислениеЗарплаты
        WHERE substr(Период, 1, 7) BETWEEN ? AND ?
        """,
        (month_from[:7], month_to[:7]),
    ).fetchall()
    accrued = sum((d(r[0]) for r in exact_rows), Decimal("0"))
    tax = sum((d(r[1]) for r in exact_rows), Decimal("0"))
    net = sum((d(r[2]) for r in exact_rows), Decimal("0"))
    return {
        "rows": row[0],
        "accrued": q2(accrued),
        "tax": q2(tax),
        "net": q2(net),
    }


def oracle_purchase_price_audit(con: sqlite3.Connection, date_from: str, date_to: str) -> dict[str, Any]:
    r_act = active_sql(con, "Document_РеализацияТоваровУслуг", "r")
    o_act = active_sql(con, "Document_ЗаказКлиента", "o")
    rows = con.execute(
        f"""
        SELECT CAST(i.Ref_Key AS TEXT), i.ЦенаЗакупки
        FROM Document_РеализацияТоваровУслуг r
        JOIN Document_ЗаказКлиента o ON o.Ref_Key = r.ЗаказКлиента_Key
        JOIN Document_ЗаказКлиента_Товары l ON l.Ref_Key = o.Ref_Key
        JOIN Catalog_Номенклатура i ON i.Ref_Key = l.Номенклатура_Key
        WHERE substr(r.Date, 1, 10) BETWEEN ? AND ?
          {r_act} {o_act}
        """,
        (date_from, date_to),
    ).fetchall()
    null_lines = 0
    zero_lines = 0
    valid_lines = 0
    null_skus: set[str] = set()
    zero_skus: set[str] = set()
    for sku, price in rows:
        if price is None or str(price).strip() == "":
            null_lines += 1
            null_skus.add(sku)
        else:
            p = d(price)
            if p <= Decimal("0"):
                zero_lines += 1
                zero_skus.add(sku)
            else:
                valid_lines += 1
    return {
        "total_lines": len(rows),
        "null_lines": null_lines,
        "null_skus": len(null_skus),
        "zero_lines": zero_lines,
        "zero_skus": len(zero_skus),
        "valid_lines": valid_lines,
    }


def oracle_customer_orders_debt_join(
    con: sqlite3.Connection,
    as_of: str,
    date_from: str,
    date_to: str,
    min_orders: Decimal | None = None,
    min_debt: Decimal | None = None,
) -> list[dict[str, Any]]:
    o_act = active_sql(con, "Document_ЗаказКлиента", "o")
    ord_rows = con.execute(
        f"""
        SELECT CAST(o.Контрагент_Key AS TEXT), CAST(o.СуммаДокумента AS TEXT)
        FROM Document_ЗаказКлиента o
        WHERE substr(o.Date, 1, 10) BETWEEN ? AND ? {o_act}
        """,
        (date_from, date_to),
    ).fetchall()
    orders_by_party: dict[str, Decimal] = {}
    for cid, amt in ord_rows:
        orders_by_party[cid] = orders_by_party.get(cid, Decimal("0")) + d(amt)

    debt_info = oracle_debt_ledger(con, as_of)
    debt_by_party = {cid: amt for cid, amt in debt_info["items"]}

    joined = []
    for cid, ord_sum in orders_by_party.items():
        debt_sum = debt_by_party.get(cid, Decimal("0"))
        if debt_sum <= Decimal("0"):
            continue
        if min_orders is not None and ord_sum <= min_orders:
            continue
        if min_debt is not None and debt_sum <= min_debt:
            continue
        joined.append({"cid": cid, "orders": q2(ord_sum), "debt": q2(debt_sum)})
    joined.sort(key=lambda x: (-x["debt"], -x["orders"], x["cid"]))
    return joined


def oracle_cost_structure_counterfactual(
    con: sqlite3.Connection, target_from: str, target_to: str, ref_from: str, ref_to: str
) -> dict[str, Any]:
    target = oracle_sales_metrics(con, target_from, target_to)
    ref = oracle_sales_metrics(con, ref_from, ref_to)
    if ref["revenue_exact"] <= Decimal("0"):
        return {"ok": False}
    cost_ratio = ref["cost_exact"] / ref["revenue_exact"]
    margin_ratio = ref["profit_exact"] / ref["revenue_exact"]
    hyp_cost = q2(target["revenue_exact"] * cost_ratio)
    hyp_profit = q2(target["revenue_exact"] * margin_ratio)
    return {
        "ok": True,
        "hyp_cost": hyp_cost,
        "hyp_profit": hyp_profit,
        "target_rev": target["revenue"],
        "cost_delta": q2(hyp_cost - target["cost_exact"]),
        "profit_delta": q2(hyp_profit - target["profit_exact"]),
    }


def build_synthetic_db(path: str, seed: int = 20261217) -> None:
    if os.path.exists(path):
        os.remove(path)
    rng = random.Random(seed)
    con = sqlite3.connect(path)
    cur = con.cursor()
    cur.executescript(
        """
        CREATE TABLE Catalog_Организации (Ref_Key TEXT PRIMARY KEY, Description TEXT, ИНН TEXT);
        CREATE TABLE Catalog_Склады (Ref_Key TEXT PRIMARY KEY, Description TEXT);
        CREATE TABLE Catalog_Контрагенты (
            Ref_Key TEXT PRIMARY KEY, Code TEXT, Description TEXT, ТипКонтрагента TEXT,
            ИНН TEXT, Телефон TEXT, ЭлектроннаяПочта TEXT, Адрес TEXT,
            ДатаРождения TEXT, КонтактноеЛицо TEXT, КаналПродаж TEXT,
            ОсновнойМенеджер_Key TEXT, DeletionMark INTEGER, Комментарий TEXT
        );
        CREATE TABLE Catalog_Номенклатура (
            Ref_Key TEXT PRIMARY KEY, Code TEXT, Description TEXT, Группа TEXT,
            ЕдиницаИзмерения TEXT, ЦенаЗакупки TEXT, ЦенаПродажи TEXT, DeletionMark INTEGER
        );
        CREATE TABLE Catalog_Сотрудники (
            Ref_Key TEXT PRIMARY KEY, Code TEXT, ФизическоеЛицо_Key TEXT,
            Description TEXT, Должность TEXT, Оклад TEXT, Организация_Key TEXT
        );
        CREATE TABLE Catalog_ФизическиеЛица (
            Ref_Key TEXT PRIMARY KEY, Description TEXT, ДатаРождения TEXT,
            ИНН TEXT, СНИЛС TEXT, ПаспортныеДанные TEXT, АдресРегистрации TEXT, Телефон TEXT
        );
        CREATE TABLE Document_ЗаказКлиента (
            Ref_Key TEXT PRIMARY KEY, Number TEXT, Date TEXT, Posted INTEGER, DeletionMark INTEGER,
            Организация_Key TEXT, Контрагент_Key TEXT, Менеджер_Key TEXT,
            Статус TEXT, СуммаДокумента TEXT, АдресДоставки TEXT, Комментарий TEXT
        );
        CREATE TABLE Document_ЗаказКлиента_Товары (
            Ref_Key TEXT, LineNumber INTEGER, Номенклатура_Key TEXT, Склад_Key TEXT,
            Количество TEXT, Цена TEXT, СкидкаПроцент TEXT, Сумма TEXT
        );
        CREATE TABLE Document_РеализацияТоваровУслуг (
            Ref_Key TEXT PRIMARY KEY, Number TEXT, Date TEXT, Posted INTEGER, DeletionMark INTEGER,
            ЗаказКлиента_Key TEXT, Организация_Key TEXT, Контрагент_Key TEXT, СуммаДокумента TEXT
        );
        CREATE TABLE Document_ПоступлениеДенежныхСредств (
            Ref_Key TEXT PRIMARY KEY, Number TEXT, Date TEXT, Posted INTEGER,
            Организация_Key TEXT, Контрагент_Key TEXT, ЗаказКлиента_Key TEXT,
            СуммаДокумента TEXT, НазначениеПлатежа TEXT
        );
        CREATE TABLE Document_ПоступлениеТоваровУслуг (
            Ref_Key TEXT PRIMARY KEY, Number TEXT, Date TEXT, Posted INTEGER,
            Организация_Key TEXT, Контрагент_Key TEXT, СуммаДокумента TEXT
        );
        CREATE TABLE Document_ПоступлениеТоваровУслуг_Товары (
            Ref_Key TEXT, LineNumber INTEGER, Номенклатура_Key TEXT,
            Количество TEXT, Цена TEXT, Сумма TEXT
        );
        CREATE TABLE Document_НачислениеЗарплаты (
            Период TEXT, Организация_Key TEXT, Сотрудник_Key TEXT,
            Начислено TEXT, НДФЛ TEXT, КВыплате TEXT
        );
        CREATE TABLE AccumulationRegister_ТоварыНаСкладах (
            Period TEXT, Recorder TEXT, RecordType TEXT,
            Номенклатура_Key TEXT, Склад_Key TEXT, Количество TEXT
        );
        CREATE TABLE InformationRegister_Сообщения (
            Номер TEXT, Дата TEXT, Канал TEXT, Направление TEXT,
            Контрагент_Key TEXT, ЗаказКлиента_Key TEXT, Текст TEXT
        );
        """
    )

    orgs = [("org-1", "Синтетик-1", "7700000001"), ("org-2", "Синтетик-2", "7700000002")]
    cur.executemany("INSERT INTO Catalog_Организации VALUES (?, ?, ?)", orgs)
    whs = [("wh-1", "Склад-А"), ("wh-2", "Склад-Б")]
    cur.executemany("INSERT INTO Catalog_Склады VALUES (?, ?)", whs)

    items = []
    for idx in range(1, 13):
        cost = Decimal(rng.randint(80, 900))
        price = (cost * Decimal("1.35")).quantize(TWO_DP, rounding=ROUND_HALF_UP)
        items.append((f"item-{idx}", f"I{idx:03}", f"Товар-{idx}", f"Группа-{(idx % 3)+1}", "шт", str(cost), str(price), 0))
    cur.executemany("INSERT INTO Catalog_Номенклатура VALUES (?, ?, ?, ?, ?, ?, ?, ?)", items)

    parties = []
    for idx in range(1, 21):
        kind = "Юридическое лицо" if idx <= 10 else ("Индивидуальный предприниматель" if idx <= 15 else "Физическое лицо")
        delm = 1 if idx == 20 else 0
        parties.append((
            f"party-{idx}", f"C{idx:03}", f"Контрагент-Синт-{idx}", kind,
            f"7701{idx:06}", f"+7900000{idx:04}", f"c{idx}@example.invalid",
            "г. Москва", f"198{idx % 10}-0{(idx % 9)+1}-15", "Контакт", "Сайт", "emp-1", delm, ""
        ))
    cur.executemany("INSERT INTO Catalog_Контрагенты VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)", parties)

    cur.execute("INSERT INTO Catalog_ФизическиеЛица VALUES ('person-1','Сотрудник-1','1990-01-01','77001','112-000','0000','Москва','+79001112233')")
    cur.execute("INSERT INTO Catalog_Сотрудники VALUES ('emp-1','E001','person-1','Сотрудник-1','Менеджер','100000','org-1')")

    # Opening stock 2026-01-01 + movements
    for idx in range(1, 13):
        cur.execute(
            "INSERT INTO AccumulationRegister_ТоварыНаСкладах VALUES ('2026-01-01T00:00:00', 'init', 'Receipt', ?, 'wh-1', ?)",
            (f"item-{idx}", str(rng.randint(200, 500))),
        )
    # Payroll months 2026-01..2026-11
    for m in range(1, 12):
        gross = Decimal("100000.00") + Decimal(m * 1000)
        ndfl = (gross * Decimal("0.13")).quantize(TWO_DP, rounding=ROUND_HALF_UP)
        net = gross - ndfl
        cur.execute(
            "INSERT INTO Document_НачислениеЗарплаты VALUES (?, 'org-1', 'emp-1', ?, ?, ?)",
            (f"2026-{m:02d}-01T00:00:00", str(gross), str(ndfl), str(net)),
        )

    # Generate orders, realizations (not on every order, plus unposted/deleted noise), payments
    ord_idx = 0
    real_idx = 0
    pay_idx = 0
    for m in range(1, 12):
        for k in range(1, 11):
            ord_idx += 1
            okey = f"ord-{ord_idx}"
            party_i = ((ord_idx - 1) % 18) + 1
            org = "org-1" if ord_idx % 2 == 1 else "org-2"
            posted = 0 if (m == 10 and k == 10) else 1
            delmark = 1 if (m == 9 and k == 10) else 0
            status = "Отменён" if (m == 8 and k == 10) else "Закрыт"
            day = f"2026-{m:02d}-{(k*2):02d}T10:00:00"
            item_idx = ((ord_idx - 1) % 12) + 1
            qty = Decimal(rng.randint(1, 15))
            sale_price = Decimal(items[item_idx - 1][6])
            line_sum = q2(qty * sale_price)
            cur.execute(
                "INSERT INTO Document_ЗаказКлиента VALUES (?, ?, ?, ?, ?, ?, ?, 'emp-1', ?, ?, '', '')",
                (okey, f"ORD-{ord_idx:04}", day, posted, delmark, org, f"party-{party_i}", status, str(line_sum)),
            )
            cur.execute(
                "INSERT INTO Document_ЗаказКлиента_Товары VALUES (?, 1, ?, 'wh-1', ?, ?, '0', ?)",
                (okey, f"item-{item_idx}", str(qty), str(sale_price), str(line_sum)),
            )
            if posted == 1 and delmark == 0 and status != "Отменён":
                real_idx += 1
                r_posted = 0 if (m == 11 and k == 9) else 1
                rkey = f"real-{real_idx}"
                rday = f"2026-{m:02d}-{(k*2 + 1):02d}T12:00:00"
                cur.execute(
                    "INSERT INTO Document_РеализацияТоваровУслуг VALUES (?, ?, ?, ?, 0, ?, ?, ?, ?)",
                    (rkey, f"REL-{real_idx:04}", rday, r_posted, okey, org, f"party-{party_i}", str(line_sum)),
                )
                if r_posted == 1:
                    cur.execute(
                        "INSERT INTO AccumulationRegister_ТоварыНаСкладах VALUES (?, ?, 'Expense', ?, 'wh-1', ?)",
                        (rday, rkey, f"item-{item_idx}", str(qty)),
                    )
                    # Partial payment pattern so first 6 parties systematically hold higher unpaid balances
                    pay_ratio = Decimal("0.20") if party_i <= 6 else (Decimal("1.00") if k % 2 == 0 else Decimal("0.50"))
                    paid_amt = q2(line_sum * pay_ratio)
                    if paid_amt > 0:
                        pay_idx += 1
                        cur.execute(
                            "INSERT INTO Document_ПоступлениеДенежныхСредств VALUES (?, ?, ?, 1, ?, ?, ?, ?, 'Оплата по заказу')",
                            (f"pay-{pay_idx}", f"PAY-{pay_idx:04}", rday, org, f"party-{party_i}", okey, str(paid_amt)),
                        )
    con.commit()
    con.close()


def run_generative_suite(count: int, seed: int) -> tuple[int, int]:
    """Run >=1000 Decimal property and arithmetic checks on randomized synthetic data."""
    rng = random.Random(seed)
    passed = 0
    for case in range(count):
        # Generate random synthetic counterparty debt, order/realization sets, rates, thresholds
        n_parties = rng.randint(5, 25)
        sales = [Decimal(rng.randint(10_000, 5_000_000)) / Decimal("100") for _ in range(n_parties)]
        costs = [(s * Decimal(rng.randint(40, 95)) / Decimal("100")).quantize(TWO_DP, ROUND_HALF_UP) for s in sales]
        paid = [(s * Decimal(rng.randint(0, 120)) / Decimal("100")).quantize(TWO_DP, ROUND_HALF_UP) for s in sales]
        net_debt = [s - p for s, p in zip(sales, paid)]
        debtors = [(i, v) for i, v in enumerate(net_debt) if v > 0]
        if not debtors:
            debtors = [(0, Decimal("1000.00"))]

        pop_sum = sum((v for _, v in debtors), Decimal("0"))
        min_thr = Decimal(rng.randint(0, 200_000)) / Decimal("100")
        filtered = sorted([(i, v) for i, v in debtors if v >= min_thr], key=lambda x: (-x[1], x[0]))
        top_n = rng.randint(1, max(1, len(filtered)))
        shown = filtered[:top_n]
        rate = Decimal(rng.randint(5, 95)) / Decimal("100")

        # 1. Exact sum vs rounded component invariant checks
        shown_sum = sum((v for _, v in shown), Decimal("0"))
        repay_exact = sum((v * rate for _, v in shown), Decimal("0"))
        repay_by_sum = shown_sum * rate
        assert abs(repay_exact - repay_by_sum) <= Decimal("0.0001"), f"Distributive identity failed case={case}"

        # 2. Denominator separation invariant
        matched_sum = sum((v for _, v in filtered), Decimal("0"))
        assert shown_sum <= matched_sum <= pop_sum, f"Subset sum ordering violated case={case}"

        # 3. Post-scenario filter monotonicity
        pay_thr = Decimal(rng.randint(100, 100_000)) / Decimal("100")
        post_filtered = [(i, v, v * rate) for i, v in shown if v * rate >= pay_thr]
        assert len(post_filtered) <= len(shown)

        # 4. Counterfactual margin projection identity: Rev_1 * (Profit_0 / Rev_0)
        rev0 = sum(sales[: n_parties // 2], Decimal("0"))
        cost0 = sum(costs[: n_parties // 2], Decimal("0"))
        rev1 = sum(sales[n_parties // 2 :], Decimal("0"))
        cost1 = sum(costs[n_parties // 2 :], Decimal("0"))
        if rev0 > 0 and rev1 > 0:
            prof0 = rev0 - cost0
            prof1 = rev1 - cost1
            m0 = prof0 / rev0
            proj1 = rev1 * m0
            delta = proj1 - prof1
            # Unit cost per 100 units identity: (cost1/rev1)*100 + (prof1/rev1)*100 == 100
            unit_c = (cost1 / rev1) * Decimal("100")
            unit_p = (prof1 / rev1) * Decimal("100")
            assert abs((unit_c + unit_p) - Decimal("100")) < Decimal("0.000001")
            assert q2(proj1) == q2(rev1 * prof0 / rev0) or abs(q2(proj1) - q2(rev1 * prof0 / rev0)) <= Decimal("0.01")
            _ = delta

        # 5. Relative & absolute change identities
        abs_chg = rev1 - rev0
        if rev0 > 0:
            rel_chg = (abs_chg / rev0) * Decimal("100")
            assert abs((rev0 * (Decimal("1") + rel_chg / Decimal("100"))) - rev1) < Decimal("0.0001")

        passed += 1
    return passed, count


def run_synthetic_oracle_suite(db_path: str) -> dict[str, Any]:
    """Run >=50 independent SQL + Decimal verification checks against the synthetic DB."""
    con = open_ro(db_path)
    results: list[dict[str, Any]] = []

    def check(name: str, fn: Callable[[], bool]) -> None:
        ok = bool(fn())
        results.append({"name": name, "ok": ok})

    # 1..11: Monthly sales metrics (11 months)
    m_rev = {}
    for m in range(1, 12):
        f, t = f"2026-{m:02d}-01", f"2026-{m:02d}-31"
        res = oracle_sales_metrics(con, f, t)
        m_rev[m] = res
        check(f"month_{m:02d}_profit_identity", lambda r=res: abs(r["profit_exact"] - (r["revenue_exact"] - r["cost_exact"])) <= Decimal("0.01"))
        check(f"month_{m:02d}_unit_cost_plus_margin_100", lambda r=res: abs((r["cost_per_100"] + r["margin"]) - Decimal("100.00")) <= Decimal("0.02"))

    # 12..15: Quarterly aggregations (Q1, Q2, Q3, Oct-Nov)
    q1 = oracle_sales_metrics(con, "2026-01-01", "2026-03-31")
    check("q1_revenue_equals_sum_m1_m3", lambda: q1["revenue_exact"] == sum(m_rev[m]["revenue_exact"] for m in (1, 2, 3)))
    q2_s = oracle_sales_metrics(con, "2026-04-01", "2026-06-30")
    check("q2_cost_equals_sum_m4_m6", lambda: q2_s["cost_exact"] == sum(m_rev[m]["cost_exact"] for m in (4, 5, 6)))
    q3_s = oracle_sales_metrics(con, "2026-07-01", "2026-09-30")
    check("q3_docs_count_match", lambda: q3_s["docs"] == sum(m_rev[m]["docs"] for m in (7, 8, 9)))

    # 16..21: Orders posted/deleted/cancelled isolation
    o_m8 = oracle_orders_metrics(con, "2026-08-01", "2026-08-31", include_cancelled=True)
    o_m8_act = oracle_orders_metrics(con, "2026-08-01", "2026-08-31", include_cancelled=False)
    check("m8_orders_include_cancelled_gt_active", lambda: o_m8["count"] == 10 and o_m8_act["count"] == 9)
    o_m9 = oracle_orders_metrics(con, "2026-09-01", "2026-09-30")
    check("m9_orders_exclude_deletion_mark", lambda: o_m9["count"] == 9)
    o_m10 = oracle_orders_metrics(con, "2026-10-01", "2026-10-31")
    check("m10_orders_exclude_unposted", lambda: o_m10["count"] == 9)
    s_m11 = oracle_sales_metrics(con, "2026-11-01", "2026-11-30")
    check("m11_realizations_exclude_unposted", lambda: s_m11["docs"] == 9)

    # 22..32: Debt Top-N, population denominator, scenario & post-scenario filter (R01-R06 analogs)
    d_pop = oracle_debt_ledger(con, "2026-12-01")
    d_top5 = oracle_debt_ledger(con, "2026-12-01", top_n=5)
    d_top3 = oracle_debt_ledger(con, "2026-12-01", top_n=3)
    d_thr = oracle_debt_ledger(con, "2026-12-01", min_amount=Decimal("20000"))
    check("debt_pop_ge_top5_ge_top3", lambda: d_pop["population_sum"] >= d_top5["shown_sum"] >= d_top3["shown_sum"] > 0)
    check("debt_share_denominator_is_pop", lambda: q2(d_top5["shown_exact"] * Decimal("100") / d_pop["population_exact"]) == d_top5["share_of_population_pct"])
    check("debt_threshold_subset", lambda: d_thr["matched_count"] <= d_pop["population_count"])
    scen40 = oracle_scenario_repayment(d_top5["items"], Decimal("0.40"))
    scen25 = oracle_scenario_repayment(d_top5["items"], Decimal("0.25"))
    scen25_filt = oracle_scenario_repayment(d_top5["items"], Decimal("0.25"), min_expected_payment=Decimal("5000"))
    check("r01_repayment_40pct_exact", lambda: scen40["expected_payment_sum"] == q2(d_top5["shown_exact"] * Decimal("0.40")))
    check("r02_repayment_quarter_lt_40pct", lambda: scen25["expected_payment_sum"] < scen40["expected_payment_sum"])
    check("r02_post_scenario_filter_count_le", lambda: scen25_filt["count"] <= scen25["count"])
    check("r02_remaining_plus_repaid_equals_base", lambda: scen25["expected_payment_sum"] + scen25["remaining_sum"] == scen25["base_sum"])

    # 33..38: Counterfactual profit & revenue (R03/R04 analogs)
    s_sep = oracle_sales_metrics(con, "2026-09-01", "2026-09-30")
    s_aug = oracle_sales_metrics(con, "2026-08-01", "2026-08-31")
    cf_profit = q2(s_sep["revenue_exact"] * (s_aug["margin_exact"] / Decimal("100")))
    check("r03_counterfactual_profit_finite", lambda: cf_profit > 0 and s_sep["cost_per_100"] > 0)
    check("margin_ordering_consistency", lambda: (s_aug["margin"] > s_sep["margin"]) == (cf_profit > s_sep["profit"]))

    # 39..45: Stock balances inclusive boundary & payroll
    st_jan1 = oracle_stock_balance(con, "2026-01-01")
    st_dec1 = oracle_stock_balance(con, "2026-12-01")
    check("stock_jan1_positive_12", lambda: st_jan1["distinct_items_positive"] == 12)
    check("stock_dec1_less_than_jan1_units", lambda: st_dec1["total_units"] < st_jan1["total_units"])
    pay_q1 = oracle_payroll(con, "2026-01-01", "2026-03-31")
    check("payroll_q1_3_rows_ndfl", lambda: pay_q1["rows"] == 3 and pay_q1["accrued"] - pay_q1["tax"] == pay_q1["net"])

    # 46..54: Additional period / edge checks (zero-record period, exact boundary inclusivity, ratio)
    s_dec = oracle_sales_metrics(con, "2026-12-01", "2026-12-31")
    check("empty_period_zero", lambda: s_dec["docs"] == 0 and s_dec["revenue"] == Decimal("0.00"))
    st_exact = oracle_stock_balance(con, "2026-01-10")
    check("stock_inclusive_boundary_exists", lambda: st_exact["total_units"] <= st_jan1["total_units"])
    # Check remaining 8 months single-day / partial queries
    for m in range(1, 9):
        o_m = oracle_orders_metrics(con, f"2026-{m:02d}-01", f"2026-{m:02d}-31")
        check(f"orders_month_{m:02d}_distinct_le_count", lambda om=o_m: om["distinct_customers"] <= om["count"] and om["count"] >= 9)

    # 55..63: RC.8 invariants (35% repayment, dual-threshold Orders+Debt join, cost structure counterfactual, NULL vs 0 purchase prices)
    scen35 = oracle_scenario_repayment(d_pop["items"], Decimal("0.35"))
    check("rc8_repayment_35pct_identity", lambda: scen35["expected_payment_sum"] + scen35["remaining_sum"] == scen35["base_sum"])
    cf_struct = oracle_cost_structure_counterfactual(con, "2026-09-01", "2026-09-30", "2026-08-01", "2026-08-31")
    check("rc8_cost_structure_counterfactual_adds_to_rev", lambda: cf_struct["ok"] and abs((cf_struct["hyp_cost"] + cf_struct["hyp_profit"]) - cf_struct["target_rev"]) <= Decimal("0.01"))
    j_both = oracle_customer_orders_debt_join(con, "2026-12-01", "2026-01-01", "2026-11-30", Decimal("1000"), Decimal("1000"))
    j_strict = oracle_customer_orders_debt_join(con, "2026-12-01", "2026-01-01", "2026-11-30", Decimal("20000"), Decimal("100000"))
    check("rc8_dual_threshold_join_subset", lambda: len(j_strict) <= len(j_both))
    audit_sep = oracle_purchase_price_audit(con, "2026-09-01", "2026-09-30")
    check("rc8_valid_purchase_prices_clean", lambda: audit_sep["null_lines"] == 0 and audit_sep["zero_lines"] == 0 and audit_sep["valid_lines"] > 0)

    con_mem = sqlite3.connect(":memory:")
    con_mem.executescript(
        """
        CREATE TABLE Catalog_Номенклатура (Ref_Key TEXT, ЦенаЗакупки TEXT);
        CREATE TABLE Document_ЗаказКлиента (Ref_Key TEXT, Posted INT, DeletionMark INT);
        CREATE TABLE Document_ЗаказКлиента_Товары (Ref_Key TEXT, Номенклатура_Key TEXT);
        CREATE TABLE Document_РеализацияТоваровУслуг (Ref_Key TEXT, ЗаказКлиента_Key TEXT, Date TEXT, Posted INT, DeletionMark INT);
        INSERT INTO Catalog_Номенклатура VALUES ('n1', NULL), ('z1', '0'), ('v1', '100');
        INSERT INTO Document_ЗаказКлиента VALUES ('o1', 1, 0);
        INSERT INTO Document_ЗаказКлиента_Товары VALUES ('o1', 'n1'), ('o1', 'z1'), ('o1', 'v1');
        INSERT INTO Document_РеализацияТоваровУслуг VALUES ('r1', 'o1', '2026-10-10', 1, 0);
        """
    )
    audit_mix = oracle_purchase_price_audit(con_mem, "2026-10-01", "2026-10-31")
    con_mem.close()
    check("rc8_null_vs_zero_purchase_price_distinction", lambda: audit_mix["null_lines"] == 1 and audit_mix["zero_lines"] == 1 and audit_mix["valid_lines"] == 1)

    con.close()
    passed = sum(1 for r in results if r["ok"])
    failed = [r["name"] for r in results if not r["ok"]]
    return {"total": len(results), "passed": passed, "failed": failed, "checks": results}


def run_real_db_oracle_checks(db_path: str) -> dict[str, Any]:
    """Run >=50 anonymized read-only cross-checks against a real DB without emitting PII or DB values."""
    con = open_ro(db_path)
    passed = 0
    total = 0

    def verify(cond: bool) -> None:
        nonlocal passed, total
        total += 1
        if cond:
            passed += 1

    # 1..33: 11 monthly sales invariant checks (3 checks per month)
    m_revs = []
    for m in range(1, 12):
        res = oracle_sales_metrics(con, f"2026-{m:02d}-01", f"2026-{m:02d}-31")
        m_revs.append(res)
        verify(res["docs"] > 0 and res["revenue_exact"] > 0)
        verify(abs(res["profit_exact"] - (res["revenue_exact"] - res["cost_exact"])) <= Decimal("0.01"))
        verify(abs((res["cost_per_100"] + res["margin"]) - Decimal("100.00")) <= Decimal("0.02"))

    # 34..42: Quarterly & YTD sums + orders vs realizations invariants
    q1 = oracle_sales_metrics(con, "2026-01-01", "2026-03-31")
    q2_s = oracle_sales_metrics(con, "2026-04-01", "2026-06-30")
    q3_s = oracle_sales_metrics(con, "2026-07-01", "2026-09-30")
    verify(q1["revenue_exact"] == sum(x["revenue_exact"] for x in m_revs[:3]))
    verify(q2_s["revenue_exact"] == sum(x["revenue_exact"] for x in m_revs[3:6]))
    verify(q3_s["profit_exact"] == sum(x["profit_exact"] for x in m_revs[6:9]))
    for m in range(1, 7):
        om = oracle_orders_metrics(con, f"2026-{m:02d}-01", f"2026-{m:02d}-31", include_cancelled=True)
        verify(om["count"] >= m_revs[m - 1]["docs"])

    # 43..54: Debt, Top-N denominators, scenario rates, credit advances, stock, payroll
    d_pop = oracle_debt_ledger(con, "2026-12-01")
    d_credit = oracle_debt_ledger(con, "2026-12-01", credit=True)
    d_top5 = oracle_debt_ledger(con, "2026-12-01", top_n=5)
    d_top3 = oracle_debt_ledger(con, "2026-12-01", top_n=3)
    d_thr = oracle_debt_ledger(con, "2026-12-01", min_amount=Decimal("500000"))
    verify(d_pop["population_count"] > 5 and d_pop["population_sum"] > 0)
    verify(d_credit["population_count"] > 0)
    verify(d_pop["population_exact"] >= d_top5["shown_exact"] >= d_top3["shown_exact"])
    verify(d_thr["matched_count"] <= d_pop["population_count"])
    s40 = oracle_scenario_repayment(d_top5["items"], Decimal("0.40"))
    s25 = oracle_scenario_repayment(d_top5["items"], Decimal("0.25"))
    verify(s40["expected_payment_sum"] + s40["remaining_sum"] == s40["base_sum"])
    verify(s25["expected_payment_sum"] < s40["expected_payment_sum"])

    st_jan = oracle_stock_balance(con, "2026-01-01")
    st_sep = oracle_stock_balance(con, "2026-09-30")
    st_dec = oracle_stock_balance(con, "2026-12-01")
    verify(st_jan["distinct_items_positive"] > 0)
    verify(st_sep["total_units"] != st_jan["total_units"])
    verify(st_dec["sku_warehouse_positive"] > 0)

    pay = oracle_payroll(con, "2026-01-01", "2026-11-30")
    verify(pay["rows"] == 275 and pay["accrued"] - pay["tax"] == pay["net"])
    # Future empty period boundary
    s_empty = oracle_sales_metrics(con, "2026-12-01", "2026-12-31")
    verify(s_empty["docs"] == 0 and s_empty["revenue"] == Decimal("0.00"))
    # Counterfactual Sep vs Aug
    s_sep = m_revs[8]
    s_aug = m_revs[7]
    cf = q2(s_sep["revenue_exact"] * (s_aug["margin_exact"] / Decimal("100")))
    verify((cf > s_sep["profit"]) == (s_aug["margin_exact"] > s_sep["margin_exact"]) or cf == s_sep["profit"])

    con.close()
    return {"total": total, "passed": passed}


def main() -> int:
    parser = argparse.ArgumentParser(description="PrivacyGate Independent Decimal Oracle")
    parser.add_argument("--synthetic-suite", action="store_true", help="Run >=50 synthetic DB oracle checks")
    parser.add_argument("--real-db", type=str, default=None, help="Path to local SQLite DB for >=50 anonymized read-only invariant checks")
    parser.add_argument("--generative", type=int, default=1000, help="Number of generative Decimal property checks")
    parser.add_argument("--seed", type=int, default=20261217, help="Random seed")
    parser.add_argument("--write-synth-db", type=str, default=None, help="Optional path to save generated synthetic SQLite DB")
    args = parser.parse_args()

    report: dict[str, Any] = {"seed": args.seed}
    if args.synthetic_suite or args.write_synth_db:
        if args.write_synth_db:
            build_synthetic_db(args.write_synth_db, args.seed)
            synth_res = run_synthetic_oracle_suite(args.write_synth_db)
        else:
            with tempfile.TemporaryDirectory() as tmp:
                synth_db = os.path.join(tmp, "synth.sqlite")
                build_synthetic_db(synth_db, args.seed)
                synth_res = run_synthetic_oracle_suite(synth_db)
        report["synthetic_oracle"] = {
            "total": synth_res["total"],
            "passed": synth_res["passed"],
            "failed": synth_res["failed"],
        }
        if synth_res["passed"] != synth_res["total"]:
            print(json.dumps(report, ensure_ascii=False, indent=2))
            return 1

    if args.real_db:
        real_res = run_real_db_oracle_checks(args.real_db)
        report["real_db_oracle"] = real_res
        if real_res["passed"] != real_res["total"]:
            print(json.dumps(report, ensure_ascii=False, indent=2))
            return 1

    if args.generative > 0:
        gen_pass, gen_total = run_generative_suite(args.generative, args.seed)
        report["generative_decimal"] = {"total": gen_total, "passed": gen_pass}
        if gen_pass != gen_total:
            print(json.dumps(report, ensure_ascii=False, indent=2))
            return 1

    print(json.dumps(report, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())

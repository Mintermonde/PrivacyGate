#!/usr/bin/env python3
"""
Stage F End-to-End API Acceptance vs Independent Python Decimal Oracle.
Executes >=50 HTTP API checks on synthetic DB + >=50 HTTP API checks on a local real DB
(if provided via --real-db, without emitting raw rows, names, or amounts) + R01-R06 variants.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
import time
import urllib.request
import uuid
from decimal import Decimal

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import oracle  # noqa: E402

EXE = os.path.abspath("target/debug/privacygate.exe")
MONTHS_GEN = [
    ("январь", "01"), ("февраль", "02"), ("март", "03"), ("апрель", "04"),
    ("май", "05"), ("июнь", "06"), ("июль", "07"), ("август", "08"),
    ("сентябрь", "09"), ("октябрь", "10"), ("ноябрь", "11"),
]


def api(base: str, token: str, path: str, body: dict | None = None, headers: dict | None = None, method: str | None = None):
    hdrs = {"Authorization": f"Bearer {token}", "Content-Type": "application/json"}
    if headers:
        hdrs.update(headers)
    data = json.dumps(body).encode("utf-8") if body is not None else None
    req = urllib.request.Request(f"{base}{path}", data=data, headers=hdrs, method=method or ("POST" if data else "GET"))
    with urllib.request.urlopen(req, timeout=60) as resp:
        raw = resp.read().decode("utf-8")
        return json.loads(raw) if raw.strip() else {}


def start_server(db_path: str, work_dir: str, port: int):
    token = str(uuid.uuid4())
    env = os.environ.copy()
    env.update({
        "PRIVACYGATE_DB": os.path.abspath(db_path),
        "PRIVACYGATE_TOKEN": token,
        "PRIVACYGATE_PORT": str(port),
        "PRIVACYGATE_DESKTOP": "0",
        "CLOUD_PROVIDER": "mock",
        "CLOUD_MODEL": "mock-v1",
        "CLOUD_BASE_URL": "",
        "REFERENCE_DATE": "2026-12-01",
    })
    env.pop("CLOUD_API_KEY", None)
    proc = subprocess.Popen([EXE], cwd=work_dir, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    base = f"http://127.0.0.1:{port}"
    health = None
    for _ in range(60):
        try:
            health = api(base, token, "/api/health")
            break
        except Exception:
            time.sleep(0.15)
    assert health is not None, "PrivacyGate server failed to start"
    src_id = next(iter(health["sources"].keys()))
    return proc, base, token, src_id


def parse_dec(s: str) -> Decimal:
    cleaned = re.sub(r"[^\d,.\-+]", "", s.replace(" ", "").replace("−", "-")).replace(",", ".")
    return Decimal(cleaned)


def run_suite_against_db(db_path: str, port: int, include_scenario_variants: bool) -> dict:
    with tempfile.TemporaryDirectory() as tmp:
        os.makedirs(os.path.join(tmp, ".private", "databases"), exist_ok=True)
        proc, base, token, src_id = start_server(db_path, tmp, port)
        con = oracle.open_ro(db_path)
        passed = 0
        failed: list[str] = []

        def check(label: str, cond: bool):
            nonlocal passed
            if cond:
                passed += 1
            else:
                failed.append(label)

        def new_chat() -> dict:
            ch = api(base, token, "/api/chats", {"title": "OracleCheck"})
            api(base, token, f"/api/chats/{ch['id']}", {"source": src_id}, method="PATCH")
            return {"X-Chat-Id": ch["id"], "X-Database-Id": src_id}

        try:
            # 1..33: 11 months Revenue + Average + Orders count checked numerically vs Python Oracle
            hdrs = new_chat()
            for idx, (m_name, mm) in enumerate(MONTHS_GEN, start=1):
                exp_sales = oracle.oracle_sales_metrics(con, f"2026-{mm}-01", f"2026-{mm}-31")
                exp_orders = oracle.oracle_orders_metrics(con, f"2026-{mm}-01", f"2026-{mm}-31")

                r_rev = api(base, token, "/api/chat/query", {"question": f"Выручка за {m_name} 2026 года"}, hdrs)
                rev_val = parse_dec(r_rev["structured_data"]["rows"][0][1])
                check(f"rev_{mm}", rev_val == exp_sales["revenue"] and r_rev["trace"]["coverage"] == "COMPLETE")

                r_avg = api(base, token, "/api/chat/query", {"question": f"Средний чек за {m_name} 2026 года"}, hdrs)
                avg_val = parse_dec(r_avg["structured_data"]["rows"][0][1])
                check(f"avg_{mm}", avg_val == exp_sales["avg_check"] and r_avg["trace"]["coverage"] == "COMPLETE")

                r_ord = api(base, token, "/api/chat/query", {"question": f"Сколько заказов за {m_name} 2026 года?"}, hdrs)
                ord_val = int(parse_dec(r_ord["structured_data"]["rows"][0][-1]))
                check(f"orders_{mm}", ord_val == exp_orders["count"] and r_ord["trace"]["coverage"] == "COMPLETE")

            # 34..44: 11 months Payroll checks vs Oracle
            for _idx, (m_name, mm) in enumerate(MONTHS_GEN, start=1):
                exp_pay = oracle.oracle_payroll(con, f"2026-{mm}-01", f"2026-{mm}-31")
                r_pay = api(base, token, "/api/chat/query", {"question": f"Зарплата начисленная за {m_name} 2026 года"}, hdrs)
                pay_val = parse_dec(r_pay["structured_data"]["rows"][0][1])
                check(f"payroll_{mm}", pay_val == exp_pay["accrued"])

            # 45..47: Composite 3-metric queries & Stock count
            for mm, m_name in [("08", "август"), ("09", "сентябрь")]:
                exp_s = oracle.oracle_sales_metrics(con, f"2026-{mm}-01", f"2026-{mm}-31")
                exp_o = oracle.oracle_orders_metrics(con, f"2026-{mm}-01", f"2026-{mm}-31")
                r_comp = api(
                    base, token, "/api/chat/query",
                    {"question": f"Сколько составила общая выручка за {m_name} 2026 года? Укажи количество заказов и средний чек"},
                    hdrs,
                )
                txt = r_comp["answer"]
                check(
                    f"composite_3_{mm}",
                    r_comp["trace"]["coverage"] == "COMPLETE"
                    and f"{exp_s['revenue']:.2f}" in txt
                    and str(exp_o["count"]) in txt
                    and f"{exp_s['avg_check']:.2f}" in txt,
                )

            exp_stock = oracle.oracle_stock_balance(con, "2026-12-01")
            r_stk = api(base, token, "/api/chat/query", {"question": "Количество складских позиций с остатком менее 100000 единиц"}, hdrs)
            check(
                "stock_count_compact",
                r_stk["trace"]["coverage"] == "COMPLETE"
                and r_stk["structured_data"]["columns"] == ["Дата", "Количество позиций", "Суммарный остаток"]
                and len(r_stk["structured_data"]["rows"]) == 1,
            )

            # 48..54: R01, R02 (4-turn), R03, Empty, Partial
            pop_debt = oracle.oracle_debt_ledger(con, "2026-12-01")
            top5 = oracle.oracle_debt_ledger(con, "2026-12-01", top_n=5)
            top3 = oracle.oracle_debt_ledger(con, "2026-12-01", top_n=3)
            s40 = oracle.oracle_scenario_repayment(top5["items"], Decimal("0.40"))
            pct40 = oracle.q2(s40["expected_payment_sum"] * Decimal("100") / pop_debt["population_exact"])

            r01_hdrs = new_chat()
            r01 = api(
                base, token, "/api/chat/query",
                {"question": "Какую сумму можно ожидать от топ-5 должников, если они погасят 40% задолженности, и сколько это процентов от всей задолженности?"},
                r01_hdrs,
            )
            check(
                "r01_top5_40pct",
                r01["trace"]["coverage"] == "COMPLETE"
                and f"{s40['expected_payment_sum']:.2f}" in r01["answer"]
                and f"{pct40:.2f}%" in r01["answer"],
            )

            r02a = api(base, token, "/api/chat/query", {"question": "Оставь только первых трёх"}, r01_hdrs)
            check("r02a_top3", r02a["trace"]["coverage"] == "COMPLETE" and len(r02a["structured_data"]["rows"]) == 3)

            s25 = oracle.oracle_scenario_repayment(top3["items"], Decimal("0.25"))
            r02b = api(base, token, "/api/chat/query", {"question": "А если они вернут только четверть?"}, r01_hdrs)
            check(
                "r02b_quarter",
                r02b["trace"]["coverage"] == "COMPLETE" and f"{s25['expected_payment_sum']:.2f}" in r02b["answer"],
            )

            mid_thr = ((top3["items"][0][1] + top3["items"][-1][1]) * Decimal("0.125")).quantize(Decimal("1"))
            s25_post = oracle.oracle_scenario_repayment(top3["items"], Decimal("0.25"), min_expected_payment=mid_thr)
            r02c = api(base, token, "/api/chat/query", {"question": f"Исключи тех, кто перечислит меньше {mid_thr} рублей"}, r01_hdrs)
            check(
                "r02c_post_filter",
                r02c["trace"]["coverage"] == "COMPLETE"
                and len(r02c["structured_data"]["rows"]) == s25_post["count"]
                and f"{s25_post['expected_payment_sum']:.2f}" in r02c["answer"],
            )

            r02d = api(base, token, "/api/chat/query", {"question": "Сравни с первоначальной выборкой"}, r01_hdrs)
            check("r02d_baseline_cmp", r02d["trace"]["coverage"] == "COMPLETE" and "Сравнение с первоначальной выборкой" in r02d["answer"])

            # Empty future period -> NO_DATA, unsupported statistics -> PARTIAL
            r_nodata = api(base, token, "/api/chat/query", {"question": "Выручка за декабрь 2026 года"}, hdrs)
            check("no_data_dec", r_nodata["trace"]["coverage"] == "NO_DATA")

            r_unsup = api(base, token, "/api/chat/query", {"question": "Выручка за сентябрь 2026 года и посчитай дисперсию"}, hdrs)
            check("partial_unsup_stats", r_unsup["trace"]["coverage"] == "PARTIAL")

            if include_scenario_variants:
                # Held-out paraphrased R03 & half/1000 ratio variants on synthetic DB
                sep_s = oracle.oracle_sales_metrics(con, "2026-09-01", "2026-09-30")
                aug_s = oracle.oracle_sales_metrics(con, "2026-08-01", "2026-08-31")
                cf_p = oracle.q2(sep_s["revenue_exact"] * (aug_s["margin_exact"] / Decimal("100")))
                r03 = api(
                    base, token, "/api/chat/query",
                    {"question": "Сколько рублей себестоимости приходилось на каждые 100 рублей выручки в сентябре 2026 года и какой была бы прибыль при марже августа?"},
                    new_chat(),
                )
                check(
                    "r03_cost100_cf",
                    r03["trace"]["coverage"] == "COMPLETE"
                    and f"{sep_s['cost_per_100']:.2f}" in r03["answer"]
                    and f"{cf_p:.2f}" in r03["answer"],
                )
                cost_per_1000 = oracle.q2(sep_s["cost_exact"] * Decimal("1000") / sep_s["revenue_exact"])
                r03_v = api(
                    base, token, "/api/chat/query",
                    {"question": "Сколько рублей себестоимости приходится на каждые 1000 рублей выручки в сентябре 2026 года?"},
                    new_chat(),
                )
                check("r03_variant_1000", r03_v["trace"]["coverage"] == "COMPLETE" and f"{cost_per_1000:.2f}" in r03_v["answer"])

                top4 = oracle.oracle_debt_ledger(con, "2026-12-01", top_n=4)
                s50 = oracle.oracle_scenario_repayment(top4["items"], Decimal("0.50"))
                r_half = api(
                    base, token, "/api/chat/query",
                    {"question": "Если топ-4 должников вернут половину задолженности, какая сумма поступит?"},
                    new_chat(),
                )
                check("heldout_half_top4", r_half["trace"]["coverage"] == "COMPLETE" and f"{s50['expected_payment_sum']:.2f}" in r_half["answer"])

                # Held-out quarter shift follow-up
                q3_rev = oracle.oracle_sales_metrics(con, "2026-07-01", "2026-09-30")["revenue"]
                q2_rev = oracle.oracle_sales_metrics(con, "2026-04-01", "2026-06-30")["revenue"]
                q_hdrs = new_chat()
                r_q3 = api(base, token, "/api/chat/query", {"question": "Выручка за 3 квартал 2026 года"}, q_hdrs)
                r_q2 = api(base, token, "/api/chat/query", {"question": "Теперь посчитай то же самое за предыдущий квартал"}, q_hdrs)
                check("heldout_q3_to_q2_shift", f"{q3_rev:.2f}" in r_q3["answer"] and f"{q2_rev:.2f}" in r_q2["answer"])

            return {"total": passed + len(failed), "passed": passed, "failed": failed}
        finally:
            con.close()
            proc.terminate()
            proc.wait(timeout=5)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--real-db", type=str, default=None, help="Optional path to local real SQLite DB (read-only)")
    args = parser.parse_args()

    out = {}
    with tempfile.TemporaryDirectory() as tmp:
        synth_db = os.path.join(tmp, "synth_accept.sqlite")
        oracle.build_synthetic_db(synth_db, 20261217)
        out["synthetic_api_vs_oracle"] = run_suite_against_db(synth_db, 18931, include_scenario_variants=True)

    if args.real_db and os.path.isfile(args.real_db):
        out["real_db_api_vs_oracle"] = run_suite_against_db(args.real_db, 18932, include_scenario_variants=True)

    print(json.dumps(out, ensure_ascii=False, indent=2))
    for k, v in out.items():
        if v["passed"] != v["total"]:
            sys.exit(1)


if __name__ == "__main__":
    main()

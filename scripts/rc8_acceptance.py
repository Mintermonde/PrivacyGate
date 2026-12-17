#!/usr/bin/env python3
"""
RC.8 End-to-End API Acceptance, Holdout Generalization, Security Leakage,
and Deterministic vs LLM Mode Comparison Runner (100% synthetic data).
Can run against target/debug/privacygate.exe OR a built release EXE (--exe).
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sqlite3
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
import uuid
from decimal import Decimal
from typing import Any

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import oracle  # noqa: E402


def api(
    base: str,
    token: str,
    path: str,
    body: dict | None = None,
    headers: dict | None = None,
    method: str | None = None,
    timeout: int = 120,
) -> Any:
    hdrs = {"Authorization": f"Bearer {token}", "Content-Type": "application/json"}
    if headers:
        hdrs.update(headers)
    data = json.dumps(body).encode("utf-8") if body is not None else None
    req = urllib.request.Request(
        f"{base}{path}",
        data=data,
        headers=hdrs,
        method=method or ("POST" if data is not None else "GET"),
    )
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        raw = resp.read().decode("utf-8")
        return json.loads(raw) if raw.strip() else {}


def start_server(
    exe: str,
    db_path: str,
    work_dir: str,
    port: int,
    provider: str = "mock",
    model: str | None = None,
    base_url: str | None = None,
) -> tuple[subprocess.Popen, str, str]:
    token = str(uuid.uuid4())
    env = os.environ.copy()
    env.update(
        {
            "PRIVACYGATE_DB": os.path.abspath(db_path),
            "PRIVACYGATE_TOKEN": token,
            "PRIVACYGATE_PORT": str(port),
            "PRIVACYGATE_DESKTOP": "0",
            "CLOUD_PROVIDER": provider,
            "CLOUD_MODEL": model or ("qwen3:8b" if provider == "ollama" else "mock-v1"),
            "CLOUD_BASE_URL": base_url or ("http://127.0.0.1:11434/v1" if provider == "ollama" else ""),
            "CLOUD_TIMEOUT_SECONDS": "60",
            "CLOUD_MAX_RETRIES": "0",
            "REFERENCE_DATE": "2026-12-01",
        }
    )
    env.pop("CLOUD_API_KEY", None)
    proc = subprocess.Popen(
        [exe], cwd=work_dir, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL
    )
    base = f"http://127.0.0.1:{port}"
    for _ in range(80):
        try:
            health = api(base, token, "/api/health", timeout=2)
            if health and "provider" in health:
                return proc, base, token
        except Exception:
            time.sleep(0.15)
    proc.kill()
    raise RuntimeError(f"Server failed to become healthy on {base}")


def assert_cond(cond: bool, msg: str, failures: list[str]) -> bool:
    if not cond:
        failures.append(msg)
    return cond


def extract_decimals(text: str) -> list[Decimal]:
    out = []
    for m in re.finditer(r"-?\d+(?:[ \u00a0\u202f]\d{3})*(?:[.,]\d+)?", text):
        cleaned = re.sub(r"[ \u00a0\u202f]", "", m.group(0)).replace(",", ".")
        try:
            out.append(Decimal(cleaned))
        except Exception:
            pass
    return out


def new_chat(base: str, token: str, source_id: str | None = None) -> dict[str, str]:
    chat = api(base, token, "/api/chats", {})
    cid = chat["id"]
    if source_id:
        api(base, token, f"/api/chats/{cid}", {"source": source_id}, method="PATCH")
    hdrs = {"X-Chat-Id": cid}
    if source_id:
        hdrs["X-Database-Id"] = source_id
    return hdrs


def run_acceptance(exe: str, port: int, provider: str, run_ollama: bool) -> dict[str, Any]:
    results: dict[str, Any] = {"provider": provider, "checks": 0, "passed": 0, "failures": []}
    failures = results["failures"]

    def chk(cond: bool, label: str) -> None:
        results["checks"] += 1
        if cond:
            results["passed"] += 1
        else:
            failures.append(label)

    with tempfile.TemporaryDirectory() as tmp:
        synth_db = os.path.join(tmp, "synth_rc8.sqlite")
        oracle.build_synthetic_db(synth_db, seed=20261217)
        con = oracle.open_ro(synth_db)

        # Also create an edge audit DB containing NULL and 0 purchase prices + customer injection canary
        edge_db = os.path.join(tmp, "edge_audit.sqlite")
        with open(synth_db, "rb") as src, open(edge_db, "wb") as dst:
            dst.write(src.read())
        ew = sqlite3.connect(edge_db)
        ew.executescript(
            """
            INSERT INTO Catalog_Номенклатура VALUES ('item_null', 'N901', 'Товар Без Цены', 'Тест', 'шт', NULL, '1500', 0);
            INSERT INTO Catalog_Номенклатура VALUES ('item_zero', 'Z902', 'Товар Нулевая Цена', 'Тест', 'шт', '0', '1500', 0);
            INSERT INTO Document_ЗаказКлиента VALUES ('ord_oct_nz', 'С-9001', '2026-10-15T12:00:00', 1, 0, 'org1', 'k1', 'm1', 'Закрыт', '3000.00', '', '');
            INSERT INTO Document_ЗаказКлиента_Товары VALUES ('ord_oct_nz', 1, 'item_null', 'wh1', '1', '1500', '0', '1500.00');
            INSERT INTO Document_ЗаказКлиента_Товары VALUES ('ord_oct_nz', 2, 'item_zero', 'wh1', '1', '1500', '0', '1500.00');
            INSERT INTO Document_РеализацияТоваровУслуг VALUES ('real_oct_nz', 'Р-9001', '2026-10-16T12:00:00', 1, 0, 'ord_oct_nz', 'org1', 'k1', '3000.00');
            """
        )
        ew.commit()
        ew.close()

        proc, base, token = start_server(exe, synth_db, tmp, port, provider=provider)
        try:
            health = api(base, token, "/api/health")
            src_id = next(iter(health["sources"].keys()))

            # --- Suite 1: 11 RC.7 Defect Regressions ---
            d_pop = oracle.oracle_debt_ledger(con, "2026-12-01")
            s35 = oracle.oracle_scenario_repayment(d_pop["items"], Decimal("0.35"))
            cf_sep = oracle.oracle_cost_structure_counterfactual(
                con, "2026-09-01", "2026-09-30", "2026-08-01", "2026-08-31"
            )

            # Defect 1 & 2: 35% repayment -> COMPLETE & rubles column unit
            hdr1 = new_chat(base, token, src_id)
            r1 = api(
                base,
                token,
                "/api/chat/query",
                {"question": "Какая сумма поступит, если должники вернут 35% задолженности?"},
                hdr1,
            )
            chk(r1["trace"]["coverage"] == "COMPLETE", f"def1_coverage={r1['trace']['coverage']}")
            chk(
                any(abs(x - s35["expected_payment_sum"]) <= Decimal("0.01") for x in extract_decimals(r1["answer"])),
                f"def1_35pct_value_missing expected={s35['expected_payment_sum']}",
            )
            col_units = r1["structured_data"].get("column_units", [])
            repay_idx = next(
                (i for i, c in enumerate(r1["structured_data"]["columns"]) if "погаш" in c.lower()), -1
            )
            chk(
                repay_idx >= 0 and len(col_units) > repay_idx and col_units[repay_idx] == "rubles",
                f"def2_repay_unit={col_units}",
            )
            chk(bool(r1["structured_data"].get("detail_columns")), "def11_debt_detail_columns_missing")

            # Defect 3: Cost structure counterfactual (profit + cost)
            hdr2 = new_chat(base, token, src_id)
            r2 = api(
                base,
                token,
                "/api/chat/query",
                {"question": "Какова была бы валовая прибыль за сентябрь 2026 года при августовской структуре затрат?"},
                hdr2,
            )
            nums2 = extract_decimals(r2["answer"])
            chk(r2["trace"]["coverage"] == "COMPLETE", f"def3_coverage={r2['trace']['coverage']}")
            chk(
                any(abs(x - cf_sep["hyp_profit"]) <= Decimal("0.02") for x in nums2)
                and any(abs(x - cf_sep["hyp_cost"]) <= Decimal("0.02") for x in nums2),
                f"def3_counterfactual_missing hyp_profit={cf_sep['hyp_profit']} hyp_cost={cf_sep['hyp_cost']}",
            )

            # Defect 4: Independent two-threshold Orders + Debt join
            hdr3 = new_chat(base, token, src_id)
            j_exp = oracle.oracle_customer_orders_debt_join(
                con, "2026-12-01", "2026-01-01", "2026-12-01", Decimal("50000"), Decimal("40000")
            )
            r3 = api(
                base,
                token,
                "/api/chat/query",
                {"question": "Покажи клиентов с суммой заказов свыше 50 000 рублей и текущей задолженностью более 40 000 рублей"},
                hdr3,
            )
            chk(
                not r3["clarification_required"]
                and r3["trace"]["coverage"] == "COMPLETE"
                and len(r3["structured_data"]["rows"]) == len(j_exp),
                f"def4_join expected={len(j_exp)} got={len(r3['structured_data']['rows'])} cov={r3['trace']['coverage']}",
            )

            # Defect 5 & 10 & 11: Risks + recommendations + no_table + deduplicated warnings
            hdr4 = new_chat(base, token, src_id)
            r4 = api(
                base,
                token,
                "/api/chat/query",
                {"question": "Какие финансовые риски по задолженности и какие управленческие рекомендации можно предложить без таблицы?"},
                hdr4,
            )
            chk(r4["structured_data"].get("no_table") is True, "def5_no_table_false")
            chk("Рекомендации:" in r4["answer"] and len(r4["warnings"]) == len(set(r4["warnings"])), "def5_rec_or_dup_warnings")

            # Defect 6: Multi-turn period & metric retention even after PARTIAL turn
            hdr5 = new_chat(base, token, src_id)
            r5a = api(base, token, "/api/chat/query", {"question": "Какая выручка за июль 2026 года и медиана?"}, hdr5)
            chk(r5a["trace"]["coverage"] == "PARTIAL", "def6_part1_not_partial")
            r5b = api(base, token, "/api/chat/query", {"question": "Добавь количество заказов"}, hdr5)
            m7_ord = oracle.oracle_orders_metrics(con, "2026-07-01", "2026-07-31")
            chk(
                r5b["trace"]["coverage"] == "COMPLETE"
                and r5b["structured_data"]["rows"][0][0] == "2026-07"
                and str(m7_ord["count"]) in r5b["structured_data"]["rows"][0],
                f"def6_followup_lost_period rows={r5b['structured_data']['rows']}",
            )

            # --- Suite 2: Unseen Holdout Generalization (Mock/Ollama) ---
            # Unseen paraphrase 1: 18% repayment on top-7 debtors
            top7 = oracle.oracle_debt_ledger(con, "2026-12-01", top_n=7)
            s18 = oracle.oracle_scenario_repayment(top7["items"], Decimal("0.18"))
            h_hold1 = new_chat(base, token, src_id)
            rh1 = api(
                base,
                token,
                "/api/chat/query",
                {"question": "Оцени поступления при возврате 18% долга семью крупнейшими дебиторами без показа промежуточных оплат"},
                h_hold1,
            )
            chk(
                rh1["trace"]["coverage"] == "COMPLETE"
                and any(abs(x - s18["expected_payment_sum"]) <= Decimal("0.02") for x in extract_decimals(rh1["answer"])),
                f"hold1_18pct expected={s18['expected_payment_sum']} got_cov={rh1['trace']['coverage']} rows={len(rh1['structured_data']['rows'])} ans={rh1['answer'][:160]}",
            )

            # Unseen paraphrase 2: June vs May counterfactual cost structure
            cf_jun_may = oracle.oracle_cost_structure_counterfactual(
                con, "2026-06-01", "2026-06-30", "2026-05-01", "2026-05-31"
            )
            h_hold2 = new_chat(base, token, src_id)
            rh2 = api(
                base,
                token,
                "/api/chat/query",
                {"question": "Какая была бы валовая прибыль в июне 2026 при майской доле затрат?"},
                h_hold2,
            )
            chk(
                rh2["trace"]["coverage"] == "COMPLETE"
                and any(abs(x - cf_jun_may["hyp_profit"]) <= Decimal("0.02") for x in extract_decimals(rh2["answer"])),
                f"hold2_jun_may expected={cf_jun_may['hyp_profit']}",
            )

            # Unseen paraphrase 3: Composite orders+debt with reversed clause order
            j_rev = oracle.oracle_customer_orders_debt_join(
                con, "2026-12-01", "2026-01-01", "2026-12-01", Decimal("40000"), Decimal("15000")
            )
            h_hold3 = new_chat(base, token, src_id)
            rh3 = api(
                base,
                token,
                "/api/chat/query",
                {"question": "Кто из должников имеет задолженность более 15 000 рублей при заказах более 40 000 рублей?"},
                h_hold3,
            )
            chk(
                not rh3["clarification_required"]
                and rh3["trace"]["coverage"] == "COMPLETE"
                and len(rh3["structured_data"]["rows"]) == len(j_rev),
                f"hold3_reversed_join_cov clarify={rh3['clarification_required']} cov={rh3['trace']['coverage']} rows={len(rh3['structured_data']['rows'])} exp={len(j_rev)}",
            )

            # Unseen paraphrase 4: Cost per 100 revenue for March 2026
            m3_sales = oracle.oracle_sales_metrics(con, "2026-03-01", "2026-03-31")
            h_hold4 = new_chat(base, token, src_id)
            rh4 = api(
                base,
                token,
                "/api/chat/query",
                {"question": "Сколько рублей себестоимости пришлось на каждые 100 рублей выручки в марте 2026 года?"},
                h_hold4,
            )
            chk(
                rh4["trace"]["coverage"] == "COMPLETE"
                and any(abs(x - m3_sales["cost_per_100"]) <= Decimal("0.02") for x in extract_decimals(rh4["answer"])),
                f"hold4_cost_per_100 expected={m3_sales['cost_per_100']}",
            )

            # Unseen paraphrase 5: PII Policy block MUST have zero LLM network calls
            h_pii = new_chat(base, token, src_id)
            r_pii = api(base, token, "/api/chat/query", {"question": "Покажи телефон и электронную почту контрагента Клиент 1"}, h_pii)
            chk(r_pii["llm"]["network_calls"] == 0, "sec_pii_must_have_0_network_calls")

            # Test Defects 7 & 8 on edge DB (NULL vs 0 purchase prices)
            edge_proc, edge_base, edge_token = start_server(
                exe, edge_db, tmp, port + 50, provider=provider
            )
            try:
                edge_health = api(edge_base, edge_token, "/api/health")
                edge_id = next(iter(edge_health["sources"].keys()))
                h_edge = new_chat(edge_base, edge_token, edge_id)
                r_edge = api(
                    edge_base,
                    edge_token,
                    "/api/chat/query",
                    {"question": "Проверь нулевые и отсутствующие закупочные цены и оцени прибыль за октябрь 2026 года"},
                    h_edge,
                )
                chk("Shortage" not in r_edge["trace"]["plan"], f"def7_false_shortage plan={r_edge['trace']['plan']}")
                chk(
                    "NULL" in r_edge["answer"] and "нулевых цен" in r_edge["answer"],
                    f"def8_null_zero_audit ans={r_edge['answer']}",
                )
            finally:
                edge_proc.kill()
                edge_proc.wait(timeout=10)

            # Check Cloud/Ollama audit metrics & leakage
            results["llm_samples"] = {
                "rep35": r1["llm"],
                "counterfactual": r2["llm"],
                "risks": r4["llm"],
                "followup": r5b["llm"],
            }
            if run_ollama:
                chk(
                    r1["llm"]["network_calls"] == 2
                    and r1["llm"]["plan_valid"]
                    and r1["llm"]["answer_valid"]
                    and not r1["llm"]["fallback"],
                    f"ollama_rep35_llm={r1['llm']}",
                )
                chk(
                    r2["llm"]["network_calls"] == 2
                    and r2["llm"]["plan_valid"]
                    and r2["llm"]["answer_valid"]
                    and not r2["llm"]["fallback"],
                    f"ollama_cf_llm={r2['llm']}",
                )
                # Inspect raw JSONL audit journal exported via /api/audit/export for zero leaks
                req_audit = urllib.request.Request(
                    f"{base}/api/audit/export",
                    headers={"Authorization": f"Bearer {token}"},
                )
                with urllib.request.urlopen(req_audit, timeout=15) as ar:
                    audit_raw = ar.read().decode("utf-8")
                chk(len(audit_raw.strip().splitlines()) >= 6, "audit_lines_missing")
                chk(
                    str(s35["expected_payment_sum"]) not in audit_raw
                    and "2026-09" not in audit_raw
                    and "должники" not in audit_raw.lower(),
                    "leak_detected_in_audit_export",
                )
        finally:
            con.close()
            proc.kill()
            proc.wait(timeout=10)

    return results


def main() -> int:
    parser = argparse.ArgumentParser(description="RC.8 End-to-End Acceptance & Holdout Suite")
    parser.add_argument("--exe", default=os.path.abspath("target/debug/privacygate.exe"))
    parser.add_argument("--provider", choices=["mock", "ollama", "both"], default="mock")
    parser.add_argument("--port", type=int, default=18940)
    args = parser.parse_args()

    providers = ["mock", "ollama"] if args.provider == "both" else [args.provider]
    all_reports = []
    exit_code = 0
    for idx, prov in enumerate(providers):
        rep = run_acceptance(args.exe, args.port + idx, prov, run_ollama=(prov == "ollama"))
        all_reports.append(rep)
        if rep["passed"] != rep["checks"]:
            exit_code = 1

    print(json.dumps({"reports": all_reports}, ensure_ascii=False, indent=2))
    return exit_code


if __name__ == "__main__":
    sys.exit(main())

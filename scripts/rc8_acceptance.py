#!/usr/bin/env python3
"""
RC.8 End-to-End API Acceptance, Holdout Generalization, Security Leakage,
and Deterministic vs LLM Mode Comparison Runner (synthetic data for all live runs).
Use --real-db for the local-only Decimal comparison.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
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

PRIVATE = os.path.abspath(".private")
BUDGET = os.path.join(PRIVATE, "rc8-budget")
MODEL = "qwen/qwen4-35b-a3b"
ROUTE = "chutes/fp4"
POLZA = "https://polza.ai/api/v1"


def select_polza(base, token, health):
    if not health.get("rc8_budget"):
        raise RuntimeError("Missing RC8 budget guard")
    state = api(base, token, "/api/providers")
    saved = next(p for p in [state["active"], *state["connected"]]
                 if p["provider"] == "polza" and p["model"] == MODEL and p["has_api_key"])
    routing = saved["routing"]
    headers = {"X-Provider-Revision": state["active"]["revision"]}
    catalog = api(base, token, "/api/providers/models?provider_id=polza", headers=headers)["catalog"]
    offer = next(r for m in catalog if m["id"] == MODEL for r in m["routes"] if r["name"] == ROUTE)
    if not (not state["restore_failed"] and saved["base_url"] == POLZA and saved["retries"] == 0
            and not routing["allow_fallbacks"] and (not routing["only_providers"] or ROUTE in routing["only_providers"])
            and (not routing["data_residency_ru"] or offer["is_fz152_compliant"] or offer["stores_data_in_russia"])
            and (not routing["price_limit_enabled"] or
                 routing["max_prompt_rub"] >= 5 and routing["max_completion_rub"] >= 40)
            and not offer["is_unofficial"] and offer["json_schema"] == "supported"
            and offer["max_tokens"] and "none" in offer["reasoning_efforts"]
            and 0 < float(offer["prompt_per_million"]) <= 5 and 0 < float(offer["completion_per_million"]) <= 40):
        raise RuntimeError("Route or price rejected")
    active = api(base, token, "/api/providers/select", {
        "provider_id": "polza", "model": MODEL, "retries": 0, "temperature_zero": True, "timeout_secs": 60,
        "routing": dict(routing, only_providers=[ROUTE], price_limit_enabled=True, max_prompt_rub=5,
                        max_completion_rub=40, max_request_rub=0, allow_fallbacks=False),
    }, headers)
    if not (active["provider"] == "polza" and active["model"] == MODEL and active["has_api_key"]
            and active["base_url"] == POLZA and active["active_routes"] == [ROUTE] and active["retries"] == 0):
        raise RuntimeError("Unexpected active provider")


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
    extension: bool = False,
) -> tuple[subprocess.Popen, str, str]:
    token = str(uuid.uuid4())
    env = {k: v for k, v in os.environ.items() if not k.startswith(("CLOUD_", "PRIVACYGATE_", "POLZA_"))}
    env.update(
        {
            "PRIVACYGATE_DB": os.path.abspath(db_path),
            "PRIVACYGATE_TOKEN": token,
            "PRIVACYGATE_PORT": str(port),
            "PRIVACYGATE_DESKTOP": "0",
            "REFERENCE_DATE": "2026-12-01",
        }
    )
    if provider == "polza":
        env["PRIVACYGATE_RC8_BUDGET"] = BUDGET
        if extension:
            env["PRIVACYGATE_RC8_EXTENSION"] = "1"
        os.makedirs(BUDGET, exist_ok=True)
        profile = os.path.join(work_dir, ".private")
        os.makedirs(profile, exist_ok=True)
        shutil.copyfile(os.path.join(env["LOCALAPPDATA"], "PrivacyGate", ".private", "providers.dpapi"),
                        os.path.join(profile, "providers.dpapi"))
    else:
        env.update(CLOUD_PROVIDER=provider, CLOUD_TIMEOUT_SECONDS="60", CLOUD_MAX_RETRIES="0",
                   CLOUD_MODEL=model or ("qwen3:8b" if provider == "ollama" else "mock-v1"),
                   CLOUD_BASE_URL=base_url or ("http://127.0.0.1:11434/v1" if provider == "ollama" else ""))
    env["LOCALAPPDATA"] = work_dir
    proc = subprocess.Popen(
        [exe], cwd=work_dir, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL
    )
    base = f"http://127.0.0.1:{port}"
    for _ in range(80):
        try:
            health = api(base, token, "/api/health", timeout=2)
        except Exception:
            time.sleep(0.15)
            continue
        try:
            if provider == "polza":
                select_polza(base, token, health)
            elif health["provider"] != provider or health["model"] != env["CLOUD_MODEL"]:
                raise RuntimeError("Unexpected provider")
            return proc, base, token
        except Exception:
            proc.kill()
            proc.wait()
            raise
    proc.kill()
    raise RuntimeError(f"Server failed to become healthy on {base}")


def export_audit(base, token):
    req = urllib.request.Request(f"{base}/api/audit/export", headers={"Authorization": f"Bearer {token}"})
    with urllib.request.urlopen(req, timeout=15) as ar:
        raw = ar.read().decode("utf-8")
    with tempfile.NamedTemporaryFile(dir=PRIVATE, prefix="rc8-audit-", suffix=".jsonl", delete=False) as journal:
        journal.write(raw.encode("utf-8"))
    return raw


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


def audit_pairs(raw, replies, provider):
    endpoint = POLZA if provider == "polza" else "http://127.0.0.1:11434/v1"
    records = [json.loads(line) for line in raw.splitlines() if line.strip()]
    ids = [(r["request_id"], key) for r in replies for key in r["trace"]["audit_ids"]]
    if len(set(key for _, key in ids)) != len(ids) or any(
        len(r["trace"]["audit_ids"]) != r["llm"]["network_calls"] for r in replies
    ):
        return False
    if len(records) != 2 * len(ids) + (2 if provider == "polza" else 0):
        return False
    if provider == "polza":
        pre, post = records[:2]
        if not (pre["method"] == "GET" and pre["destination"] == POLZA + "/models?type=chat&include_providers=true&include_capabilities=true"
                and pre["request_body"] is None and pre["audit_id"] == post["audit_id"] and post["http_status"] == 200):
            return False
        records = records[2:]
    for (req, key), pre, post in zip(ids, records[::2], records[1::2], strict=True):
        if not (all(r["request_id"] == req and r["audit_id"] == key and r["provider"] == provider
                    and r["destination"] == endpoint + "/chat/completions" for r in (pre, post))
                and pre["method"] == "POST" and pre["delivery_status"] == "attempted"
                and post["delivery_status"] in ("received", "failed") and post["request_body"] is None):
            return False
        body = pre["request_body"]
        allowed = {"model", "store", "temperature", "messages", "response_format"}
        allowed |= {"max_tokens", "reasoning", "provider"} if provider == "polza" else {"max_completion_tokens", "reasoning_effort"}
        if set(body) - allowed:
            return False
        wire = json.dumps(body, separators=(",", ":"), ensure_ascii=False)
        if not (wire.isascii() and hashlib.sha256(wire.encode()).hexdigest() == pre["payload_sha256"]
                and body["model"] == (MODEL if provider == "polza" else "qwen3:8b")
                and body["store"] is False and body["response_format"]["type"] == "json_schema"
                and not re.search(r"authorization|api_key|2026|@|[₽%]|[0-9]{4,}", wire, re.I)):
            return False
        system, user = body["messages"]
        if system["role"] != "system" or user["role"] != "user" or not system["content"].isascii():
            return False
        if set(system) != {"role", "content"} or set(user) != {"role", "content"}:
            return False
        if provider == "polza" and (body["provider"]["only"] != [ROUTE] or body["provider"]["allow_fallbacks"]
                                    or body["provider"]["max_price"] != {"prompt": 5, "completion": 40, "request": 0}):
            return False
        text = user["content"]
        if not re.fullmatch(
            r"period=[A-Za-z]+;group=[A-Za-z]+;filters=\d+;(?:[a-z]+=(?:true|false);)+"
            r"candidates=\d+:[A-Za-z]+ \([a-z -]+\)(?:,\d+:[A-Za-z]+ \([a-z -]+\))*;"
            r"|domain=[A-Za-z]+;(?:[a-z]+=(?:true|false);)+gaps=[A-Za-z,]+;tokens="
            r"\{\{F\d+}}:[A-Za-z]+:[A-Za-z]+(?:,\{\{F\d+}}:[A-Za-z]+:[A-Za-z]+)*;", text
        ):
            return False
    return True


def run_acceptance(exe: str, port: int, provider: str, extension: bool = False) -> dict[str, Any]:
    results: dict[str, Any] = {"provider": provider, "checks": 0, "passed": 0, "failures": []}
    failures = results["failures"]

    def chk(cond: bool, label: str) -> None:
        results["checks"] += 1
        if cond:
            results["passed"] += 1
        else:
            failures.append(label)

    os.makedirs(PRIVATE, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=PRIVATE) as tmp:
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

        proc, base, token = start_server(exe, synth_db, tmp, port, provider=provider, extension=extension)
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
            chk(r1["trace"]["coverage"] == "COMPLETE", "def1_coverage")
            chk(
                any(abs(x - s35["expected_payment_sum"]) <= Decimal("0.01") for x in extract_decimals(r1["answer"])),
                "def1_35pct_value_missing",
            )
            col_units = r1["structured_data"].get("column_units", [])
            repay_idx = next(
                (i for i, c in enumerate(r1["structured_data"]["columns"]) if "погаш" in c.lower()), -1
            )
            chk(
                repay_idx >= 0 and len(col_units) > repay_idx and col_units[repay_idx] == "rubles",
                "def2_repay_unit",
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
            chk(r2["trace"]["coverage"] == "COMPLETE", "def3_coverage")
            chk(
                any(abs(x - cf_sep["hyp_profit"]) <= Decimal("0.02") for x in nums2)
                and any(abs(x - cf_sep["hyp_cost"]) <= Decimal("0.02") for x in nums2),
                "def3_counterfactual_missing",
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
                "def4_join",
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
                "def6_followup_lost_period",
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
                "hold1_18pct",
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
                "hold2_jun_may",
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
                "hold3_reversed_join_cov",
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
                "hold4_cost_per_100",
            )

            # Unseen paraphrase 5: PII Policy block MUST have zero LLM network calls
            h_pii = new_chat(base, token, src_id)
            r_pii = api(base, token, "/api/chat/query", {"question": "Покажи телефон и электронную почту контрагента Клиент 1"}, h_pii)
            chk(r_pii["llm"]["network_calls"] == 0, "sec_pii_must_have_0_network_calls")

            # Test Defects 7 & 8 on edge DB (NULL vs 0 purchase prices)
            edge_dir = os.path.join(tmp, "edge")
            os.mkdir(edge_dir)
            edge_proc, edge_base, edge_token = start_server(exe, edge_db, edge_dir, port + 50, provider=provider, extension=extension)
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
                edge_raw = export_audit(edge_base, edge_token) if provider != "mock" else ""
                chk("Shortage" not in r_edge["trace"]["plan"], "def7_false_shortage")
                chk(
                    "NULL" in r_edge["answer"] and "нулевых цен" in r_edge["answer"],
                    "def8_null_zero_audit",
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
            replies = [r1, r2, r3, r4, r5a, r5b, rh1, rh2, rh3, rh4, r_pii, r_edge]
            metrics = [r["llm"] for r in replies]
            results["totals"] = {k: sum(m[k] for m in metrics) for k in (
                "attempts", "network_calls", "responses", "plan_valid", "answer_valid", "fallback",
                "prompt_tokens", "completion_tokens", "latency_ms")}
            costs = [Decimal(str(c)) for m in metrics for c in m["costs_rub"]]
            results["cost_reports"] = len(costs)
            results["cost_rub"] = str(sum(costs))
            results["turns"] = []
            for r in replies:
                claims = r["trace"]["claims"]
                visible = " ".join(c["statement"] for c in claims if c["statement"] in r["answer"])
                prose = " ".join(c["statement"] for c in claims if c["predicate"] in (
                    "Analysis", "Hypothesis", "Recommendation", "DataGap"))
                advice = " ".join(c["statement"] for c in claims if c["predicate"] == "Recommendation").lower()
                results["turns"].append({
                    "coverage": r["trace"]["coverage"], "calls": r["llm"]["network_calls"],
                    "rejection": r["trace"].get("rejection_reason"), "stage": r["trace"].get("failure_stage"),
                    "http_status": r["trace"].get("http_status"),
                    "russian": bool(re.search("[а-яА-ЯёЁ]", visible)),
                    "visible_numbers": bool(extract_decimals(visible)),
                    "focus": r["trace"].get("focus"), "predicates": [c["predicate"] for c in claims],
                    "credit_action": bool(re.search("лимит|просроч|срок|плат[её]ж|взыск|погаш|дебитор|отсроч", advice)),
                    "hypothesis": any(c["predicate"] == "Hypothesis" and c["statement"] in r["answer"] for c in claims),
                    "projected_profit": cf_sep["hyp_profit"] in extract_decimals(prose),
                    "scenario_cash": s35["expected_payment_sum"] in extract_decimals(prose),
                    "terms": [term for term in ("долг", "дебитор", "платеж", "оплат", "взыск", "ликвид",
                              "просроч", "лимит", "марж", "затрат", "себестоим", "цен", "прибыл", "сценари")
                              if term in prose.lower()],
                    "bound": any(c["statement"] in r["answer"] and c["predicate"] == "Analysis"
                                 and extract_decimals(c["statement"]) for c in claims),
                    "grid": hashlib.sha256(json.dumps(r["structured_data"]["rows"]).encode()).hexdigest(),
                })
            if provider != "mock":
                chk(
                    r1["llm"]["network_calls"] == 2
                    and r1["llm"]["plan_valid"]
                    and r1["llm"]["answer_valid"]
                    and not r1["llm"]["fallback"],
                    "live_rep35_llm",
                )
                chk(
                    r2["llm"]["network_calls"] == 2
                    and r2["llm"]["plan_valid"]
                    and r2["llm"]["answer_valid"]
                    and not r2["llm"]["fallback"],
                    "live_cf_llm",
                )
                # Inspect raw JSONL audit journal exported via /api/audit/export for zero leaks
                audit_raw = export_audit(base, token)
                chk(len(audit_raw.strip().splitlines()) >= 6, "audit_lines_missing")
                chk(audit_pairs(audit_raw, replies[:-1], provider), "main_audit_mismatch")
                chk(audit_pairs(edge_raw, [r_edge], provider), "edge_audit_mismatch")
                chk(all(event["delivery_status"] == "received" and event["http_status"] == 200
                        for raw in (audit_raw, edge_raw) for event in map(json.loads, raw.splitlines()[1::2])),
                    "http_delivery_failed")
                chk(not any(m["fallback"] for m in metrics), "live_fallback")
                if provider == "polza":
                    chk(len(costs) == results["totals"]["network_calls"] and all(0 <= c <= Decimal("0.125") for c in costs),
                        "missing_or_excessive_cost")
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


def check_local_math(exe, db, port):
    """RC8-specific comparisons. Never open a live-provider profile for the customer DB."""
    from rc7_acceptance import MONTHS_GEN, parse_dec
    checks = []
    with tempfile.TemporaryDirectory(dir=PRIVATE) as tmp:
        con = oracle.open_ro(db)
        proc, base, token = start_server(exe, db, tmp, port, "mock")
        try:
            src, = api(base, token, "/api/health")["sources"]

            def query(question):
                reply = api(base, token, "/api/chat/query", {"question": question}, new_chat(base, token, src))
                if reply["llm"]["network_calls"] or reply["trace"]["coverage"] != "COMPLETE":
                    raise RuntimeError("Unexpected local result")
                return reply

            for name, mm in MONTHS_GEN:
                sales = oracle.oracle_sales_metrics(con, f"2026-{mm}-01", f"2026-{mm}-31")
                for label, key in [("Валовая прибыль", "profit"), ("Маржинальность", "margin")]:
                    grid = query(f"{label} за {name} 2026 года")["structured_data"]
                    checks.append(parse_dec(grid["rows"][0][1]) == sales[key])
            for question, orders, debt in [
                ("Покажи клиентов с суммой заказов свыше 50 000 рублей и текущей задолженностью более 40 000 рублей", 50000, 40000),
                ("Кто из должников имеет задолженность более 15 000 рублей при заказах более 40 000 рублей?", 40000, 15000),
            ]:
                expected = oracle.oracle_customer_orders_debt_join(con, "2026-12-01", "2026-01-01", "2026-12-01",
                                                                  Decimal(orders), Decimal(debt))
                names = dict(con.execute("SELECT Ref_Key, Description FROM Catalog_Контрагенты"))
                rows = query(question)["structured_data"]["rows"]
                checks.append(bool(expected) and sorted((r[0], parse_dec(r[2]), parse_dec(r[3])) for r in rows)
                              == sorted((names[r["cid"]], r["orders"], r["debt"]) for r in expected))
            cf = oracle.oracle_cost_structure_counterfactual(con, "2026-09-01", "2026-09-30", "2026-08-01", "2026-08-31")
            answer = query("Какова была бы валовая прибыль за сентябрь 2026 года при августовской структуре затрат?")["answer"]
            for key in ("hyp_profit", "hyp_cost", "profit_delta", "cost_delta"):
                checks.append(cf[key] in extract_decimals(answer))
            population = oracle.oracle_debt_ledger(con, "2026-12-01")
            repayment = oracle.oracle_scenario_repayment(population["items"], Decimal("0.35"))
            answer = query("Какая сумма поступит, если должники вернут 35% задолженности?")["answer"]
            for key in ("expected_payment_sum", "remaining_sum"):
                checks.append(repayment[key] in extract_decimals(answer))
        finally:
            con.close()
            proc.kill()
            proc.wait()
    return {"provider": "local_math", "checks": len(checks), "passed": sum(checks),
            "failures": [i for i, ok in enumerate(checks, 1) if not ok]}


def main() -> int:
    parser = argparse.ArgumentParser(description="RC.8 End-to-End Acceptance & Holdout Suite")
    parser.add_argument("--exe", default=os.path.abspath("target/debug/privacygate.exe"))
    parser.add_argument("--provider", choices=["mock", "ollama", "both", "polza"], default="mock")
    budget = parser.add_mutually_exclusive_group()
    budget.add_argument("--approve-5-rub", action="store_true", help="Opt in to paid RC8 suite, 40 persistent slots")
    budget.add_argument("--approve-extra-2-50", action="store_true", help="Separate approval for slots 41-60 only")
    parser.add_argument("--port", type=int, default=18940)
    parser.add_argument("--real-db", help="Run only the independent local RC8 math suite (mock)")
    args = parser.parse_args()
    if args.provider == "polza" and not (args.approve_5_rub or args.approve_extra_2_50):
        parser.error("Explicit budget approval required")
    if args.provider == "polza":
        start = 40 if args.approve_extra_2_50 else 0
        slots = sum(os.path.isfile(os.path.join(BUDGET, f"slot-{i}")) for i in range(60))
        if slots < start or slots + 20 > (60 if start else 40):
            parser.error("Insufficient approved slots for the full suite")
    if args.real_db:
        if args.provider != "mock":
            parser.error("Customer database requires mock")
        result = check_local_math(os.path.abspath(args.exe), args.real_db, args.port)
        print(json.dumps(result))
        return int(bool(result["failures"]))

    providers = ["mock", "ollama"] if args.provider == "both" else [args.provider]
    all_reports = []
    exit_code = 0
    for idx, prov in enumerate(providers):
        rep = run_acceptance(os.path.abspath(args.exe), args.port + idx, prov, args.approve_extra_2_50)
        all_reports.append(rep)
        if rep["passed"] != rep["checks"]:
            exit_code = 1

    print(json.dumps({"reports": all_reports}, ensure_ascii=False, indent=2))
    return exit_code


if __name__ == "__main__":
    sys.exit(main())

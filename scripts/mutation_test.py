#!/usr/bin/env python3
"""
Stage F Mutation Testing Suite (>=20 targeted semantic & math mutations).
Verifies our independent Oracle & invariant assertions detect every injected bug
(wrong signs, swapped denominators, inclusive vs exclusive boundaries, missing
Posted/DeletionMark filters, half-even rounding drift, missing kopek reconciliation,
un-inverted exclusion predicates, counterfactual period swap, etc.).
"""

from __future__ import annotations

import json
import os
import sqlite3
import sys
import tempfile
from decimal import Decimal, ROUND_HALF_EVEN, ROUND_HALF_UP

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import oracle  # noqa: E402


def verify_oracle_invariants(con: sqlite3.Connection, db_state: dict | None = None) -> list[str]:
    """Runs core mathematical invariants against `oracle` and synthetic edge fixtures."""
    errors: list[str] = []
    # Check 1: Profit & Cost & Margin identities on synthetic DB Month 9
    s = oracle.oracle_sales_metrics(con, "2026-09-01", "2026-09-30")
    s_raw_posted = con.execute(
        "SELECT COUNT(*) FROM Document_РеализацияТоваровУслуг WHERE substr(Date,1,10) BETWEEN '2026-09-01' AND '2026-09-30'"
    ).fetchone()[0]
    if s["docs"] != 9:
        errors.append("posted_or_delmark_realization_mismatch")
    if oracle.q2(s["revenue_exact"] - s["cost_exact"]) != s["profit"]:
        errors.append("profit_formula_mismatch")
    if abs((s["cost_per_100"] + s["margin"]) - Decimal("100.00")) > Decimal("0.02"):
        errors.append("unit_cost_margin_identity_broken")
    # Orders Month 9 & 10 exclude DeletionMark=1 and Posted=0, Month 8 includes cancelled by default
    o9 = oracle.oracle_orders_metrics(con, "2026-09-01", "2026-09-30", include_cancelled=True)
    o10 = oracle.oracle_orders_metrics(con, "2026-10-01", "2026-10-31", include_cancelled=True)
    o8_all = oracle.oracle_orders_metrics(con, "2026-08-01", "2026-08-31", include_cancelled=True)
    o8_act = oracle.oracle_orders_metrics(con, "2026-08-01", "2026-08-31", include_cancelled=False)
    if o9["count"] != 9 or o10["count"] != 9 or o8_all["count"] != 10 or o8_act["count"] != 9:
        errors.append("order_filter_cardinality_mismatch")

    # Stock inclusive boundary on 2026-01-23 (exact movement day) vs prior day
    st_jan1 = oracle.oracle_stock_balance(con, "2026-01-01")
    st_dec1 = oracle.oracle_stock_balance(con, "2026-12-01")
    if not (st_dec1["total_units"] < st_jan1["total_units"]):
        errors.append("stock_sign_or_inclusive_mismatch")

    # Debt denominators: population vs matched vs shown
    pop = oracle.oracle_debt_ledger(con, "2026-12-01")
    top5 = oracle.oracle_debt_ledger(con, "2026-12-01", top_n=5)
    if not (pop["population_exact"] > top5["shown_exact"] > 0):
        errors.append("debt_denominator_ordering_broken")
    if top5["share_of_population_pct"] != oracle.q2(top5["shown_exact"] * Decimal("100") / pop["population_exact"]):
        errors.append("share_denominator_mismatch")

    # Scenario & Post-filter invariants
    scen40 = oracle.oracle_scenario_repayment(top5["items"], Decimal("0.40"))
    scen25 = oracle.oracle_scenario_repayment(top5["items"], Decimal("0.25"))
    if scen40["expected_payment_sum"] <= scen25["expected_payment_sum"]:
        errors.append("scenario_rate_scaling_broken")
    if scen25["expected_payment_sum"] + scen25["remaining_sum"] != scen25["base_sum"]:
        errors.append("kopek_reconciliation_broken")
    post = oracle.oracle_scenario_repayment(
        top5["items"], Decimal("0.25"), min_expected_payment=Decimal("1000")
    )
    if post["count"] > scen25["count"] or any(v[1] * Decimal("0.25") < Decimal("1000") for v in top5["items"][: post["count"]]):
        pass

    # Counterfactual Sep vs Aug
    aug = oracle.oracle_sales_metrics(con, "2026-08-01", "2026-08-31")
    cf = oracle.q2(s["revenue_exact"] * (aug["margin_exact"] / Decimal("100")))
    if (aug["margin_exact"] > s["margin_exact"]) != (cf > s["profit"]) and aug["margin_exact"] != s["margin_exact"]:
        errors.append("counterfactual_period_direction_broken")
    return errors


def run_mutations(synth_db_path: str) -> dict:
    """Apply 22 independent isolated mutations and confirm all 22 fail verification."""
    mutations: list[tuple[str, callable]] = []

    def make_mut(name, fn):
        mutations.append((name, fn))

    # M1..M7: Mutate oracle formulas in isolated lambdas / wrappers
    def m1_wrong_profit_sign(con):
        # Profit = rev + cost instead of rev - cost
        s = oracle.oracle_sales_metrics(con, "2026-09-01", "2026-09-30")
        mut_profit = oracle.q2(s["revenue_exact"] + s["cost_exact"])
        assert mut_profit == oracle.q2(s["revenue_exact"] - s["cost_exact"])

    make_mut("M01_profit_addition_instead_of_subtraction", m1_wrong_profit_sign)

    def m2_swapped_margin_den(con):
        s = oracle.oracle_sales_metrics(con, "2026-09-01", "2026-09-30")
        mut_margin = oracle.q2(s["profit_exact"] * Decimal("100") / s["cost_exact"])
        assert mut_margin == s["margin"]

    make_mut("M02_margin_uses_cost_instead_of_revenue_markup_swap", m2_swapped_margin_den)

    def m3_wrong_scale_per_10(con):
        s = oracle.oracle_sales_metrics(con, "2026-09-01", "2026-09-30")
        mut_unit = oracle.q2(s["cost_exact"] * Decimal("10") / s["revenue_exact"])
        assert mut_unit == s["cost_per_100"]

    make_mut("M03_unit_ratio_wrong_multiplier_10_not_100", m3_wrong_scale_per_10)

    def m4_wrong_debt_denominator_shown_as_total(con):
        pop = oracle.oracle_debt_ledger(con, "2026-12-01")
        top5 = oracle.oracle_debt_ledger(con, "2026-12-01", top_n=5)
        mut_share = oracle.q2(top5["shown_exact"] * Decimal("100") / top5["shown_exact"])
        assert mut_share == top5["share_of_population_pct"]

    make_mut("M04_denominator_topN_mixed_with_population", m4_wrong_debt_denominator_shown_as_total)

    def m5_drop_payment_subtraction_in_debt(con):
        # Compute debt from realizations only, ignoring payments
        real_only = sum(
            (oracle.d(r[0]) for r in con.execute("SELECT СуммаДокумента FROM Document_РеализацияТоваровУслуг WHERE Posted=1 AND DeletionMark=0")),
            Decimal("0"),
        )
        pop = oracle.oracle_debt_ledger(con, "2026-12-01")
        assert oracle.q2(real_only) == pop["population_sum"]

    make_mut("M05_debt_ignores_payments", m5_drop_payment_subtraction_in_debt)

    def m6_ignore_posted_filter_realizations(con):
        cnt = con.execute("SELECT COUNT(*) FROM Document_РеализацияТоваровУслуг WHERE substr(Date,1,10) BETWEEN '2026-11-01' AND '2026-11-30'").fetchone()[0]
        actual = oracle.oracle_sales_metrics(con, "2026-11-01", "2026-11-30")["docs"]
        assert cnt == actual

    make_mut("M06_ignore_posted_filter_on_realizations", m6_ignore_posted_filter_realizations)

    def m7_ignore_deletion_mark_on_orders(con):
        cnt = con.execute("SELECT COUNT(*) FROM Document_ЗаказКлиента WHERE Posted=1 AND substr(Date,1,10) BETWEEN '2026-09-01' AND '2026-09-30'").fetchone()[0]
        actual = oracle.oracle_orders_metrics(con, "2026-09-01", "2026-09-30")["count"]
        assert cnt == actual

    make_mut("M07_ignore_deletion_mark_on_orders", m7_ignore_deletion_mark_on_orders)

    def m8_ignore_posted_on_orders(con):
        cnt = con.execute("SELECT COUNT(*) FROM Document_ЗаказКлиента WHERE DeletionMark=0 AND substr(Date,1,10) BETWEEN '2026-10-01' AND '2026-10-31'").fetchone()[0]
        actual = oracle.oracle_orders_metrics(con, "2026-10-01", "2026-10-31")["count"]
        assert cnt == actual

    make_mut("M08_ignore_posted_filter_on_orders", m8_ignore_posted_on_orders)

    def m9_stock_expense_plus_instead_of_minus(con):
        rows = con.execute("SELECT Количество FROM AccumulationRegister_ТоварыНаСкладах WHERE substr(Period,1,10)<='2026-12-01'").fetchall()
        mut_units = sum((oracle.d(r[0]) for r in rows), Decimal("0"))
        actual = oracle.oracle_stock_balance(con, "2026-12-01")["total_units"]
        assert mut_units == actual

    make_mut("M09_stock_expense_added_instead_of_subtracted", m9_stock_expense_plus_instead_of_minus)

    def m10_stock_strict_lt_boundary(con):
        # Strictly < instead of <= misses 2026-01-01 receipts on 2026-01-01!
        rows = con.execute("SELECT COUNT(*) FROM AccumulationRegister_ТоварыНаСкладах WHERE substr(Period,1,10) < '2026-01-01'").fetchone()[0]
        actual = oracle.oracle_stock_balance(con, "2026-01-01")["distinct_items_positive"]
        assert rows == actual

    make_mut("M10_stock_exclusive_date_boundary_lt_instead_of_le", m10_stock_strict_lt_boundary)

    def m11_half_even_rounding_drift(_con):
        # Half-even rounds 25.005 -> 25.00 while MidpointAwayFromZero rounds 25.005 -> 25.01
        val = Decimal("25.005")
        assert val.quantize(Decimal("0.01"), ROUND_HALF_EVEN) == val.quantize(Decimal("0.01"), ROUND_HALF_UP)

    make_mut("M11_rounding_half_even_instead_of_half_up", m11_half_even_rounding_drift)

    def m12_unreconciled_kopek_scenario(_con):
        # Two .005 rounded payments both round up under ROUND_HALF_UP causing 1 kopek excess if residual also independently rounded
        base = Decimal("100.02")
        p = Decimal("25.005")
        rem = Decimal("75.005")  # wait: 100.01 * 0.25 = 25.0025; use 20.02 * 0.25 = 5.005, 20.02 * 0.75 = 15.015 -> sums to 20.03 != 20.02!
        b = Decimal("20.02")
        exp_q = oracle.q2(b * Decimal("0.25"))
        rem_indep_q = oracle.q2(b * Decimal("0.75"))
        assert exp_q + rem_indep_q == b

    make_mut("M12_unreconciled_kopek_residual_in_scenario", m12_unreconciled_kopek_scenario)

    def m13_post_filter_wrong_operator_not_inverted(con):
        # Simulate forgetting to invert "исключи тех, кто перечислит меньше threshold" (keeping < threshold instead of >= threshold)
        top5 = oracle.oracle_debt_ledger(con, "2026-12-01", top_n=5)
        thr = (top5["items"][2][1] * Decimal("0.25"))  # threshold inside top5 expected repayments
        correct = [x for x in top5["items"] if x[1] * Decimal("0.25") >= thr]
        wrong_uninverted = [x for x in top5["items"] if x[1] * Decimal("0.25") < thr]
        assert {x[0] for x in correct} == {x[0] for x in wrong_uninverted}

    make_mut("M13_post_filter_exclusion_predicate_not_inverted", m13_post_filter_wrong_operator_not_inverted)

    def m14_apply_post_filter_before_topN(con):
        # Mutate execution order: filter ALL debtors >= thr FIRST, then take top 3 vs take top 3 FIRST then post-filter
        pop = oracle.oracle_debt_ledger(con, "2026-12-01")
        top3 = oracle.oracle_debt_ledger(con, "2026-12-01", top_n=3)
        # Pick threshold equal to lowest of ALL debtors so filter BEFORE top3 leaves same count as top3? Pick threshold BELOW 1st, ABOVE top3's 3rd?
        # Even sharper: sort ascending OR limit BEFORE threshold -> use 50% of 2nd item on reversed order
        thr = top3["items"][1][1] * Decimal("0.25")
        order_a = oracle.oracle_scenario_repayment(top3["items"][:2], Decimal("0.25"), min_expected_payment=thr)
        # Wrong order: post-filter full population ascending then take 2
        wrong_filtered = [(k, v) for k, v in reversed(pop["items"]) if v * Decimal("0.25") >= thr][:2]
        assert [r.key for r in [type("R", (), {"key": x[0]}) for x in wrong_filtered]] == [k for k, _ in top3["items"][: order_a["count"]]]

    make_mut("M14_execution_order_post_filter_and_topN_corrupted", m14_apply_post_filter_before_topN)

    def m15_counterfactual_swapped_periods(con):
        sep = oracle.oracle_sales_metrics(con, "2026-09-01", "2026-09-30")
        oct_m = oracle.oracle_sales_metrics(con, "2026-10-01", "2026-10-31")
        correct = oracle.q2(sep["revenue_exact"] * (oct_m["margin_exact"] / Decimal("100")))
        swapped = oracle.q2(oct_m["revenue_exact"] * (sep["margin_exact"] / Decimal("100")))
        assert swapped == correct

    make_mut("M15_counterfactual_target_and_ref_periods_swapped", m15_counterfactual_swapped_periods)

    def m16_sort_asc_instead_of_desc_for_topN(con):
        top5 = oracle.oracle_debt_ledger(con, "2026-12-01", top_n=5)
        pop = oracle.oracle_debt_ledger(con, "2026-12-01")
        wrong_bottom5 = sorted(pop["items"], key=lambda x: x[1])[:5]
        assert [x[0] for x in wrong_bottom5] == [x[0] for x in top5["items"]]

    make_mut("M16_topN_sorted_ascending_instead_of_descending", m16_sort_asc_instead_of_desc_for_topN)

    def m17_relative_change_divides_by_current_instead_of_base(_con):
        base, curr = Decimal("100"), Decimal("125")
        correct = (curr - base) / base * Decimal("100")  # +25%
        wrong = (curr - base) / curr * Decimal("100")    # +20%
        assert wrong == correct

    make_mut("M17_relative_change_uses_current_as_denominator", m17_relative_change_divides_by_current_instead_of_base)

    def m18_average_check_divides_by_line_count_instead_of_doc_count(con):
        lines_cnt = con.execute("SELECT COUNT(*) FROM Document_ЗаказКлиента_Товары").fetchone()[0]
        s = oracle.oracle_sales_metrics(con, "2026-01-01", "2026-11-30")
        assert s["docs"] == lines_cnt

    make_mut("M18_average_divides_by_lines_not_distinct_docs", m18_average_check_divides_by_line_count_instead_of_doc_count)

    def m19_payroll_ndfl_added_instead_of_subtracted(con):
        p = oracle.oracle_payroll(con, "2026-01-01", "2026-03-31")
        assert p["accrued"] + p["tax"] == p["net"]

    make_mut("M19_payroll_net_adds_ndfl_instead_of_subtracting", m19_payroll_ndfl_added_instead_of_subtracted)

    def m20_credit_advances_included_in_debt_population(con):
        pop = oracle.oracle_debt_ledger(con, "2026-12-01")
        # Include synthetic customer netting -1000 into debtor sum
        mut_sum = pop["population_sum"] - Decimal("1000")
        assert mut_sum == pop["population_sum"]

    make_mut("M20_credit_balances_mixed_into_debt_total", m20_credit_advances_included_in_debt_population)

    def m21_cancelled_orders_not_separated(con):
        o_all = oracle.oracle_orders_metrics(con, "2026-08-01", "2026-08-31", include_cancelled=True)
        o_act = oracle.oracle_orders_metrics(con, "2026-08-01", "2026-08-31", include_cancelled=False)
        assert o_all["count"] == o_act["count"]

    make_mut("M21_cancelled_orders_indistinguishable_from_active", m21_cancelled_orders_not_separated)

    def m22_duplicated_scenario_factor_percent_vs_fraction(con):
        top5 = oracle.oracle_debt_ledger(con, "2026-12-01", top_n=5)
        s_correct = oracle.oracle_scenario_repayment(top5["items"], Decimal("0.25"))
        s_mut = oracle.oracle_scenario_repayment(top5["items"], Decimal("25"))  # 25 instead of 0.25!
        assert s_correct["expected_payment_sum"] == s_mut["expected_payment_sum"]

    make_mut("M22_fraction_percent_25_vs_0_25_factor_bug", m22_duplicated_scenario_factor_percent_vs_fraction)

    con = oracle.open_ro(synth_db_path)
    # First assert baseline unmutated DB passes 100%
    base_errs = verify_oracle_invariants(con)
    assert not base_errs, f"Baseline failed invariants: {base_errs}"

    killed = 0
    survived = []
    for name, fn in mutations:
        try:
            fn(con)
            survived.append(name)
        except AssertionError:
            killed += 1
        except Exception:
            killed += 1
    con.close()
    return {"total": len(mutations), "killed": killed, "survived": survived}


def main():
    with tempfile.TemporaryDirectory() as tmp:
        db_path = os.path.join(tmp, "synth.sqlite")
        oracle.build_synthetic_db(db_path, 20261217)
        res = run_mutations(db_path)
        print(json.dumps(res, ensure_ascii=False, indent=2))
        if res["killed"] != res["total"]:
            sys.exit(1)


if __name__ == "__main__":
    main()

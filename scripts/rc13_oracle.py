"""Local, read-only API comparisons. Only anonymous check outcomes leave the process."""
import os
import socket
import sys
import tempfile
from decimal import Decimal as D

import oracle
from rc8_acceptance import PRIVATE, api, new_chat, start_server


def verify(db, work, demo):
    con = oracle.open_ro(db)
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    proc, url, token = start_server(os.path.abspath("target/debug/privacygate.exe"), db, work, port, "mock")
    failures = 0
    try:
        source, = api(url, token, "/api/health")["sources"]

        def ask(question):
            res = api(url, token, "/api/chat/query", {"question": question}, new_chat(url, token, source))
            assert res["llm"]["network_calls"] == 0
            return res

        def month(m):
            return oracle.oracle_sales_metrics(con, f"2026-{m}-01", f"2026-{m}-30")
        sep, nov = month("09"), month("11")
        rev, cost = nov["revenue_exact"], nov["cost_exact"]
        assert rev - cost == nov["profit_exact"]
        a, b = rev * D("1.07") - cost, rev - cost * D(".91")
        gap = oracle.q2(abs(a-b))
        if demo:
            assert gap == D(os.environ["PRIVACYGATE_RC13_EXPECTED_GAP"])
        questions = [
            "Сравни сентябрь и ноябрь. Стала ли компания эффективнее зарабатывать деньги? Может ли рост выручки сопровождаться ухудшением финансового результата? Объясни на наших показателях.",
            "Что будет с прибылью компании за ноябрь 2026, если выручка вырастет на 7%, а себестоимость останется неизменной?",
            "Что будет с прибылью за ноябрь 2026 при снижении себестоимости на 9% и неизменной выручке?",
            "За ноябрь 2026 что выгоднее: рост выручки на 7% при неизменных затратах или снижение себестоимости на 9% при прежней выручке?",
            "Покажи топ-5 клиентов по выручке за ноябрь 2026, их прибыль и маржинальность.",
            "Покажи топ-5 клиентов по выручке за ноябрь 2026 и их текущую задолженность.",
            "Покажи топ-5 клиентов по выручке за ноябрь 2026, прибыль, маржинальность, средний чек, наценку и текущую задолженность. Оцени риски и дай рекомендации.",
            "Что будет с прибылью за ноябрь 2026, если выручка вырастет на 7%, а расходы снизятся?",
        ]
        sales, balances = {}, {}
        for key, name in con.execute("SELECT Ref_Key,Description FROM Catalog_Контрагенты WHERE DeletionMark=0"):
            sales[key] = [name, D(0), D(0), D(0), 0]
        for table, sign in [("РеализацияТоваровУслуг", 1), ("ПоступлениеДенежныхСредств", -1)]:
            table = "Document_" + table
            for key, day, value in con.execute(f"""SELECT Контрагент_Key, substr(Date,1,10), CAST(СуммаДокумента AS TEXT)
                FROM {table} d WHERE substr(Date,1,10)<='2026-12-01' {oracle.active_sql(con, table, 'd')}"""):
                balances[key] = balances.get(key, D(0)) + sign*D(value)
                if key in sales and sign == 1 and day.startswith("2026-11"):
                    sales[key][1] += D(value)
                    sales[key][4] += 1
        for key, amount, qty, price in con.execute("""SELECT r.Контрагент_Key, l.Сумма, l.Количество, i.ЦенаЗакупки
             FROM Document_РеализацияТоваровУслуг r JOIN Document_ЗаказКлиента o ON r.ЗаказКлиента_Key=o.Ref_Key
             JOIN Document_ЗаказКлиента_Товары l ON l.Ref_Key=o.Ref_Key JOIN Catalog_Номенклатура i ON i.Ref_Key=l.Номенклатура_Key
             WHERE substr(r.Date,1,7)='2026-11' AND r.Posted=1 AND r.DeletionMark=0 AND o.Posted=1 AND o.DeletionMark=0 AND i.DeletionMark=0"""):
            if key in sales:
                c = oracle.d(qty)*oracle.d(price)
                sales[key][2] += oracle.d(amount)-c
                sales[key][3] += c
        top = sorted((k for k in sales if sales[k][4]), key=lambda k: (-sales[k][1], k))[:5]
        assert len(top) == 5
        for i, question in enumerate(questions, 1):
            result = ask(question)
            trace, grid, answer = result["trace"], result["structured_data"], result["answer"]
            try:
                assert (trace["coverage"] == "COMPLETE") == (i != 8)
                if i != 8:
                    assert all(o["satisfied"] for o in trace["obligations"])
                cols, rows = grid["columns"], grid["rows"]
                def index(prefix):
                    return next(j for j, c in enumerate(cols) if c.startswith(prefix))
                if i == 1:
                    assert len(rows) == 2 and "эффектив" in answer.lower() and "себестоимость в рублях" in answer
                    for row, metrics in zip(rows, (sep, nov)):
                        for label, field in [("Выручка","revenue"),("Валовая прибыль","profit"),("Маржинальность","margin")]:
                            assert D(row[index(label)]) == metrics[field]
                if i in (2,3,4):
                    scenarios = result["sections"][0]["scenarios"]["rows"]
                    assert len(scenarios) == (3 if i == 4 else 2)
                    for j, profit in enumerate(([a] if i == 2 else [b] if i == 3 else [a,b]), 1):
                        assert answer.count(f"Сценарий {j} (") == 1
                        assert str(oracle.q2(profit)) in answer
                        assert D(scenarios[j][1]) == oracle.q2(profit)
                    if i == 4:
                        assert f"выгоднее сценарий {1 if a>b else 2}" in answer and str(gap) in answer
                if i in (5,6,7):
                    assert not result["llm"]["answer_valid"]
                    assert len(rows) == 5 and cols.count("Контрагент") == 1
                    for row, key in zip(rows, top):
                        name, r, p, c, n = sales[key]
                        assert row[index("Контрагент")] == name and row[index("Период")].startswith("2026-11")
                        expected = {"Выручка":r}
                        if i != 6:
                            expected.update({"Валовая прибыль":p, "Маржинальность":100*p/r})
                        if i != 5:
                            expected["Задолженность на 2026-12-01"] = balances[key]
                        if i == 7:
                            expected.update({"Средний чек":r/n, "Наценка":100*p/c})
                            assert "риск" in answer.lower() and "рекоменд" in answer.lower()
                        for label, val in expected.items():
                            assert D(row[index(label)]) == oracle.q2(val)
                print(i, "PASS")
            except (AssertionError, StopIteration, ArithmeticError, IndexError) as err:
                failures += 1
                print(i, "FAIL", trace["coverage"], "check", err.__traceback__.tb_lineno,
                      [o["requirement"] for o in trace["obligations"] if not o["satisfied"]])
        return failures
    finally:
        con.close()
        proc.kill()
        proc.wait()


if __name__ == "__main__":
    if not __debug__:
        sys.exit(2)
    try:
        with tempfile.TemporaryDirectory(dir=PRIVATE) as work:
            demo = sys.argv[1:] == ["--demo"]
            db = os.path.join(PRIVATE, "uchebnye-dannye", "company.sqlite") if demo else os.path.join(work,"synthetic.sqlite")
            if not demo:
                oracle.build_synthetic_db(db, seed=20261219)
            sys.exit(verify(db, work, demo))
    except Exception as error:
        sys.exit(f"{type(error).__name__} check {error.__traceback__.tb_next.tb_lineno if error.__traceback__.tb_next else 0}")

"""Independent SQL/Decimal check through the normal local API, synthetic Mock only."""
import os
import re
import socket
import tempfile
from decimal import Decimal

import oracle
from rc8_acceptance import PRIVATE, api, new_chat, start_server


def check():
    exe = os.path.abspath("target/debug/privacygate.exe")
    with tempfile.TemporaryDirectory(dir=PRIVATE) as work:
        db = os.path.join(work, "synthetic.sqlite")
        oracle.build_synthetic_db(db, seed=20261218)
        con = oracle.open_ro(db)
        base = oracle.oracle_sales_metrics(con, "2026-09-01", "2026-09-30")
        con.close()
        revenue, cost = base["revenue_exact"], base["cost_exact"]
        assert revenue > 0 and revenue - cost == base["profit_exact"]
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        proc, url, token = start_server(exe, db, work, port, "mock")
        try:
            source, = api(url, token, "/api/health")["sources"]
            cases = [
                ("growth", "Что будет с прибылью за сентябрь 2026, если выручка вырастет на 7%, а затраты останутся неизменными?", [(7, 0)]),
                ("cost", "Если в сентябре 2026 снижение себестоимости на 9%, а выручка без изменений — какая будет прибыль?", [(0, -9)]),
                ("joint", "При одновременном росте выручки на 10% и снижении себестоимости на 5% за сентябрь 2026 пересчитай прибыль", [(10, -5)]),
                ("alternatives", "За сентябрь 2026 что выгоднее: рост выручки на 7% при неизменных затратах или снижение себестоимости на 9% при прежней выручке?", [(7, 0), (0, -9)]),
                ("fractional", "За сентябрь 2026 что выгоднее: рост выручки на 1,5% при неизменных затратах или снижение себестоимости на 12% при прежней выручке?", [(Decimal("1.5"), 0), (0, -12)]),
                ("missing", "Что будет с прибылью за сентябрь 2026, если выручка вырастет на 7%, а затраты снизятся?", []),
                ("incomplete", "За сентябрь 2026 что выгоднее: рост выручки на 7% или снижение себестоимости?", []),
            ]
            failed = 0
            for name, question, rates in cases:
                reply = api(url, token, "/api/chat/query", {"question": question}, new_chat(url, token, source))
                trace = reply["trace"]
                assert not reply["llm"]["network_calls"]
                try:
                    assert (trace["coverage"] == "COMPLETE") == bool(rates)
                    if rates:
                        assert all(o["satisfied"] for o in trace["obligations"])
                        assert any(o["requirement"] == "Counterfactual" for o in trace["obligations"])
                    profits = []
                    for i, (dr, dc) in enumerate(rates, 1):
                        r = revenue * (100 + dr) / 100
                        c = cost * (100 + dc) / 100
                        p = r - c
                        profits.append(p)
                        rows = [s for s in reply["answer"].splitlines() if f"Сценарий {i} (" in s]
                        assert rows
                        for row in rows:
                            numbers = re.findall(r"[-+]?\d+\.\d+", row.split("прогнозная выручка")[-1])
                            expected = list(map(oracle.q2, (r, c, p, p-base["profit_exact"], 100*p/r)))
                            assert len(numbers) == len(expected)
                            for field, got, wanted in zip(("revenue","cost","profit","delta","margin"), numbers, expected):
                                assert Decimal(got) == wanted, field
                    if len(profits) == 2:
                        assert f"выгоднее сценарий {profits.index(max(profits))+1}" in reply["answer"]
                    print(name, "PASS")
                except AssertionError as error:
                    failed += 1
                    print(name, "FAIL", trace["coverage"], "check", error.__traceback__.tb_lineno, str(error))
            return failed
        finally:
            proc.kill()
            proc.wait()


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit(2)
    try:
        raise SystemExit(check())
    except Exception as error:
        raise SystemExit(type(error).__name__)

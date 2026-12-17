"""Open synthetic fixture and independent post-UI checks. Never open a configured source."""
import json
import os
import sqlite3
import sys
from decimal import Decimal

import oracle

DB = ".private/rc11-synthetic.sqlite"


def build():
    os.makedirs(".private", exist_ok=True)
    if os.path.islink(DB):
        raise ValueError
    oracle.build_synthetic_db(DB)
    con = sqlite3.connect(DB)
    with con:
        for i in range(12):
            party = f"lab-{i:02}"
            con.execute("INSERT INTO Catalog_Контрагенты(Ref_Key,Description,DeletionMark) VALUES(?,?,0)",
                        (party, f"Покупатель {i + 1}"))
            sales = 400000 + i * 57000
            for j in range(2):
                key = f"{party}-{j}"
                amount = str(sales // 2)
                con.execute("""INSERT INTO Document_ЗаказКлиента
                    VALUES(?,?,'2026-10-12',1,0,'org-1',?,'emp-1','Закрыт',?,'','')""",
                            (key, key, party, amount))
                con.execute("""INSERT INTO Document_ЗаказКлиента_Товары
                    VALUES(?,1,'item-1','wh-1',?,?,'0',?)""", (key, str(130 + i), amount, amount))
                con.execute("""INSERT INTO Document_РеализацияТоваровУслуг
                    VALUES(?,?,'2026-10-13',1,0,?,'org-1',?,?)""", (key, key, key, party, amount))
            debt = 150000 if i == 1 else 185000 + (i * 13 % 11) * 17000
            for day, payment in [("2026-11-18", sales - debt), ("2026-12-02", 50000)]:
                con.execute("""INSERT INTO Document_ПоступлениеДенежныхСредств
                    VALUES(?,?,?,1,'org-1',?,NULL,?,'')""", (party + day, party, day, party, str(payment)))
    con.close()


def money(row):
    return [oracle.q2(v) for v in row]


def check(path, execution=False):
    if ".private" not in os.path.abspath(path).split(os.sep):
        raise ValueError
    with open(path, encoding="utf-8") as file:
        replies = json.load(file)
    assert len(replies) == 4
    con = oracle.open_ro(DB)
    def month(m):
        x = oracle.oracle_sales_metrics(con, m + "-01", m + "-31")
        r, c, p = (x[k + "_exact"] for k in ("revenue", "cost", "profit"))
        assert r - c == p
        return r, c, p, 100 * p / r

    def comparison(values):
        a, b = values
        return [money(a), money(b), money([y-x for x, y in zip(a, b)])]

    months = [month("2026-07"), month("2026-10")]
    fact = month("2026-11")
    r, c = fact[0] * Decimal(".92"), fact[1] * Decimal(".88")
    expected = [
        comparison([(1000*p/r, r * Decimal(".60")) for r, c, p, _ in months]),
        comparison(months), None, [money(fact), money([r, c, r-c, (r-c)*100/r])]
    ]
    joined = oracle.oracle_customer_orders_debt_join(con, "2026-12-01", "2026-10-01", "2026-10-31",
                                                     Decimal(400000), Decimal(150000))
    joined.sort(key=lambda t: (-t["debt"]/t["orders"], t["cid"]))
    assert len(joined) > 7 and joined[:7] != sorted(joined, key=lambda t: -t["debt"])[:7]
    names = dict(con.execute("SELECT Ref_Key, Description FROM Catalog_Контрагенты"))
    expected[2] = [money([t["orders"], t["debt"], 100*t["debt"]/t["orders"]]) for t in joined[:7]]
    labels = [["2026-07", "2026-10", "Изменение"]]*2 + [[names[t["cid"]] for t in joined[:7]], ["Факт", "Сценарий"]]
    passed = 0
    for i, reply in enumerate(replies):
        try:
            if execution:
                assert reply["status"] == "execution" and reply["trace"]
            else:
                assert reply["status"] == "ok" and reply["answer"].strip() and reply["trace"]
            assert [row[0] for row in reply["rows"]] == labels[i]
            assert [[Decimal(x) for x in row[1:]] for row in reply["rows"]] == expected[i]
            assert len(reply["columns"]) == len(expected[i][0])+1
            if i == 2:
                assert reply["count"] == len(joined)
                assert Decimal(reply["total"]) == sum(t["debt"] for t in joined[:7])
            passed += 1
            print(f"T0{i+1} {'execution only' if execution else 'UI + Oracle'} PASS")
        except (KeyError, ValueError, AssertionError, ArithmeticError, TypeError):
            print(f"T0{i+1} FAIL")
    con.close()
    return passed == 4


if __name__ == "__main__":
    try:
        if sys.argv[1:] == ["build"]:
            build()
        elif __debug__ and sys.argv[1] in ("check", "execution"):
            sys.exit(0 if check(sys.argv[2], sys.argv[1] == "execution") else 1)
        else:
            raise ValueError
    except Exception:
        sys.exit("Fixture or independent verification unavailable")

"""Sales pack tool: answer request runes from the synthetic orders table.

Reads runes on stdin, prints result runes on stdout, nothing else.
Notes and "not run" messages go to stderr. Loads data/orders.csv into an
in-memory sqlite3 database and answers with SQL. Standard library only.
"""

import csv
import os
import sqlite3
import sys

from runes import Pack, money, note

HERE = os.path.dirname(os.path.abspath(__file__))
GROUP_COL = {"product": "sku", "region": "region", "channel": "channel"}


def load_db():
    db = sqlite3.connect(":memory:")
    db.execute(
        "CREATE TABLE orders (order_id INTEGER, date TEXT, sku TEXT, region TEXT,"
        " channel TEXT, units INTEGER, amount_cents INTEGER, refund_cents INTEGER)"
    )
    with open(os.path.join(HERE, "data", "orders.csv"), newline="", encoding="utf-8") as f:
        rows = [
            (int(r["order_id"]), r["date"], r["sku"], r["region"], r["channel"],
             int(r["units"]), int(r["amount_cents"]), int(r["refund_cents"]))
            for r in csv.DictReader(f)
        ]
    db.executemany("INSERT INTO orders VALUES (?,?,?,?,?,?,?,?)", rows)
    return db


def period_filter(f):
    sql, args = "date BETWEEN ? AND ?", [f["start"], f["end"]]
    for key in ("region", "channel"):
        if f.get(key):
            sql += f" AND {key} = ?"
            args.append(f[key])
    return sql, args


def revenue(db, pack, f):
    where, args = period_filter(f)
    orders, gross, refunded = db.execute(
        f"SELECT COUNT(*), COALESCE(SUM(amount_cents), 0), COALESCE(SUM(refund_cents), 0)"
        f" FROM orders WHERE {where}", args).fetchone()
    if orders == 0:
        note(f"no orders in {f['start']}..{f['end']} with the given filters; totals are zero")
    print(pack.rune(
        "TAKINGS", start=f["start"], end=f["end"],
        region=f.get("region"), channel=f.get("channel"),
        orders=orders, gross=money("USD", gross / 100),
        refunded=money("USD", refunded / 100), net=money("USD", (gross - refunded) / 100),
    ))


def topsell(db, pack, f):
    by = f.get("by", "product")
    metric = f.get("metric", "sales")
    limit = int(f.get("limit", 5))
    col = GROUP_COL[by]
    where, args = period_filter(f)
    if metric == "sales":
        amount = "SUM(amount_cents - refund_cents)"
        units = "SUM(units)"
        having = ""
    else:
        amount = "SUM(refund_cents)"
        units = "SUM(CASE WHEN refund_cents > 0 THEN units ELSE 0 END)"
        having = " HAVING SUM(refund_cents) > 0"
    rows = db.execute(
        f"SELECT {col}, {units}, {amount} AS amt FROM orders WHERE {where}"
        f" GROUP BY {col}{having} ORDER BY amt DESC, {col} ASC LIMIT ?",
        args + [limit]).fetchall()
    if not rows:
        note(f"no {metric} rows for {f['start']}..{f['end']} with the given filters")
    for rank, (item, units, amt) in enumerate(rows, start=1):
        print(pack.rune(
            "RANKED", rank=rank, by=by, metric=metric, item=item,
            units=units, amount=money("USD", amt / 100),
        ))


def trend(db, pack, f):
    months = int(f.get("months", 6))
    rows = db.execute(
        "SELECT substr(date, 1, 7) AS m, COUNT(*),"
        " SUM(amount_cents - refund_cents) FROM orders GROUP BY m ORDER BY m"
    ).fetchall()
    window = rows[-months:]
    for i, (m, orders, net) in enumerate(window):
        prev = window[i - 1][2] if i > 0 else (rows[-months - 1][2] if len(rows) > months else None)
        # money can't be negative: dir carries the sign, delta the magnitude
        direction = delta = None
        if prev is not None:
            direction = "up" if net > prev else "down" if net < prev else "flat"
            delta = money("USD", abs(net - prev) / 100)
        print(pack.rune(
            "MONTHLY", month=m + "-01", orders=orders,
            revenue=money("USD", net / 100), dir=direction, delta=delta,
        ))


def main():
    pack = Pack.load("sales")
    db = load_db()
    for intent, f in pack.requests(sys.stdin):
        if intent == "REVENUE":
            revenue(db, pack, f)
        elif intent == "TOPSELL":
            topsell(db, pack, f)
        elif intent == "TREND":
            trend(db, pack, f)
        elif intent == "SENDREPORT":
            note(f"not run: SENDREPORT report={f.get('report')} to={f.get('to')}"
                 f" period={f.get('start')}..{f.get('end')} (a person sends the email)")
        else:
            note(f"skipped: {intent} is not a request of the sales pack")


if __name__ == "__main__":
    main()

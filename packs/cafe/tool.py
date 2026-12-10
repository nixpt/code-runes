"""Cafe pack tool: answer read runes from the sample data in data/.

Reads request runes on stdin, prints result runes on stdout only.
CAFEORDER is a write rune: it is priced and named on stderr, never run.
Standard library only.
"""

import csv
import os
import sys
from collections import defaultdict

from runes import Pack, money, note

HERE = os.path.dirname(os.path.abspath(__file__))
DATA = os.path.join(HERE, "data")
CURRENCY = "INR"


def load_csv(name):
    with open(os.path.join(DATA, name), newline="", encoding="utf-8") as f:
        return list(csv.DictReader(f))


def parse_money(value):
    """`INR100` / `INR129.50` -> 100.0 / 129.5."""
    digits = "".join(c for c in str(value) if c.isdigit() or c == ".")
    return float(digits) if digits else 0.0


def parse_bool(value):
    return str(value).lower() == "true"


def main():
    pack = Pack.load("cafe")
    menu = load_csv("menu.csv")
    for row in menu:
        row["price"] = float(row["price"])
        row["veg"] = parse_bool(row["veg"])
    by_item = {row["item"]: row for row in menu}
    stock = load_csv("stock.csv")
    for row in stock:
        row["on_hand"] = int(row["on_hand"])
        row["reorder_at"] = int(row["reorder_at"])
    orders = load_csv("orders.csv")

    def stock_status(row):
        if row["on_hand"] == 0:
            return "out"
        if row["on_hand"] <= row["reorder_at"]:
            return "low"
        return "ok"

    for intent, f in pack.requests(sys.stdin):
        if intent == "CAFEMENU":
            rows = menu
            if f.get("category"):
                rows = [r for r in rows if r["category"] == f["category"]]
            if f.get("item"):
                rows = [r for r in rows if r["item"] == f["item"]]
            if "veg" in f:
                rows = [r for r in rows if r["veg"] == parse_bool(f["veg"])]
            if f.get("max_price"):
                limit = parse_money(f["max_price"])
                rows = [r for r in rows if r["price"] <= limit]
            if f.get("sort") == "price":
                rows = sorted(rows, key=lambda r: (r["price"], r["item"]))
            elif f.get("sort") == "name":
                rows = sorted(rows, key=lambda r: r["item"])
            if not rows:
                note("CAFEMENU: no menu items match")
            for r in rows:
                print(pack.rune(
                    "MENUITEM", item=r["item"], category=r["category"],
                    price=money(CURRENCY, r["price"]), veg=r["veg"],
                ))

        elif intent == "STOCKCHECK":
            rows = stock
            if f.get("ingredient"):
                rows = [r for r in rows if r["ingredient"] == f["ingredient"]]
            if parse_bool(f.get("low_only", "false")):
                rows = [r for r in rows if stock_status(r) != "ok"]
            if not rows:
                note("STOCKCHECK: no stock rows match")
            for r in rows:
                print(pack.rune(
                    "STOCKLEVEL", ingredient=r["ingredient"], on_hand=r["on_hand"],
                    unit=r["unit"], status=stock_status(r), reorder_at=r["reorder_at"],
                ))

        elif intent == "SALESREPORT":
            date = f.get("date", "")
            totals = defaultdict(int)
            for row in orders:
                if row["date"] != date:
                    continue
                item = by_item.get(row["item"])
                if item is None:
                    note(f"SALESREPORT: unknown item in orders: {row['item']}")
                    continue
                if f.get("category") and item["category"] != f["category"]:
                    continue
                totals[row["item"]] += int(row["qty"])
            lines = [
                (item, qty, qty * by_item[item]["price"])
                for item, qty in totals.items()
            ]
            if f.get("sort") == "quantity":
                lines.sort(key=lambda x: (-x[1], x[0]))
            elif f.get("sort") == "name":
                lines.sort(key=lambda x: x[0])
            else:  # revenue: also the default, so best sellers come first
                lines.sort(key=lambda x: (-x[2], x[0]))
            if not lines:
                note(f"SALESREPORT: no sales on {date}")
            for item, qty, revenue in lines:
                print(pack.rune(
                    "SALESLINE", date=date, item=item, qty=qty,
                    revenue=money(CURRENCY, revenue),
                ))

        elif intent == "CAFEORDER":
            items = f.get("item") or []
            if isinstance(items, str):
                items = [items]
            qtys = f.get("qty") or []
            if isinstance(qtys, str):
                qtys = [qtys]
            total = 0.0
            parts = []
            for i, item in enumerate(items):
                qty = int(qtys[i]) if i < len(qtys) else 1
                row = by_item.get(item)
                if row is None:
                    note(f"not run: CAFEORDER item not on menu: {item}")
                    continue
                total += qty * row["price"]
                parts.append(f"{qty} x {item}")
            where = ""
            if f.get("table"):
                where += f" table={f['table']}"
            if f.get("pickup"):
                where += f" pickup={f['pickup']}"
            note(
                f"not run: CAFEORDER{where}: {', '.join(parts)}; "
                f"total={money(CURRENCY, total)} (staff to confirm)"
            )

        elif is_message(pack, intent):
            note(f"{intent}: result rune, not a request; ignored")

        else:
            note(f"unknown or unhandled intent: {intent}")


def is_message(pack, intent):
    spec = pack.intents.get(intent, {})
    return spec.get("role") == "message"


if __name__ == "__main__":
    main()

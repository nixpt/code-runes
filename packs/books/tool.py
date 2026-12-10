"""Books pack tool: answer read runes from the synthetic ledger in data/.

Reads request runes on stdin, prints result runes on stdout, nothing else.
POSTING is a write rune: it is named on stderr, never run.
Currency rates come from the fixed sample table in data/rates.csv; nothing
here opens a socket or a shell. Standard library only.
"""

import csv
import os
import re
import sys
from collections import defaultdict
from datetime import date
from decimal import Decimal, ROUND_HALF_UP

from runes import Pack, RuneError, money, note

HERE = os.path.dirname(os.path.abspath(__file__))
DATA = os.path.join(HERE, "data")
MONEY = re.compile(r"^([A-Z]{3})([0-9]+)(?:\.([0-9]{1,2}))?$")
CENTS = Decimal("0.01")
MAX_DAYS_LATE = 99999

# Fields that mean nothing for a view: a note, never a silent ignore.
OFF_VIEW = {
    "balances": ("category", "month"),
    "categories": ("account", "as_of"),
    "budget": ("account", "as_of"),
}


def load_csv(name):
    with open(os.path.join(DATA, name), newline="", encoding="utf-8") as f:
        return list(csv.DictReader(f))


def load_words(name):
    """A values_file: one value per line, `#` comments and blanks skipped."""
    with open(os.path.join(DATA, name), encoding="utf-8") as f:
        return [w.strip() for w in f if w.strip() and not w.startswith("#")]


def parse_money(value):
    """`USD129.50` -> ("USD", Decimal("129.50")); None when it is not money."""
    m = MONEY.match(str(value))
    if not m:
        return None
    return m.group(1), Decimal(f"{m.group(2)}.{m.group(3) or '0'}")


def cents(amount):
    return amount.quantize(CENTS, rounding=ROUND_HALF_UP)


def truthy(value):
    return str(value).lower() == "true"


def load_data():
    entries = [
        {
            "date": r["date"],
            "account": r["account"],
            "type": r["type"],
            "category": r["category"],
            "amount": Decimal(r["amount"]),
            "currency": r["currency"],
        }
        for r in load_csv("ledger.csv")
    ]
    budgets = [
        {
            "month": r["month"][:7],
            "category": r["category"],
            "budget": Decimal(r["budget"]),
            "currency": r["currency"],
        }
        for r in load_csv("budgets.csv")
    ]
    invoices = [
        {
            "invoice": r["invoice"],
            "customer": r["customer"],
            "issued": r["issued"],
            "due": r["due"],
            "amount": Decimal(r["amount"]),
            "currency": r["currency"],
            "paid_on": r["paid_on"],
        }
        for r in load_csv("invoices.csv")
    ]
    rates = [
        {"on": r["on"], "from": r["from"], "to": r["to"], "rate": Decimal(r["rate"])}
        for r in load_csv("rates.csv")
    ]
    return entries, budgets, invoices, rates


def balances(entries, as_of):
    """account -> currency -> balance, from entries on or before as_of."""
    out = defaultdict(lambda: defaultdict(Decimal))
    for e in entries:
        if as_of and e["date"] > as_of:
            continue
        sign = 1 if e["type"] == "income" else -1
        out[e["account"]][e["currency"]] += sign * e["amount"]
    return out


def spend(entries, month):
    """category -> currency -> expense total in the month `YYYY-MM`."""
    out = defaultdict(lambda: defaultdict(Decimal))
    for e in entries:
        if e["type"] == "expense" and e["date"][:7] == month:
            out[e["category"]][e["currency"]] += e["amount"]
    return out


class Books:
    def __init__(self):
        self.pack = Pack.load("books")
        self.accounts = load_words("accounts.txt")
        self.entries, self.budgets, self.invoices, self.rates = load_data()

    # ------------------------------------------------------------ requests

    def handle(self, intent, f):
        if intent == "LEDGER":
            self.ledger(f)
        elif intent == "UNPAID":
            self.unpaid(f)
        elif intent == "FXCONVERT":
            self.fx(f)
        elif intent == "POSTING":
            self.posting(f)
        elif self.pack.intents.get(intent, {}).get("role") == "message":
            note(f"{intent}: a result rune, not a request; ignored")
        else:
            note(f"{intent}: not a request this tool answers")

    def ledger(self, f):
        view = f.get("view")
        for key in OFF_VIEW.get(view, ()):
            if f.get(key):
                note(f"LEDGER: {key} means nothing for view={view}; ignored")
        if view == "balances":
            self.view_balances(f)
        elif view == "categories":
            self.view_categories(f)
        elif view == "budget":
            self.view_budget(f)
        else:
            note(f"LEDGER: unknown view {view!r}")

    def month_of(self, f):
        """The month a request asks for, as `YYYY-MM`."""
        raw = f.get("month")
        if not raw:
            latest = max(e["date"] for e in self.entries)[:7]
            note(f"LEDGER: no month given; using the latest month in the ledger ({latest})")
            return latest
        if not raw.endswith("-01"):
            note(f"LEDGER: month {raw} read as {raw[:7]}")
        return raw[:7]

    def view_balances(self, f):
        as_of = f.get("as_of")
        totals = balances(self.entries, as_of)
        wanted = [f["account"]] if f.get("account") else self.accounts
        matched = [a for a in wanted if a in totals]
        for account in matched:
            for cur, amount in sorted(totals[account].items()):
                if amount < 0:
                    note(f"LEDGER: {account} is {amount} {cur}; money carries no sign, so no row")
                    continue
                print(self.pack.rune(
                    "TALLY", view="balances", account=account, as_of=as_of,
                    amount=money(cur, cents(amount)),
                ))
        if not matched:
            note(f"LEDGER: no entries for {f.get('account') or 'any account'}"
                 + (f" on or before {as_of}" if as_of else ""))

    def view_categories(self, f):
        month = self.month_of(f)
        totals = spend(self.entries, month)
        wanted = f.get("category")
        rows = [
            (cat, cur, amount)
            for cat in ([wanted] if wanted else totals)
            for cur, amount in totals.get(cat, {}).items()
        ]
        rows.sort(key=lambda r: (-r[2], r[0], r[1]))
        for cat, cur, amount in rows:
            print(self.pack.rune(
                "TALLY", view="categories", category=cat, month=f"{month}-01",
                amount=money(cur, cents(amount)),
            ))
        if not rows:
            note(f"LEDGER: no expenses for {wanted or 'any category'} in {month}")

    def view_budget(self, f):
        month = self.month_of(f)
        totals = spend(self.entries, month)
        wanted = f.get("category")
        rows = sorted(
            (b for b in self.budgets
             if b["month"] == month and (not wanted or b["category"] == wanted)),
            key=lambda b: b["category"],
        )
        for b in rows:
            actual = totals.get(b["category"]) or {b["currency"]: Decimal("0")}
            for cur, amount in sorted(actual.items()):
                if cur != b["currency"]:
                    note(f"LEDGER: {b['category']} is spent in {cur} but budgeted in "
                         f"{b['currency']}; no row")
                    continue
                left = b["budget"] - amount
                print(self.pack.rune(
                    "TALLY", view="budget", category=b["category"], month=f"{month}-01",
                    amount=money(cur, cents(amount)),
                    budget=money(cur, cents(b["budget"])),
                    left=money(cur, cents(left)) if left >= 0 else None,
                    over=money(cur, cents(-left)) if left < 0 else None,
                ))
        if not rows:
            note(f"LEDGER: no budget line for {wanted or 'any category'} in {month}")
        budgeted = {b["category"] for b in self.budgets if b["month"] == month}
        for cat in sorted(totals):
            if cat not in budgeted:
                note(f"LEDGER: {cat} has spend in {month} but no budget line")

    def unpaid(self, f):
        as_of = f.get("as_of")
        customer = f.get("customer")
        overdue_only = truthy(f.get("overdue_only", "false"))
        if overdue_only and not as_of:
            note("UNPAID: overdue_only needs as_of; nothing printed")
            return
        rows = []
        for inv in self.invoices:
            if customer and inv["customer"] != customer:
                continue
            if as_of:
                if inv["issued"] > as_of or (inv["paid_on"] and inv["paid_on"] <= as_of):
                    continue
            elif inv["paid_on"]:
                continue
            if overdue_only and as_of <= inv["due"]:
                continue
            rows.append(inv)
        rows.sort(key=lambda i: (i["due"], i["invoice"]))
        for inv in rows:
            days_late = None
            if as_of:
                days_late = max(0, (date.fromisoformat(as_of) - date.fromisoformat(inv["due"])).days)
                if days_late > MAX_DAYS_LATE:
                    note(f"UNPAID: {inv['invoice']} is {days_late} days late; too many for the rune")
                    days_late = None
            print(self.pack.rune(
                "RECEIVABLE", invoice=inv["invoice"], customer=inv["customer"],
                issued=inv["issued"], due=inv["due"],
                amount=money(inv["currency"], cents(inv["amount"])), days_late=days_late,
            ))
        if not rows:
            note(f"UNPAID: no unpaid invoice for {customer or 'any customer'}"
                 + (f" on {as_of}" if as_of else ""))

    def fx(self, f):
        parsed = parse_money(f.get("amount", ""))
        to = f.get("to")
        on = f.get("on")
        if not parsed or not to:
            note("FXCONVERT: needs amount and to")
            return
        cur, amount = parsed
        if cur == to:
            note(f"FXCONVERT: {cur} to {cur} is not a conversion; nothing printed")
            return
        usable = sorted({r["on"] for r in self.rates if not on or r["on"] <= on})
        if not usable:
            note(f"FXCONVERT: the sample table has no rate on or before {on}")
            return
        day = usable[-1]
        rate = next((r for r in self.rates
                     if r["on"] == day and r["from"] == cur and r["to"] == to), None)
        if rate is None:
            note(f"FXCONVERT: the sample table has no {cur} to {to} rate on {day}")
            return
        print(self.pack.rune(
            "EXCHANGE", from_=money(cur, cents(amount)),
            to=money(to, cents(amount * rate["rate"])), on=day, source="sample table",
        ))

    def posting(self, f):
        """A write rune: name it on stderr, never carry it out."""
        bits = [f"kind {f.get('kind', '?')}"]
        for key in ("account", "category", "invoice", "customer", "amount", "on", "due", "memo"):
            if f.get(key):
                bits.append(f"{key} {f[key]}")
        note("not run: POSTING " + ", ".join(bits) + "; a person carries it out")


def main():
    books = Books()
    for line in sys.stdin:
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        try:
            intent, fields = books.pack.parse(line)
        except RuneError as e:
            note(f"not a rune of this pack: {e}")
            continue
        books.handle(intent, fields)


if __name__ == "__main__":
    main()

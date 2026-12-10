#!/usr/bin/env python3
"""Answer the warehouse pack's lookups.

Request runes go in on stdin, one per line. Result runes come out on stdout,
nothing else: notes, and "not run" for a warehouse step, go to stderr. The
tool answers from the snapshot in data/ and changes nothing.

    PYTHONPATH=packs python3 packs/warehouse/tool.py < packs/warehouse/requests.runes

A lookup that names nothing prints nothing and says why on stderr. The exit
status is 1 only when a line could not be used at all: not a rune of this
pack, or a result rune where a request was expected.
"""

import csv
import os
import sys

try:
    from runes import Pack, RuneError, note
except ImportError:  # packs/ is not on the path; this file sits in packs/warehouse/
    sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    from runes import Pack, RuneError, note

DATA = os.path.join(os.path.dirname(os.path.abspath(__file__)), "data")
pack = Pack.load("warehouse")


def table(name):
    """Rows of one data file, keyed by column. Empty means absent: no carrier, no door."""
    with open(os.path.join(DATA, name), newline="", encoding="utf-8") as f:
        return list(csv.DictReader(f))


SKUS = {r["sku"] for r in table("skus.csv")}
STOCK = table("stock.csv")
ORDERS = {r["order"]: r for r in table("orders.csv")}
SHIPMENTS = {r["shipment"]: r for r in table("shipments.csv")}
TODAY = table("day.csv")[0]["as_of"]     # the day the snapshot was taken: "today" here

# What each warehouse step needs besides `step`. The grammar can't say
# "bin is required when step is pick", so the tool checks and says so.
NEEDS = {"pick": ("order", "sku", "qty", "bin"), "receive": ("shipment", "sku", "qty"), "ship": ("order",)}
STEP_KEYS = [x["name"] for x in pack.intents["WARESTEP"]["fields"]]

failed = False


def complain(msg):
    """A line the tool could not use: said on stderr, and the exit status becomes 1."""
    global failed
    failed = True
    note(msg)


def bin_stock(f):
    """BINSTOCK: one BINROW for each bin that holds the SKU."""
    sku = f["sku"]
    if sku not in SKUS:
        return note(f"{sku} is not a SKU in the sample data")
    rows = sorted((r for r in STOCK if r["sku"] == sku), key=lambda r: r["bin"])
    if not rows:
        return note(f"{sku} is in no bin: nothing on hand")
    for r in rows:
        print(pack.rune("BINROW", sku=sku, bin=r["bin"],
                        on_hand=int(r["on_hand"]), reserved=int(r["reserved"])))


def outbound(f):
    """OUTBOUND: the state of one outbound order."""
    r = ORDERS.get(f["order"])
    if r is None:
        return note(f"{f['order']} is not an outbound order in the sample data")
    print(pack.rune("OUTSTATE", order=r["order"], state=r["state"], carrier=r["carrier"],
                    ships=r["ships"], cutoff=r["cutoff"], lines=int(r["lines"]),
                    picked=int(r["picked"]), value=r["value"]))


def inbound(f):
    """INBOUND: the shipments due on a date, earliest arrival first; no date means today."""
    day = f.get("date") or TODAY
    if "date" not in f:
        note(f"no date given, so today: {TODAY}, the day of the snapshot")
    rows = sorted((r for r in SHIPMENTS.values() if r["due"] == day), key=lambda r: r["arrives"])
    if not rows:
        return note(f"no inbound shipment is due on {day}")
    for r in rows:
        print(pack.rune("INSHIPMENT", shipment=r["shipment"], carrier=r["carrier"],
                        state=r["state"], due=r["due"], arrives=r["arrives"],
                        pallets=int(r["pallets"]), door=r["door"]))


def not_run(f):
    """WARESTEP: name the step and what it refers to. It is never carried out."""
    named = " ".join(f"{k}={f[k]}" for k in STEP_KEYS if k in f)
    missing = [k for k in NEEDS.get(f.get("step"), ()) if k not in f]
    note(f"not run: {named}" + (f" (missing: {', '.join(missing)})" if missing else ""))
    if f.get("order") in ORDERS:
        o = ORDERS[f["order"]]
        note(f"  {o['order']} is {o['state']}: {o['picked']} of {o['lines']} lines picked, ships {o['ships']}")
    if f.get("shipment") in SHIPMENTS:
        s = SHIPMENTS[f["shipment"]]
        note(f"  {s['shipment']} is {s['state']}: due {s['due']} at {s['arrives']}")


def well_formed(intent, f):
    """The grammar checks every line before it gets here; say so if a bad one slipped by."""
    fields = pack.intents[intent]["fields"]
    lost = [x["name"] for x in fields if x["field"] == "one" and x.get("required") and x["name"] not in f]
    extra = sorted(set(f) - {x.get("name") or x["stem"] for x in fields})
    if lost:
        complain(f"{intent} is missing {', '.join(lost)}")
    elif extra:
        complain(f"{intent} has no field {', '.join(extra)}")
    return not (lost or extra)


LOOKUPS = {"BINSTOCK": bin_stock, "OUTBOUND": outbound, "INBOUND": inbound}
STEPS = {"WARESTEP": not_run}


def answer(intent, f):
    if intent not in pack.intents:
        return complain(f"{intent} is not a rune of the warehouse pack")
    if not well_formed(intent, f):
        return
    if intent in LOOKUPS:
        LOOKUPS[intent](f)
    elif intent in STEPS:
        STEPS[intent](f)
    else:
        complain(f"{intent} is a result rune, not a request")


def main(lines):
    for n, line in enumerate(lines, 1):
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        try:
            answer(*pack.parse(line))
        except RuneError as e:
            complain(f"line {n}: {e}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.stdin))

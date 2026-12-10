#!/usr/bin/env python3
"""Write the sample data of the warehouse pack: small, synthetic, the same every run.

    python3 packs/warehouse/data/make_data.py [DIR]     # default: beside this script

The seed is fixed, so the files change only when this script does. Nothing in
them is real: SKUs, bins, carriers, orders and shipments are invented. The
snapshot was taken on one warehouse day, `DAY`: that is "today" to the tool.
"""

import csv
import os
import random
import sys

DAY = "2026-12-08"       # the day of the snapshot
SEED = 20261208
CARRIERS = ["drayfox", "boxkite", "palletgo", "wrenhaul"]
CUTOFF = {"drayfox": "1600", "boxkite": "1400", "palletgo": "1100", "wrenhaul": "1530"}

# SKU codes are two letters and three digits; names are for people, not runes.
SKUS = [
    ("HB120", "hex bolt"),
    ("NW210", "lock nut"),
    ("WS105", "flat washer"),
    ("SG310", "safety glasses"),
    ("NG415", "nitrile glove"),
    ("EP220", "ear plug"),
    ("CT115", "cable tie"),
    ("PT225", "packing tape"),
    ("CB240", "corrugated box"),
    ("LW150", "label roll"),
]
NO_STOCK = {"LW150"}    # listed in the catalogue, held in no bin
BINS = ["A01", "A02", "A07", "B12", "B14", "C03", "C08", "F02", "F09", "G06"]

# order, state, carrier (none until routed), ship date. One order per state.
ORDERS = [
    ("SO1041", "open", None, "2026-12-09"),
    ("SO1042", "picking", "drayfox", DAY),
    ("SO1043", "picking", "boxkite", DAY),
    ("SO1044", "packed", "boxkite", DAY),
    ("SO1045", "staged", "drayfox", DAY),
    ("SO1046", "staged", "palletgo", DAY),
    ("SO1047", "shipped", "drayfox", "2026-12-07"),
    ("SO1048", "cancelled", None, "2026-12-09"),
]

# shipment, carrier, state, due date, arrival time, pallets, door ("" = not assigned yet).
SHIPMENTS = [
    ("IN0301", "boxkite", "received", DAY, "0645", 18, "D2"),
    ("IN0302", "drayfox", "unloading", DAY, "0730", 12, "D1"),
    ("IN0303", "palletgo", "docked", DAY, "0810", 26, "D4"),
    ("IN0304", "wrenhaul", "in_transit", DAY, "0930", 14, "D3"),
    ("IN0305", "boxkite", "in_transit", DAY, "1330", 9, ""),
    ("IN0306", "drayfox", "in_transit", "2026-12-09", "0700", 22, ""),
    ("IN0307", "palletgo", "received", "2026-12-07", "0630", 16, "D2"),
]


def stock(rng):
    """Each SKU in up to three bins, never more reserved than there is on hand."""
    rows = []
    for sku, _ in SKUS:
        if sku in NO_STOCK:
            continue
        bins = set()
        for _ in range(rng.randint(1, 3)):
            bins.add(BINS[rng.randint(0, len(BINS) - 1)])
        for bin_ in sorted(bins):
            on_hand = rng.randint(0, 400)
            rows.append((sku, bin_, on_hand, rng.randint(0, on_hand)))
    return rows


def orders(rng):
    """Lines and value are drawn; a picking order has started but not finished, the rest are whole."""
    rows = []
    for order, state, carrier, ships in ORDERS:
        picking = state == "picking"
        lines = rng.randint(2 if picking else 1, 9)
        if state in ("open", "cancelled"):
            picked = 0               # no work was done on it
        elif picking:
            picked = rng.randint(1, lines - 1)
        else:
            picked = lines
        cents = rng.randint(8000, 900000)
        rows.append((order, state, carrier or "", ships, CUTOFF.get(carrier, ""),
                     lines, picked, f"USD{cents // 100}.{cents % 100:02d}"))
    return rows


def write(path, header, rows):
    with open(path, "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(header)
        w.writerows(rows)


def main(argv):
    out = argv[1] if len(argv) > 1 else os.path.dirname(os.path.abspath(__file__))
    os.makedirs(out, exist_ok=True)
    rng = random.Random(SEED)
    write(os.path.join(out, "day.csv"), ["as_of"], [(DAY,)])
    write(os.path.join(out, "skus.csv"), ["sku", "name"], SKUS)
    write(os.path.join(out, "stock.csv"), ["sku", "bin", "on_hand", "reserved"], stock(rng))
    write(os.path.join(out, "orders.csv"),
          ["order", "state", "carrier", "ships", "cutoff", "lines", "picked", "value"], orders(rng))
    write(os.path.join(out, "shipments.csv"),
          ["shipment", "carrier", "state", "due", "arrives", "pallets", "door"], SHIPMENTS)


if __name__ == "__main__":
    main(sys.argv)

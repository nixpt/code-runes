"""Seeded generator for the synthetic shop orders table.

Run from anywhere:  python3 gen_data.py
Rewrites orders.csv and products.csv beside this script. No real people,
companies or places: regions and channels are made-up codes, products are
generic household items. Standard library only.
"""

import csv
import os
import random

HERE = os.path.dirname(os.path.abspath(__file__))
SEED = 20261210
N_ORDERS = 2400

# sku, name, price in cents
PRODUCTS = [
    ("DL100", "Desk Lamp", 3200),
    ("SB200", "Steel Bottle", 1800),
    ("NS300", "Notebook Set", 950),
    ("UC400", "USB Cable", 700),
    ("TB500", "Tote Bag", 1400),
    ("MP600", "Mouse Pad", 1100),
    ("WC700", "Wall Clock", 2600),
    ("PS800", "Phone Stand", 1250),
]
REGIONS = [("NAM", 40), ("EUR", 30), ("APA", 20), ("LAM", 10)]
CHANNELS = [("WEB", 50), ("APP", 30), ("MKT", 20)]
# month weights: a slow summer and a holiday ramp
MONTHS = [
    ("2026-01", 8), ("2026-02", 7), ("2026-03", 9), ("2026-04", 9),
    ("2026-05", 10), ("2026-06", 8), ("2026-07", 7), ("2026-08", 8),
    ("2026-09", 10), ("2026-10", 12), ("2026-11", 16),
]
DAYS_IN_MONTH = {
    "2026-01": 31, "2026-02": 28, "2026-03": 31, "2026-04": 30,
    "2026-05": 31, "2026-06": 30, "2026-07": 31, "2026-08": 31,
    "2026-09": 30, "2026-10": 31, "2026-11": 30,
}


def pick(rng, weighted):
    return rng.choices([k for k, _ in weighted], weights=[w for _, w in weighted])[0]


def main():
    rng = random.Random(SEED)
    rows = []
    for _ in range(N_ORDERS):
        month = pick(rng, MONTHS)
        day = rng.randint(1, DAYS_IN_MONTH[month])
        sku, _, price = rng.choice(PRODUCTS)
        region = pick(rng, REGIONS)
        channel = pick(rng, CHANNELS)
        units = rng.choices([1, 2, 3, 4], weights=[60, 25, 10, 5])[0]
        amount = units * price
        # refunds are whole-line only; marketplace and two products run hot
        p_return = 0.05 + (0.05 if channel == "MKT" else 0) + (0.04 if sku in ("UC400", "WC700") else 0)
        refund = amount if rng.random() < p_return else 0
        rows.append([f"{month}-{day:02d}", sku, region, channel, units, amount, refund])
    rows.sort(key=lambda r: r[0])
    with open(os.path.join(HERE, "orders.csv"), "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(["order_id", "date", "sku", "region", "channel", "units", "amount_cents", "refund_cents"])
        for i, r in enumerate(rows, start=100001):
            w.writerow([i] + r)
    with open(os.path.join(HERE, "products.csv"), "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(["sku", "name", "price_cents"])
        w.writerows(PRODUCTS)
    print(f"wrote {len(rows)} orders")


if __name__ == "__main__":
    main()

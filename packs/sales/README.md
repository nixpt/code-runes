# Sales pack

Sales reports for a small online shop, answered from a synthetic orders
table: `data/orders.csv` (2400 orders, 2026-01..2026-11) and `data/products.csv`,
made up by the seeded generator `data/gen_data.py`. No real people or companies.

## Runes

- `REVENUE` (read): gross, refunds and net for a period (`start`, `end`),
  optionally one `region` (NAM/EUR/APA/LAM) or `channel` (WEB/APP/MKT).
- `TAKINGS` (message): the answer — `orders`, `gross`, `refunded`, `net` as USD money.
- `TOPSELL` (read): top rows for a period, grouped `by` product, region or
  channel, ranked by `metric` sales (net) or returns; `limit` 1-10 (default 5).
- `RANKED` (message): one row — `rank`, `by`, `metric`, `item` (SKU, region
  or channel code), `units`, `amount`. For returns, units are units returned
  and amount the refund total; refunds are whole-order.
- `TREND` (read): month-on-month net revenue for the last `months` months
  of the data (2-12, default 6).
- `MONTHLY` (message): one month — `month` (first day), `orders`, net
  `revenue`, change on the prior month as `dir` (up/down/flat) + `delta`
  (money can't be negative, so the sign lives in `dir`).
- `SENDREPORT` (write): email a revenue/top/trend report to a shop role
  (owner/ops/finance). Named, never run; a person sends the email.

## Tool access and running

`tool.py` reads `data/orders.csv` next to itself into an in-memory `sqlite3`
database and answers with SQL. No network, shell or disk writes; stdlib only.

    CODE_RUNES=path/to/code-runes sh packs/check-tool.sh sales
    cd packs/sales && PYTHONPATH=.. python3 tool.py < requests.runes

Regenerate data: `python3 data/gen_data.py` (seeded, reproducible).

## Not yet

USD only; whole-order refunds, no partial returns or return reasons. `TREND`
always ends at the last month in the data. `SENDREPORT` has no email
transport — it is never carried out.

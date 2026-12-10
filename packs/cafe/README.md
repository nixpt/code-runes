# Cafe pack: a small tea and coffee shop in Darjeeling

Runes for looking up a menu in INR, checking ingredient stock, reporting
a day's sales and best sellers, and naming an order for staff. The menu
is a closed `values_file` list (`cafe/data/menu.txt` beside the pack), so
only items on the menu can be ordered.

## Runes

- `CAFEMENU` (read): menu items/prices by category, item, veg, max price.
- `MENUITEM` (message): one item with category, INR price and veg flag.
- `STOCKCHECK` (read): stock of one ingredient, or `low_only=true`.
- `STOCKLEVEL` (message): on-hand quantity, unit, status, reorder point.
- `SALESREPORT` (read): sales for a date by category, sorted by revenue,
  quantity or name; revenue/quantity order gives the best sellers.
- `SALESLINE` (message): quantity sold and INR revenue for one item/date.
- `CAFEORDER` (write): table/pickup order with item and qty lists.
  Named only: the tool prices it on stderr and never runs it.

## Data and access

Reads only `data/menu.csv`, `data/stock.csv` and `data/orders.csv`
(synthetic sample data, no real people or businesses) plus the pack JSON.
No database, web or shell access; Python standard library only.

## Run it

```sh
# with CR set to your code-runes binary:
grep -v '^#' packs/cafe.runes | grep -v '^$' | $CR check --pack packs/cafe.json
CODE_RUNES=$CR sh packs/check-tool.sh cafe
cd packs/cafe && PYTHONPATH=.. python3 tool.py < requests.runes
```

## Not yet

No live POS or stock updates, payments, tax/discounts, order persistence
or confirmation rune. Item/qty lists are parallel lists paired by
position, so a line without a qty defaults to 1. Other dates report none.

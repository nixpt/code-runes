# Warehouse pack

Runes for a day at a distribution warehouse: where a SKU sits and how much
of it each bin holds, the state of an outbound order, the inbound shipments
due at the dock, and the three steps of warehouse work, which are named in a
rune and never run.

| Rune | Role | What it does |
|---|---|---|
| `BINSTOCK` | read | Where a SKU sits; asks for `sku` only |
| `BINROW` | message | Result: `sku`, `bin`, `on_hand`, `reserved`, one line per bin |
| `OUTBOUND` | read | Status of one outbound `order` |
| `OUTSTATE` | message | Result: `state`, `carrier`, `ships` (date), `cutoff` (time), `picked` of `lines`, `value` |
| `INBOUND` | read | Shipments due on a `date`; without one, today |
| `INSHIPMENT` | message | Result: `carrier`, `state`, `due` (date), `arrives` (time), `pallets`, `door` |
| `WARESTEP` | write | Names a `step`: `pick`, `receive` or `ship` |

## Tool access

The tool reads its pack file and the CSV files in `data/`, nothing else: no
database, network or shell, and it writes nothing. `WARESTEP` is only named,
on stderr. The data is a synthetic snapshot of one day (`data/day.csv`), so
"today" means that day; `data/make_data.py` wrote it from a fixed seed.

## Run it

```sh
python3 packs/warehouse/data/make_data.py   # rewrite data/, the same bytes every time
python3 packs/warehouse/tool.py < packs/warehouse/requests.runes
CODE_RUNES=code-runes sh packs/check-tool.sh warehouse
```

## Not yet

- The grammar can't say which fields a step needs (`pick` needs `order`, `sku`,
  `qty` and `bin`; `receive` needs `shipment`, `sku` and `qty`; `ship` needs
  `order`). The tool names a missing one on stderr.
- No move between bins, no stock count, no carrier schedule or tracking link.
- A lookup that finds nothing gives a note on stderr and no result rune.

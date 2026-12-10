# Books pack

Runes for a small business's books: balances, spending by category, budget
against actual, unpaid invoices, currency conversion, and one write rune.

| Rune | Role | What it does |
|---|---|---|
| `LEDGER` | read | `view=balances` (account balances as of a date), `view=categories` (expenses by category for a month), `view=budget` (budget against actual) |
| `TALLY` | message | one books row: a balance, a category's spend, or a budget with `left` or `over` |
| `UNPAID` | read | invoices with no payment; with `as_of`, those still open on that date |
| `RECEIVABLE` | message | one unpaid invoice, with `days_late` when `as_of` is known |
| `FXCONVERT` | read | convert an amount to another currency at a sample rate |
| `EXCHANGE` | message | the converted amount, the rate's date, `source=sample table` |
| `POSTING` | write | record a payment or an expense, or send an invoice; named, never run |

## Tool access

`tool.py` reads only the files in `data/`: no database, no network, no shell.
Rates come from the fixed sample table `data/rates.csv`; nothing is live.

## Run it

    CODE_RUNES=code-runes sh packs/check-tool.sh books
    cd packs/books && PYTHONPATH=.. python3 tool.py < requests.runes

Result runes go to stdout; notes and `not run: POSTING ...` go to stderr.

## Data

Synthetic, 2026-09 to 2026-12: `ledger.csv` (46 entries), `budgets.csv`,
`invoices.csv`, `rates.csv`, and the three lists the enums read (`accounts.txt`,
`categories.txt`, `customers.txt`). A balance is income minus expense per account.

## Not yet

- No opening balances, transfers, refunds or tax: one entry, one account.
- `money` carries no sign, so a negative balance prints a note, not a row.
- No totals across currencies, and no live rates.
- `EXCHANGE` gives the two amounts, not the rate; read it off them.

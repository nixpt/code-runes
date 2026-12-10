---
name: writing-runes
description: How to write new runes for a field of work, as a code-runes domain pack (a JSON grammar file) with example lines and an optional tool that answers its requests. Covers when a pack is worth making, picking intent names that don't clash, typed fields (enum, values_file, code, int_range, date, time, money), roles (read, message, write, shell), request and result runes, the NAME.runes examples, the tool contract and packs/runes.py, and the checks a pack must pass. Use when asked to make runes, a grammar, a pack or a rune vocabulary for a domain (a shop, a warehouse, travel, support, ops, bookkeeping), or to add a tool that answers pack runes. Skip for speaking runes that already exist (use speaking-runes) and for changing the grammar engine's Rust code.
---

# Writing runes

A rune is one intent with typed fields: `[FLIGHTS:from=SAN:to=JFK:sort=price]`.
The grammar that defines runes is a table. Each intent has a name, a
glyph, a one-line doc, a role, and its fields in canonical order, each
with a type. Every code-runes tool reads that one table:
- the checker;
- the automaton that confines a model to valid runes;
- lint, `explain` and the glyph line;
- `translate`, the prompt hook and the MCP server;
- the keyboard.

A **domain pack** adds rows to the table from a JSON file. Writing runes
for a field means writing a pack. No code changes, and every tool serves
the new runes at once.

Speaking runes (using runes that exist) is the speaking-runes skill. This
skill is for making new ones.

## Is a pack worth it?

Make a pack when the same kinds of request recur in a field, and their
answers have a shape worth checking: a menu order, a stock lookup, a
fare, a ticket. Don't make one for a single question; a core rune
(`SEARCH`, `ASK`) carries that.

## Steps

1. **List the requests and the answers.** For each kind of lookup, name
   what it needs and what one answer carries. Also list what changes the
   world: placing an order, sending a reply, restarting a service.
2. **Check names.** `code-runes spec` lists every intent already taken,
   and `code-runes spec --pack other.json` adds other packs. A new name:
   - is 1 to 32 capital letters A-Z, with no digits and no `_`;
   - is not equal to another name, and **not a prefix of one, nor has one
     as its prefix**. The automaton ends a name at its first exact match,
     so `ORDER` and `ORDERS` can't both exist, and `STOCK` can't sit
     beside `STOCKCHECK`.

   Prefer specific domain words (`CAFEMENU`, `PICKLIST`) to generic ones
   (`ORDER`, `STATUS`), which other packs will want too.
3. **Give each intent a role.**
   - `read`: a lookup (a tool may answer it).
   - `message`: a result or report, the shape of one answer.
   - `write`: changes something (order, payment, reply, booking).
   - `shell`: runs a process (restart, cleanup).

   `write` and `shell` runes are named, never run from a rune. A person or
   an audited tool carries them out.
4. **Type every field you can.** A closed type is one less thing a model
   can get wrong, and in a typed pack (the default) the grammar itself
   enforces it:

   | Kind | Values | Example |
   |---|---|---|
   | `{"kind": "enum", "values": [...]}` | one listed word | `cabin=economy` |
   | `{"kind": "enum", "values_file": "menu.txt"}` | one line of a file beside the pack | `item=masala chai` |
   | `{"kind": "code", "min": 3, "max": 3}` | capital letters and digits | `from=SAN`, `bin=A07` |
   | `{"kind": "int_range", "min": 1, "max": 9}` | integer, no leading zeros | `adults=2` |
   | `date` | a real `YYYY-MM-DD` | `depart=2027-01-15` |
   | `time` | 24-hour `HHMM`, no colon | `leaves=0640` |
   | `money` | currency then amount, up to 2 decimals | `price=USD129.50` |
   | `bool`, `path`, `span` | `true`/`false`; relative path; `path#START-END` | |
   | `any` (default) | free text | `city=New York` |

   Mark what a request can't do without as `"required": true`. Use a
   `list` field (`{"field": "list", "stem": "item"}` gives `item0=..:item1=..`)
   for repeated values.
5. **Write a result rune for each request whose answer has a shape.** Give
   it `required` fields for what every answer must carry (a fare without a
   price is not a fare), and a `source` field when answers can come from
   more than one place.
6. **Write `packs/NAME.runes`.** Example lines, at least one per intent,
   all valid and in canonical order (fields in the order the pack lists
   them). `#` comment lines are allowed in this file only; a rune stream
   itself can't contain comments.
7. **Check.**

   ```sh
   CR=code-runes
   grep -v '^#' packs/NAME.runes | grep -v '^$' | $CR check --pack packs/NAME.json
   grep -v '^#' packs/NAME.runes | grep -v '^$' | $CR explain --pack packs/NAME.json
   ```

   If the explanations don't read well, the docs or field names need work.

## The pack file

```json
{
  "name": "cafe",
  "intents": [
    {
      "name": "CAFEMENU", "glyph": "🍵", "role": "read",
      "doc": "Look up menu items and prices",
      "fields": [
        {"field": "one", "name": "category", "kind": {"kind": "enum", "values": ["tea", "coffee", "momo", "snack"]}},
        {"field": "one", "name": "max_price", "kind": "money"}
      ]
    }
  ]
}
```

- **Defaults:** `typed` is `true`, and `values` is `{"class": "text"}`.
  Text values may hold spaces, but not `:` `[` `]`. For space-free values,
  use `{"class": "token", "max_len": N}`; spaces and delimiters are then
  percent-escaped.
- **Keys** are lowercase letters and `_` only. Digits number list items.
- A rune holds at most **12 single fields**.
- **Typos fail:** misspelled keys (`"requried"`) are rejected, not
  silently ignored.
- **Glyphs** must be unique across every loaded pack. Obvious pictures
  clash (📈, 💰, 📜 were each taken twice in the first seven packs); run
  `code-runes packs check packs/*.json` to see every clash with free glyphs.
- **Agreements** (`agreements/NAME.json`) name the packs two sides use and
  may re-assign glyphs, so one glyph can mean different runes in different
  agreements, never two in one. An agreement can also give an intent a
  `picture` (an `.svg`, `.png` or `.gif`, display only) and agree on glyph
  `patterns`: a line that is exactly a pattern expands to its rune stream.
  It can also carry a keyed `rotation`, so a glyph's meaning depends on its
  position; the key comes from `--rotation-key` or
  `CODE_RUNES_ROTATION_KEY`, not the file. Read with `--agreement FILE` or
  `CODE_RUNES_AGREEMENT`; see `docs/AGREEMENTS.md`.
- `docs/PACKS.md` in the code-runes repo is the full reference.

## A tool that answers the pack

A tool is `packs/NAME/tool.py`, with sample requests in
`packs/NAME/requests.runes` and data in `packs/NAME/data/`.
- **Input and output:** it reads request runes on stdin and prints result
  runes on stdout. Nothing else goes to stdout; notes and
  `not run: ...` go to stderr.
- **Helper:** `packs/runes.py` (standard library only) parses requests and
  writes results in canonical order.

  ```python
  import sys
  from runes import Pack, money, note
  pack = Pack.load("cafe")
  for intent, f in pack.requests(sys.stdin):
      if intent == "CAFEMENU":
          print(pack.rune("MENUITEM", item="masala chai", price=money("INR", 60)))
      elif intent == "CAFEORDER":
          note("not run: CAFEORDER, staff to confirm")
  ```

  Python keywords take a trailing underscore (`from_="SAN"`). Lists take a
  Python list. `None` and `""` are left out.
- **Check:** `CODE_RUNES=code-runes sh packs/check-tool.sh NAME` checks
  every request and every result against the pack.

Never invent an answer. If a source returns nothing, print nothing and
say why on stderr. Keep sample data synthetic: no real people, emails or
addresses.

## Using a pack

- `code-runes check|explain|glyphs|translate --pack packs/NAME.json` (repeatable).
- `CODE_RUNES_PACKS=packs/a.json:packs/b.json` covers every run, including
  the prompt hook and the MCP server.
- The keyboard page's **Load a pack** adds the pack's keys and field forms. It reads the JSON as
  is, so `values_file` (which the CLI resolves) must be written out as
  `values` for it.

## Pitfalls

- **A name that prefixes another** (including core and code names): the
  pack is refused. Check `code-runes spec` first.
- **A colon in a value or a time:** times are `HHMM`; free text can't
  carry `:`.
- **`money` without a currency** (`129`), or with three decimals: refused.
- **Enum values with spaces in a token pack:** use a text pack, or write
  the values with `_`.
- **Generic names** (`ORDER`, `STATUS`, `REPORT`) collide with other packs.
  `REPORT` is already taken.
- **A tool printing a header or log line on stdout:** the stream stops
  checking.

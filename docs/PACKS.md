# Domain packs

The grammar is one table: each rune's name, glyph, description, and fields in
canonical order with a type for each. Every tool reads that table: the
checker, the writer, the byte-level automaton that confines a model, lint,
`explain`, the glyph line, the MCP server, the prompt hook and the
keyboard. A **pack** is a part of that table written as a JSON file. Load
one and every tool serves its runes, with no code change.

```sh
code-runes check --pack packs/travel.json <<'EOF'
[FLIGHTS:from=SAN:to=JFK:sort=price]
EOF
CODE_RUNES_PACKS=packs/travel.json:packs/cafe.json code-runes mcp   # every run, hook and MCP included
```

The keyboard loads a pack with **Load a pack**, and `translate` writes
pack runes once the pack is loaded, because its prompt is built from the
same table.

## A pack file

```json
{
  "name": "travel",
  "typed": true,
  "values": { "class": "text" },
  "intents": [
    {
      "name": "FLIGHTS",
      "glyph": "✈️",
      "role": "read",
      "doc": "Find flights between two airports",
      "fields": [
        { "field": "one", "name": "from", "required": true, "kind": { "kind": "code", "min": 3, "max": 3 } },
        { "field": "one", "name": "depart", "kind": "date" },
        { "field": "one", "name": "sort", "kind": { "kind": "enum", "values": ["price", "duration"] } },
        { "field": "list", "stem": "via", "kind": { "kind": "code", "min": 3, "max": 3 } }
      ]
    }
  ]
}
```

| Key | Meaning |
|---|---|
| `name` | The pack name: lowercase letters, digits and `_`, starting with a letter. Unique among loaded packs. |
| `typed` | Default `true`: the grammar itself enforces `bool`, `int_range`, `enum`, `date`, `time`, `money` and `code` values, so a confined model can't write a bad one. With `false`, those types are checked by lint only. |
| `values` | Default `{"class": "text"}`: any value without `:` `[` `]` or control bytes, spaces allowed. `{"class": "token", "max_len": N}`: no spaces; a space or delimiter is percent-escaped (`%20`). |
| `intents[].name` | 1 to 32 capital letters A-Z, no digits or `_`. **No name may be a prefix of another** in the whole grammar (core and code included): the automaton ends a name at its first exact match, so `FLIGHT` and `FLIGHTS` can't both exist. |
| `glyph` | Optional. One short symbol, unique across the grammar. The keyboard and glyph line show it. |
| `role` | `cognitive` (default: a reasoning step), `read` (looks something up), `write` (changes something: never run from a rune), `shell` (runs a process: never run from a rune), `message` (a result or report). |
| `doc` | One line, up to 200 bytes. `explain` and the keyboard show it. |
| `fields` | In canonical order: the order a rune must write them in. At most 12 single fields. |

**Fields.** `{"field": "one", "name": ..., "required": bool, "kind": ...}` is
one `name=value` pair. `{"field": "list", "stem": ..., "plural": ..., "min": N, "kind": ...}`
is a list written `stem0=..:stem1=..`, numbered from 0 with no gaps. Keys
are 1 to 32 lowercase letters or `_`, with no digits, since digits number
the list items. `required` and `min` are checked by lint, and a confined
writer can't skip them.

**Kinds.** Write a kind as a name, or as an object when it has parameters:

| Kind | Values | Example |
|---|---|---|
| `any` (default) | anything the pack's value class allows | `city=New York` |
| `bool` | `true`, `false` | `async=false` |
| `{"kind": "int_range", "min": 1, "max": 9}` | integer in range, no leading zeros | `adults=2` |
| `{"kind": "enum", "values": [...]}` | one listed word (up to 20,000) | `cabin=economy` |
| `{"kind": "enum", "values_file": "menu.txt"}` | the same, one value per line in a file beside the pack (`#` comments and blank lines skipped) | `item=masala chai` |
| `date` | a real date, `YYYY-MM-DD` | `depart=2027-01-15` |
| `time` | 24-hour `HHMM` (`:` separates fields, so no colon) | `leaves=0640` |
| `money` | ISO currency, amount, up to two decimals | `price=USD129.50` |
| `{"kind": "code", "min": 3, "max": 3}` | capital letters and digits | `from=SAN`, `sku=AB12C` |
| `path`, `span` | a relative path; `path#START-END` | `file=reports/q3.csv` |

## Requests and results

A pack describes both sides. A request rune (`FLIGHTS`, role `read`) says
what to look up. A result rune (`FARE`, role `message`) is the shape of
one answer, with required fields for what every answer must carry:

```
[FLIGHTS:from=SAN:to=JFK:sort=price]
[FARE:flight=AA1234:from=SAN:to=JFK:depart=2027-01-15:price=USD129.50]
```

A tool that answers a request writes result runes, and the same grammar
checks them. So a model summarising flights can't return a price without a
currency, or a date that doesn't exist.

Anything that changes the world (`BOOK`, `ORDER`, `SHIP`) has the `write`
role. It is named in a rune and never run from one: a person or an audited
tool carries it out.

## Examples and tests

Every `packs/NAME.json` has a `packs/NAME.runes` beside it: example lines,
`#` comments allowed. `cargo test -p code-runes --test packs` checks that:
- every pack loads, alone and with all the others;
- every example parses and the automaton accepts it;
- every example lints clean and is in canonical form;
- every example explains;
- every intent of the pack has at least one example.

Packs written apart collide: in the first seven, three packs reached for 📈
and two for 💰. The shipped packs were fixed, so they now load together:

```text
$ code-runes packs check packs/*.json
ok: 9 packs, 68 intents load together (core and code included)
```

When packs do clash, `packs check` shows every clash at once, not only the
first one the loader stops at. It lists repeated names, names that prefix
another, and repeated glyphs (`U+FE0F` ignored), against core and code too, and
offers free glyphs. Pick one that reads right; the offer only says it's free.
It exits 1 on any clash. [AGREEMENTS.md](AGREEMENTS.md) shows a clash output.

Glyphs only have to be unique among packs loaded together. To give one glyph
different meanings in different settings, write an agreement:
see [AGREEMENTS.md](AGREEMENTS.md).

## Tools

A pack can come with a tool that answers its requests. The tool is
`packs/NAME/tool.py`, with sample requests in `packs/NAME/requests.runes`.
- **Input and output:** it reads request runes on stdin and prints result
  runes on stdout, nothing else. Notes, warnings and "not run" messages go
  to stderr. It never carries out a `write` or `shell` rune; it names the
  action on stderr.
- **Helper:** `packs/runes.py` (standard library only) parses requests and
  writes results in canonical order:

  ```python
  import sys
  from runes import Pack, money
  pack = Pack.load("travel")
  for intent, f in pack.requests(sys.stdin):
      print(pack.rune("FARE", flight="AA1234", from_="SAN", to="JFK",
                      depart="2027-01-15", price=money("USD", 129.5),
                      source="sample"))
  ```

- **Check:** `packs/check-tool.sh NAME` runs the requests through the
  tool. Every request and every result must pass
  `code-runes check --pack packs/NAME.json`.

## Checklist for a new pack

1. Pick intent names and glyphs that don't collide with any other pack:
   `code-runes spec` lists what's taken, and `code-runes packs check
   packs/*.json` finds every clash.
2. Prefer closed kinds (`enum`, `code`, `int_range`, `date`, `money`) over
   `any`. Every closed field is one fewer thing a model can get wrong.
3. Mark what a request can't do without as `required`. Optional fields
   should have a sensible default when absent.
4. Write a result rune for each request whose answer has a shape.
5. Give `write` or `shell` to anything that acts. Keep `read` for lookups.
6. Add `NAME.runes` with at least one line per intent, and run
   `grep -v '^#' packs/NAME.runes | code-runes check --pack packs/NAME.json -`
   (`check` reads runes only; the comments are for people).

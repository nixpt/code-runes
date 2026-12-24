# The rune grammar

This is the wire format that `rune-grammar` parses and writes. The code in
`crates/rune-grammar/src/spec.rs` is the source of truth;
`code-runes spec` prints the same table and `code-runes spec --json`
exports it (the export is committed as `spec/grammar.json` and a test keeps
it in step with the code).

## A rune

```text
[INTENT:key=value:key=value]
```

- One rune per line. Optional spaces or tabs before `[`; nothing after `]`.
- `INTENT` is an uppercase name from one of the grammar's packs.
- Then zero or more `:key=value` pairs, at most 12 per rune.
- A key is either a fixed field name (`target`) or a list stem plus a
  decimal index (`step0`, `step1`, ...).
- A fixed key appears at most once. A list's keys count from 0 in the
  order they appear: `step0`, then `step1`, with no gaps, repeats or
  leading zeros (`step00`, `step2` after `step0`).
- `[` and `]` may not appear inside the rune.

A stream is rune lines joined by `\n`. When a stream is parsed, blank lines
are skipped, trailing whitespace on a line is ignored, and every other line
must be a rune. Errors are reported per line with the 1-based line number.

## Canonical form

The grammar accepts the fields in any order (each fixed key once, each list
numbered in sequence). The canonical form, which the writer (`encode`,
`Op::to_compact`) always produces and `lint` checks for, is:

- fields in the intent's declared order, each list's items together;
- list items numbered from 0 with no gaps (the grammar already demands
  this; `lint` also reports it for an `Op` built by hand);
- every required field present;
- each value of the right kind (see below).

`code-runes check` validates a stream and prints canonical forms without
running anything.

## Economy

The grammar decides what a rune may look like, not how much a message says.
The rule for writers, human or model, is to say the least that carries the
meaning:

- one rune when there is one fact (`[REPORT:gate=green]` is a whole reply);
- no restating of runes received (a count in a `VERIFY` is enough);
- a value names a fact; detail goes in a file the rune points to;
- a glyph line only when a person is reading.

`economy` (in `rune-grammar`) checks a parsed stream and returns notes:

| Note | When |
|---|---|
| long value | a free-text value over 60 characters, counted after percent-decoding (paths, spans, numbers and closed sets are exempt) |
| repeated rune | a rune identical to an earlier one in the stream |
| long stream | more than 8 runes, when no budget is set |
| over budget | more runes than `Budget::max_runes` |

Notes never make a stream invalid. A budget is the one hard limit:
`code-runes check --max-runes N` and the MCP `runes_check` argument
`max_runes` fail a stream with more than N runes, so an order can cap a
reply.

## Packs

A pack is a table of intents that share one value class.

### core

The 11 reasoning intents, with free text values.

| Intent | Fields (canonical order; `[x]` optional) |
|--------|-------------------------------------------|
| `SEARCH` | `target` `[constraint]` |
| `PLAN` | `goal` `step0..` |
| `REASON` | `method` `premise0..` |
| `COMPARE` | `subject0..` `criterion0..` |
| `VERIFY` | `claim` `evidence0..` |
| `REFLECT` | `subject` `question` |
| `RECALL` | `key` `[context]` |
| `CREATE` | `pattern` `constraint0..` |
| `EXECUTE` | `task` `async` |
| `ASK` | `question` `[scope]` |
| `SUMMARIZE` | `input0..` `[focus]` |

Text values: any byte `>= 0x20` except `:` `[` `]`. Spaces, `=` and
non-ASCII UTF-8 are allowed; a value may be empty. Core intents are
reasoning steps; nothing executes them.

### code

Coding lookups and pointer-only messages, with typed token values. See
[CODE-PACK.md](CODE-PACK.md) for each rune.

Token values: 1 to 96 bytes of printable ASCII (`0x21`..`0x7E`) except
`:` `=` `[` `]`. No spaces, so a value cannot be a sentence. Write the
characters you need with percent escapes:

| Escape | Character |
|--------|-----------|
| `%20` | space |
| `%3A` | `:` |
| `%3D` | `=` |
| `%5B` `%5D` | `[` `]` |
| `%25` | `%` |

The code pack is typed: the grammar itself rejects a bad value for a
`bool`, an enum or an integer range (integers in decimal, no leading
zeros). These checks run on the wire form, before percent-decoding.

## Value kinds

| Kind | Meaning |
|------|---------|
| any | free value within the pack's value class |
| bool | `true` or `false` |
| int range | decimal integer in a closed range, no leading zeros |
| enum | one word from a closed set |
| path | a path relative to the working root; no `..`, not absolute |
| span | `path` or `path#START-END`, 1-based inclusive lines |
| date | a real calendar date, `YYYY-MM-DD` (no February 30) |
| time | 24-hour `HHMM` (no colon: `:` separates fields) |
| money | ISO currency then amount, up to two decimals: `USD129.50` |
| code | capital letters and digits, a set length range: `SAN`, `AB12C` |

In a typed pack the grammar enforces bool, int range, enum, date, time,
money and code, and the FSM admits a prefix only if some valid value
still starts with it (tested exhaustively for date and time). In a text
pack an enum word may be non-ASCII (`café`); the parser and the FSM both
compare it as UTF-8 bytes. Packs beyond core and code come from JSON
files; see [PACKS.md](PACKS.md).

## The FSM

`Fsm` is a byte-level automaton that admits exactly the strings
`parse_line` accepts (randomized and exhaustive tests in
`tests/fsm_equiv.rs` check this). It offers a fixed key only while that
key is unused and a list key only with the next index, and it offers `:`
only when another key can follow, so a confined decoder cannot repeat a
key and every byte it is offered still leads to a complete rune. Use it to
confine a decoder:

```rust
use rune_grammar::{Fsm, Grammar};

let mut fsm = Fsm::new(Grammar::code());
for b in b"[READ:span0=src/lib.rs]" {
    assert!(fsm.allowed_bytes().contains(b));
    assert!(fsm.step(*b));
}
assert!(fsm.is_done());
```

Mask the model's next-token choices to `allowed_bytes()` and end the
sequence when `is_done()` is true. The 12-param cap keeps every rune
finite.

## GBNF export

Grammar engines that take a grammar instead of a mask callback, such as
llama.cpp, get one generated from the same spec table:

```sh
code-runes gbnf --max-runes 3 > runes.gbnf          # llama.cpp "grammar"
code-runes gbnf --lark --max-runes 3 > runes.lark   # llguidance (llama.cpp -DLLAMA_LLGUIDANCE=ON)
```

`--pack` and `--agreement` work as in every other command. In Rust:
`rune_grammar::to_gbnf(&grammar, &ExportOptions { max_runes })` and
`to_lark`.

The export is the **canonical** form only: fields in declared order, list
items together and numbered from 0. Any-order fields would take every
permutation of the keys, and a model only has to write runes, which
`encode` always writes canonically. Beyond that it is stricter than the FSM
in two ways a decoder wants: required fields and list minimums must be
present (the parser leaves those to `lint`), and in a token pack a `%`
must start an `%XX` escape with uppercase hex, as `encode` writes it. The
wire-byte limit of a token pack counts an escape as three bytes. Typed
kinds (bool, enum, int range, date with leap years, time, money, code) are
exact; path and span stay with `lint`, as in the FSM. Streams are runes
joined by `\n`, at most `--max-runes` of them.

Two properties are tested. Every string the grammar matches is accepted by
the FSM and `parse_line` (sound), and every rune `encode` writes that the
FSM accepts is matched (complete for canonical runes); see
`crates/rune-grammar/tests/gbnf.rs`; every rune line in the repository (docs,
examples, pack examples, eval cases and recorded model outputs) is matched
once written canonically (`crates/code-runes/tests/gbnf_repo.rs`).
`scripts/gbnf-conformance.sh` runs llama.cpp's own grammar parser over
12 grammars (four test grammars; core + code alone and with each shipped
pack) and about 13,700 cases (canonical runes, the repository's lines,
samples, streams, near-misses), and requires its verdict to match on every
one. At llama.cpp `1c67757` it does: 9,589 accepted, 4,106 rejected, no
mismatch.

Cost, measured with `scripts/gbnf-bench.py` (Qwen3.5 0.8B Q8_0, CPU,
8 threads, llama.cpp `1c67757`, greedy, 40 requests from
`eval/translate/cases.jsonl` x 3, 64-token budget):

| | runes that pass `check` | cut off by the budget | invalid | decode ms/token | setup ms/request |
|---|---|---|---|---|---|
| no grammar | 75/120 | 51 | 6 | 23.0 | 1.7 |
| GBNF | 111/120 | 9 | 0 | 24.0 | 3.2 |
| llguidance | 111/120 | 9 | 0 | 23.9 | 6.7 |

About 1 ms per token, 4% on this machine. llama.cpp checks the sampled
token against the grammar and masks the whole vocabulary only when it does
not fit, so the cost follows how often the model strays rather than the
vocabulary size. Every failure under a grammar was the token budget running
out (a small model repeating runes), never a malformed rune.

The Lark form writes each value as one regex terminal: llguidance lexes a
terminal in one step, and a value spelled out a character at a time
overflows its parser (which then stops confining).

## Glyph line

`glyph_line` renders a stream as the intents' glyphs joined by arrows, for
people reading along.

## Glyph form

Every core and code-pack intent has a glyph. The glyph form of a rune puts
the glyph where the intent name goes and leaves the fields alone:

```text
[DEF:symbol=parse_line:kind=fn]      [📍️:symbol=parse_line:kind=fn]
[SEARCH:target=coffee_shop]          [🔍️:target=coffee_shop]
```

`to_glyphs` writes it and `from_glyphs` turns it back into the ASCII
stream byte for byte; on the command line, `code-runes glyphs --full` and
`code-runes unglyph`. A glyph reads with or without its trailing U+FE0F.
`run`, `check`, `explain` and `glyphs` accept the glyph form as input.

The ASCII compact stream stays the only format the parser, the FSM, the
MCP server and grammar-confined decoding read. The glyph form is for
people: it is not shorter for a model. In the Llama 3.2 and Qwen 3.6
tokenizers an intent name costs 1 to 3 tokens and its emoji 2 to 4, so the
glyph form of a stream is a few tokens longer than the ASCII form. That is
also why keys and values stay ASCII.

| Code rune | Glyph | | Code rune | Glyph |
|---|---|---|---|---|
| `READ` | 📖️ | | `OUTLINE` | 🗺️ |
| `GREP` | 🔦️ | | `EDIT` | ✏️ |
| `DEF` | 📍️ | | `TEST` | 🧪️ |
| `REFS` | 🔗️ | | `WORK` | 📝️ |
| `LIST` | 🗂️ | | `REPORT` | 📨️ |

## Adding a pack

Write a `static` `Pack` table (name, value class, `typed`, intents with
their fields) and build `Grammar::new(&[&MY_PACK])`. Intent names must be
unique across the packs in one grammar. Parser, writer, FSM, lint and
glyph line all work on the new pack unchanged; `tests/fsm_equiv.rs`
builds such a grammar.

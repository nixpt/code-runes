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

## Glyph line

`glyph_line` renders a stream as the intents' glyphs joined by arrows, for
people reading along. It is optional output only: nothing needs to read or
write glyphs, and code-pack intents have no glyph.

## Adding a pack

Write a `static` `Pack` table (name, value class, `typed`, intents with
their fields) and build `Grammar::new(&[&MY_PACK])`. Intent names must be
unique across the packs in one grammar. Parser, writer, FSM, lint and
glyph line all work on the new pack unchanged; `tests/fsm_equiv.rs`
builds such a grammar.

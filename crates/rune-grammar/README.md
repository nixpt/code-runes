# rune-grammar

The grammar engine behind [code-runes](https://github.com/nixpt/code-runes).
One table of intents drives the parser, the writer, the validator, a
byte-level FSM for grammar-confined decoding, a linter and an optional
glyph line.

A rune is one operation on one line:

```text
[PLAN:goal=ship:step0=grammar:step1=pack]
```

A stream is rune lines joined by `\n`.

[Try it in your browser](https://nixpt.github.io/code-runes/): this crate, compiled to
WebAssembly, checks runes as you type and confines a small language model.

## Example

```rust
use rune_grammar::{encode, parse_line, FieldValue, Fsm, Grammar};

let g = Grammar::core();
let op = encode(&g, "PLAN", &[
    ("goal", FieldValue::one("ship")),
    ("steps", FieldValue::list(["grammar", "pack"])),
]).unwrap();
assert_eq!(op.to_compact(), "[PLAN:goal=ship:step0=grammar:step1=pack]");
assert!(Fsm::accepts(&g, &op.to_compact()));
assert_eq!(parse_line(&g, &op.to_compact()).unwrap(), op);
```

## What is in it

- `parse_line` / `parse_stream`: the validator.
- `encode` and `Op::to_compact`: the writer, always in canonical field order.
- `Fsm`: admits exactly what `parse_line` accepts, so it never offers a
  key that is already used. Mask a decoder with `allowed_bytes()` and stop
  when `is_done()`.
- `to_gbnf` / `to_lark`: the canonical form as a GBNF grammar (llama.cpp)
  or a Lark grammar (llguidance), generated from the same tables; every
  string it matches is one the FSM accepts.
- `lint`: canonical form above the grammar (field order, required fields,
  value kinds).
- `glyph_line`: an optional rendering for people. `to_glyphs` and
  `from_glyphs` convert losslessly between a stream and its glyph form
  (`[📍️:symbol=parse_line]`).
- `envelope`: `Envelope` puts a sender, a confidence and a context around
  a stream; `chain_confidence` takes the weakest link of a chain.
- `explain` / `explain_stream`: one plain-English sentence per rune, for
  people who do not read the wire format.
- Two packs: `CORE` (the 11 reasoning intents, free text values) and `CODE`
  (coding lookups, typed token values). `Grammar::core()`,
  `Grammar::code()` and `Grammar::core_and_code()` pick them.

Another vocabulary plugs in by writing a static `Pack` table and building
`Grammar::new(&[&MY_PACK])`.

The full wire format is in
[docs/GRAMMAR.md](https://github.com/nixpt/code-runes/blob/main/docs/GRAMMAR.md).

## Minimum Rust version

1.75, checked in CI.

## License

MIT or Apache-2.0, at your option.

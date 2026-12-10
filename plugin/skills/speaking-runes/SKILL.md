---
name: speaking-runes
description: How an agent speaks runes, the compact intent language of code-runes. Covers the 11 core intents and their fields, the code pack, the `[INTENT:key=value:...]` wire format, canonical order, the glyph form, envelopes, encoding English to runes and decoding runes back, and the economy rule (say the least that carries the meaning). Use when asked to answer, report or brief in runes, when reading a rune stream another agent sent, or when an order says runes only. Skip when the reader is a person who has not opted in to runes.
---

# Speaking runes

A rune carries one intent and its typed fields, not a sentence. Agents that
speak runes pass intent to each other unambiguously and in few tokens; a
person can still read any stream with `code-runes explain`.

The grammar is the source of truth, not this page: `code-runes spec` prints
it, `code-runes check` validates a stream, and `code-runes explain` turns
runes into plain English.

## Use this skill when

- an order or a person asks you to reply, report or brief in runes;
- another agent sent you a rune stream and you have to act on it;
- you hand work to a subagent and the order says runes only.

Do not use it when the reader is a person who has not opted in. Then write
plain language, or runes plus `code-runes explain` output.

## One rule: one intent, one meaning

Each intent has exactly one meaning. `SEARCH` is the one retrieval step, not
one of "find", "locate" and "look up". Two agents that run the same rune
must mean the same thing. Never invent an intent: an unknown name is a parse
error.

## The core intents (reasoning steps)

| Glyph | Intent | Fields (canonical order; `[x]` optional, `x0..` a list) | Means |
|---|---|---|---|
| 🔍️ | `SEARCH` | `target` `[constraint]` | Retrieve information |
| 📋️ | `PLAN` | `goal` `step0..` | Lay out steps in order |
| 🧠️ | `REASON` | `method` `premise0..` | Reach a conclusion from premises |
| ⚖️ | `COMPARE` | `subject0..` `criterion0..` | Weigh alternatives against criteria |
| ✅️ | `VERIFY` | `claim` `evidence0..` | Check a claim against evidence |
| 👁️ | `REFLECT` | `subject` `question` | Look at a state or an outcome |
| 💾️ | `RECALL` | `key` `[context]` | Fetch stored knowledge by key |
| 💡️ | `CREATE` | `pattern` `constraint0..` | Make something new |
| ⚡️ | `EXECUTE` | `task` `async` | Carry out an action |
| ❓ | `ASK` | `question` `[scope]` | Ask a direct question |
| 🗜️ | `SUMMARIZE` | `input0..` `[focus]` | Condense many inputs into one |

Keep them apart:

- `SUMMARIZE` condenses, `REASON` deduces, `CREATE` makes, `REFLECT` looks at
  an outcome.
- `SEARCH` retrieves from outside; `RECALL` fetches what was stored, by key.
- `VERIFY` decides a claim against evidence; `REFLECT` asks a question.
- `EXECUTE` acts; `PLAN` only lists the steps.

Core intents are reasoning steps: nothing executes them.

## The code pack (lookups and pointers)

`READ` `GREP` `DEF` `REFS` `LIST` `OUTLINE` run as read-only lookups
through the code-runes MCP server. `EDIT` and `TEST` name work for your own
tools. `WORK` (a work order) and `REPORT` (finished work) are pointer-only
messages between agents. The code-runes skill and `docs/CODE-PACK.md` have
the fields.

## Wire format

One rune per line:

```text
[INTENT:key=value:key=value]
```

- Fields in the intent's declared order; leave out an optional field you do
  not have (never `key=` with nothing).
- Lists are numbered from 0 with no gaps: `step0=a:step1=b`.
- `async` is `true` or `false`.
- Core values are text: anything but `:` `[` `]`. Short names usually take
  underscores: `target=coffee_shop`.
- Code values are tokens, 1 to 96 bytes with no spaces and none of
  `: = [ ]`; write `%20` for a space, `%3A` for `:`, `%3D` for `=`.
- A stream is runes on consecutive lines. Later runes can build on earlier
  ones. One intent per rune: two steps are two lines.

```text
[RECALL:key=release_notes:context=last_tag]
[VERIFY:claim=gate_green:evidence0=fmt:evidence1=clippy:evidence2=tests]
[EXECUTE:task=tag_v0.2.0:async=false]
[REPORT:ticket=CR-12:commit=3f2a9c1:gate=green]
```

## Glyph form (for people)

The glyph form puts the glyph where the intent name goes:
`[🔍️:target=coffee_shop]`. A glyph line shows a stream's intents at a
glance: `💾️ → ✅️ → ⚡️ → 📨️`. Both are for people. ASCII is the wire:
an emoji costs a model more tokens than the intent name. `code-runes glyphs`
writes the glyph line, `--full` the glyph form, and `code-runes unglyph`
turns it back, byte for byte.

## Envelopes

When a rune message needs a sender, confidence, entities or constraints, wrap
it in a JSON envelope (`{id, from, runes, confidence, ...}`) and check it
with `code-runes envelope`. Confidence is 0 to 1; a chain is as confident
as its weakest link.

## Encoding: English to runes

1. Find the intent: one main verb, one of the 11 (or a code-pack intent for
   a lookup, work order or report).
2. Put the subject in the intent's first field (`target`, `goal`, `claim`,
   ...). Drop articles and filler; keep the nouns that carry meaning.
3. Fill lists and the optional fields you have, in canonical order.
4. Several clauses become several runes, not one overloaded rune.
5. Run `code-runes check` before you send. Fix every error.

`code-runes translate` does this through a model you choose, checks the
result, retries once on an error, and falls back to an `ASK`.

## Decoding: runes to action

- Parse each line, look the intent up, read the fields by key; rebuild
  lists from `key0`, `key1`, ...
- `code-runes explain` gives one plain sentence per rune.
- Recover the meaning, not the wording: the round trip to English is lossy
  by design.
- A rune that does not parse is named in your reply, not guessed.

## Economy: say the least that carries the meaning

Runes save tokens only if you write few of them.

- One rune when there is one fact. `[REPORT:gate=green]` is a whole reply.
- Do not restate runes you received. A count in a `VERIFY` is enough:
  `[VERIFY:claim=r1_decoded:evidence0=17_runes]`.
- A value names a fact; it is not a sentence. Put detail in a file and point
  to it.
- A glyph line only when a person is reading.

`code-runes check` prints `note:` lines for a free-text value over 60
characters, a repeated rune and a stream over 8 runes. Notes do not fail the
check. `code-runes check --max-runes N` is a hard budget: when an order
gives you one, a longer reply fails.

## Gotchas

| Mistake | Fix |
|---|---|
| Inventing an intent (`FIND`, `ANALYZE`) | Use the canonical one (`SEARCH`, `REASON`) |
| Inventing a key (`message=`) | `code-runes spec` lists every key; the checker names the bad one |
| `key=` for a field you do not have | Leave the field out |
| `step=a:step=b` | Number the list: `step0=a:step1=b` |
| Fields out of order | Follow the order in `code-runes spec` |
| Two steps in one rune | One rune per step |
| A sentence in a value | Name the fact; point to the detail |
| A spelling variant (`SUMMARISE`) | Only the canonical spelling parses |
| Runes to a person who did not opt in | Plain language, or add `code-runes explain` output |

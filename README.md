# code-runes

[![crates.io](https://img.shields.io/crates/v/code-runes.svg)](https://crates.io/crates/code-runes)
[![docs.rs](https://img.shields.io/docsrs/rune-grammar)](https://docs.rs/rune-grammar)

**[Try it in your browser](https://nixpt.github.io/code-runes/)**: check runes as you
type, or watch a small model write them, with nothing to install.

Rune streams for coding agents. One MCP call carries several read-only code
lookups and returns all the results:

```
[DEF:symbol=parse_line:kind=fn]
[REFS:symbol=MAX_PARAMS:scope=crates:max=20]
[READ:span0=crates/rune-grammar/src/spec.rs#1-20:span1=Cargo.toml]
[GREP:pattern=fn%20transition:glob=*.rs]
```

On three lookup tasks in this repo that took 7 batch calls against 13 to 20
plain tool calls, and about 7x fewer bytes than whole-file reads
([measurement](docs/MEASUREMENT.md)).

Edits and test runs are never executed from a rune. `EDIT` and `TEST` runes
name the site or targets; the agent does the work with its own audited tools.

## What is in the box

```
crates/rune-grammar   the grammar engine: spec tables -> parser, writer, validator, FSM, lint, glyph line
crates/code-runes     executor, CAISON input, CLI and MCP server over stdio or HTTP (binary: code-runes)
plugin/               Claude Code plugin: MCP server, hooks, the runes command + skills (code-runes, speaking-runes, writing-runes)
.claude-plugin/       marketplace manifest, so this repo can be added as a plugin marketplace
opencode/             opencode config and instructions
spec/grammar.json     the grammar exported as data (checked against the code by a test)
packs/                domain packs as JSON (assistant, travel, cafe, books, ...), each with example lines
examples/             rune streams, envelopes, a CAISON order, a CAISON config and task JSONL
eval/translate/       55 English requests and what a correct rune translation looks like
docs/                 user docs, release steps, measurement
crates/rune-grammar-wasm  the grammar engine for the browser (validator + token mask)
site/                 the web page: a rune playground, and a small model writing rune streams under confinement
.github/workflows/     CI and the tag-triggered crates.io publish
```

## Documentation

- [docs/GRAMMAR.md](docs/GRAMMAR.md): the wire format, packs, value kinds, the FSM
- [docs/CODE-PACK.md](docs/CODE-PACK.md): every coding rune, its output, the config file
- [docs/PACKS.md](docs/PACKS.md): write a domain pack: your own runes, as a JSON file
- [docs/AGREEMENTS.md](docs/AGREEMENTS.md): agree which packs and glyphs are in force, so one glyph can mean different runes in different settings
- [docs/PLUGINS.md](docs/PLUGINS.md): Claude Code, opencode and other MCP clients
- [docs/DUET.md](docs/DUET.md): Claude Duet, claude.ai and other remote clients: the server over HTTP, with no file access
- [docs/SECURITY.md](docs/SECURITY.md): what the server can and cannot read
- [docs/RELEASING.md](docs/RELEASING.md): how releases reach crates.io
- API docs: [rune-grammar](https://docs.rs/rune-grammar), [code-runes](https://docs.rs/code-runes)

## The wire format

A rune is one line: `[INTENT:key=value:key=value]`. A stream is rune lines
joined by `\n`. The ASCII compact stream is the only carrier anything needs
to read or write. Glyph lines are an optional rendering for people.

- Optional spaces or tabs before `[`; nothing after `]`.
- At most 12 `key=value` pairs per op.
- Keys come from the intent's spec: a fixed name (`target`) or a list stem
  plus an index (`step0`, `step1`, ...). A fixed key appears at most once;
  list indices count from 0 in order, without gaps or repeats.
- The **core** pack (the 11 reasoning intents `SEARCH PLAN REASON COMPARE
  VERIFY REFLECT RECALL CREATE EXECUTE ASK SUMMARIZE`) uses text values: any
  byte `>= 0x20` except `:` `[` `]`. This is unchanged from the existing core
  wire, so existing core streams and confined decoders keep working.
- The **code** pack uses token values: 1 to 96 printable ASCII bytes with no
  spaces and none of `: = [ ]`, so a value cannot be a sentence. Percent-escape
  when needed (`%20` space, `%3A` colon, `%3D` equals, `%5B` `%5D`, `%25`). It
  is typed: enum, int-range and bool fields are enforced by the grammar.

`code-runes spec` prints the table; `code-runes spec --json` exports it.

### Code pack

| Rune | Role | Fields (canonical order; `[x]` optional) |
|------|------|-------------------------------------------|
| `READ` | read | `span0..` = `path` or `path#START-END` |
| `GREP` | read | `pattern` `[glob]` `[scope]` `[max]` |
| `DEF` | read | `symbol` `[kind]` `[scope]` |
| `REFS` | read | `symbol` `[scope]` `[max]` |
| `LIST` | read | `[scope]` `[glob]` `[depth]` `[max]` |
| `OUTLINE` | read | `path0..` |
| `EDIT` | write (not run) | `span` `action` = replace, insert or delete |
| `TEST` | shell (not run) | `runner` = cargo, pytest, npm, go or make; `target0..` |
| `WORK` | message | `ticket` `[repo]` `[done_when]` `file0..` |
| `REPORT` | message | `[ticket]` `[commit]` `[branch]` `[tests]` `[gate]` `file0..` |

`WORK` and `REPORT` carry one fact per field (`commit=3f2a9c1`,
`tests=41_passed`, `gate=green`) so another agent can read them by key.

### Domain packs

Any field can add its own runes as a JSON file, with no code:
`--pack FILE` on any command, or `CODE_RUNES_PACKS=a.json:b.json` for
every run, the hook and the MCP server. Every tool then serves the pack's
runes, because every tool reads the one table. That includes the checker,
the automaton that confines a model, lint, `explain`, glyphs, `translate`
and the keyboard. Packs add typed fields for everyday values (`date`,
`time`, `money`, `code`, and choice lists read from a file) and can describe
results as well as requests:

```text
$ code-runes explain --pack packs/travel.json <<< '[FLIGHTS:from=SAN:to=JFK:sort=price]'
Find flights between two airports; without depart, the cheapest days: from SAN, to JFK, sort price.
$ code-runes check --pack packs/travel.json <<< '[FLIGHTS:from=SAN:to=JFK:depart=2027-02-30]'
1: error: value of depart: want a real date, YYYY-MM-DD
```

[docs/PACKS.md](docs/PACKS.md) is the authoring guide.

## The grammar engine

`rune-grammar` is table-driven. A `Pack` is a static table of `IntentSpec`s;
each has fields in canonical order (`Field::One` or an indexed `Field::List`)
with a `Kind`: `Any`, `Bool`, `IntRange`, `Enum`, `Path` or `Span`. The pack
sets the value class (`Text` or `Token { max_len }`) and whether the grammar
enforces kinds (`typed`). The same code serves every pack:

- `parse_line` / `parse_stream`: the validator.
- `encode` and `Op::to_compact`: the writer, always in canonical order.
- `Fsm`: a byte-level automaton that admits exactly what `parse_line`
  accepts, so it never offers a key that is already used. Use `allowed_bytes()` to mask a decoder and force end of sequence
  when `is_done()`.
- `lint`: canonical form (field order, required fields, value kinds)
  above the grammar.
- `glyph_line`: optional human-facing rendering.
- `explain` / `explain_stream`: one plain-English sentence per rune
  (`code-runes explain`).

Another vocabulary plugs in by writing a `Pack` table and building
`Grammar::new(&[&MY_PACK])`; `tests/fsm_equiv.rs` does exactly that.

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

## In-browser demo

Live at **<https://nixpt.github.io/code-runes/>**. The playground at the top
checks rune lines as you type with the 284 KB grammar module (96 KB gzipped) and lists every
code-pack rune with its fields; it downloads no model. Below it,
SmolLM2-360M-Instruct (the default; 367 MB download) or SmolLM2-135M-Instruct (the light option; 139 MB) turns a
coding request into a rune stream, running entirely in the browser on the
CPU (transformers.js on ONNX Runtime Web). With confinement on, `rune-grammar`
compiled to WebAssembly masks every token the grammar would reject: it walks
the model's token byte table as a trie from the current `Fsm` state, and end
of sequence is allowed only after a complete rune. The prompt's grammar
section, the mask and the validator all come from the same spec table.

The **rune keyboard** (<https://nixpt.github.io/code-runes/keyboard.html>) is
for typing runes on a phone or anywhere without the CLI. It has a key for
each of the 11 core intents and 10 code-pack runes, plus the three gestures
👍 👎 🤠. Tapping a key opens that rune's fields: free text, choices,
number ranges and lists. The line is written in canonical order and
checked by the same grammar module as you type, and a line with a missing
required field can't be added. Copy the stream as runes, in glyph form or
as a glyph line, and paste it into any harness. The keys and fields are
read from the grammar's spec, so they can't drift from it.

```sh
cd site
npm ci
CARGO_TARGET_DIR=../target sh build.sh   # wasm module -> pkg/, runtime -> vendor/
node serve.mjs                          # http://127.0.0.1:8787/
node test/headless.mjs --bench --offline   # headless Chrome: load, latency, 30-prompt compare
node test/playground-check.mjs            # headless Chrome: playground verdicts, no model
node test/keyboard-check.mjs              # headless Chrome: the rune keyboard, no model
```

On 30 requests, confined, greedy decoding: the 360M model wrote 30/30
valid streams (27 canonical, 22 with the expected intent); the 135M model
27/30 (24, 9). Unconfined, the same models managed 14/30 and 8/30 valid.

The model weights are fetched from Hugging Face by the browser on first use
and cached there; nothing model-related is committed. Results of the
headless run (`--model SmolLM2-135M-Instruct` for the light model) are in
[docs/DEMO.md](docs/DEMO.md).

## Send tasks

The demo's model also takes tasks as JSON Lines, one task per line, and
answers each with one JSON report line, in the same order. Runes are only
written, never run.

```json
{"id":"t1","task":"find where MAX_PARAMS is defined and used","done_when":{"type":"runes","valid":true,"intents":["DEF","REFS"]},"budget":{"max_tokens":64,"max_runes":3},"model":"360M"}
```

- `task`: the request in words, or a rune (such as a `WORK` rune), passed
  to the model unchanged.
- `done_when` (required): `"type":"runes"` with any of `valid` (bool),
  `lint_clean` (bool) and `intents` (these intents appear in the stream
  in this order; other runes may come before, between or after). Nothing
  free-form; an unknown key refuses the task.
- `budget` (optional): `max_tokens` 1..256 (default 64), `max_runes` 1..6
  (default 3). `model` (optional): `135M` or `360M` (default 360M).

```json
{"ok":true,"id":"t1","task":"...","runes":"[DEF:...]\n[REFS:...]","valid":true,"lint_clean":true,"done_when":{"passed":true,"failed":[]},"summary":"<the stream in plain words>","doubts":["..."],"usage":{"tokens":23,"first_token_ms":700,"ms":1800,"model":"SmolLM2-360M-Instruct"}}
```

`ok` is whether `done_when` passed. A task refused at intake gets
`"ok":false` and the reason in `blocked`. Two doors, one engine
(`site/tasks.js`):

- the page's **Tasks** panel: paste or drop a `.jsonl` file, run, download
  `reports.jsonl`;
- headless: `node site/run-tasks.mjs [--model 135M|360M] tasks.jsonl > reports.jsonl`
  (reports on stdout, logs on stderr; exit 0 when every task passed, 1
  when any did not, 2 when the run failed).

[examples/tasks.jsonl](examples/tasks.jsonl) has 8 tasks; the 360M
model's reports for them are in [docs/DEMO.md](docs/DEMO.md).

## Runes to English

`code-runes explain` turns a rune stream into one plain sentence per rune:

```text
$ printf '[DEF:symbol=parse_line:kind=fn]\n[GREP:pattern=fn%%20transition:glob=*.rs]\n' | code-runes explain
Find where the fn `parse_line` is defined.
Search for lines matching `fn transition` in files matching *.rs.
```

A line that is not a valid rune is reported with the reason, and the exit
status is 1. `--json` prints one `{"line","ok","text"}` object per line.
For people who read glyphs, `code-runes glyphs --full` writes the glyph
form, with each intent's glyph in place of its name (`[📍️:symbol=parse_line]`), and
`code-runes unglyph` turns it back into the exact ASCII stream. `run`,
`check` and `explain` accept it as input. The glyph form is a display
layer: models read the ASCII stream, which is also a few tokens shorter
([docs/GRAMMAR.md](docs/GRAMMAR.md#glyph-form)).

## English to runes

code-runes has no model of its own. `code-runes translate` builds a prompt
from the grammar, pipes it to a model command you choose, checks the reply
with the grammar, retries once with the checker's error, and falls back to
an `ASK` rune carrying your words, so the result is always a valid stream:

```text
$ export CODE_RUNES_TRANSLATOR='claude -p --model haiku'   # reads stdin, prints the reply
$ code-runes translate "merge 224 and 225, then gate the result"
[EXECUTE:task=merge_224_and_225:async=false]
[TEST:runner=make:target0=gate]
```

`--context "Merge PR #3?"` gives a short reply such as "yes" its question;
`--json` reports attempts and whether the fallback was used.

**The prompt hook.** The plugin registers `code-runes hook prompt` for
Claude Code's `UserPromptSubmit`. Each message you send gets a rune reading
added to the model's context, beside your words (which take precedence):

- **Runes you type** (ASCII or glyph form) are explained. No model.
- **Typed stand-ins** let you send glyphs without an emoji keyboard or
  font: an intent's name as a shortcode (`:verify:` is ✅️, `:execute:` is
  ⚡️), a codepoint (`0x1F44D`, `0x0001F44D`, `U+1F44D`), or a gesture
  name (`:+1:`, `:-1:`, `:howdy:`).
- **A lone gesture or glyph** is read as the answer to the last question in
  the transcript. No model:

  | You send | Read as |
  |---|---|
  | 👍 `:+1:` `0x1F44D` | yes: `[EXECUTE:task=<the question>:async=false]` |
  | 👎 `:-1:` | no |
  | 🤠 `:howdy:` | how are you doing? `[ASK:question=status]` |
  | an intent glyph (`:summarize:`, ...) | that intent applied to the question, e.g. `[SUMMARIZE:input0=<the question>]` |

- **English** is translated only when `CODE_RUNES_TRANSLATOR` names a model
  command; without one it is left alone. A short reply is read as the
  answer to the last question.

Slash commands, `!` shell lines and messages over 4,000 characters are
skipped, and the hook never blocks a message. `CODE_RUNES_HOOK=off` turns it
off. Each model call is limited to `CODE_RUNES_TRANSLATOR_TIMEOUT` seconds
(default 12), and the hook to 30 s. `--plain` prints the reading as plain
text instead of Claude Code's JSON, for harnesses that add a hook's stdout
to the context as is.

How well this works was measured on 55 requests before it shipped: Claude
Haiku 5.5 with one retry passed 50 (38 of 40 short human requests); keyword
rules passed 13 ([eval/translate/RESULTS.md](eval/translate/RESULTS.md)). A
call through a full agent CLI took about 7 s; a direct API call is faster.

## Runes mode

`/code-runes:runes on` asks this agent, and every subagent it starts, to
speak runes; `/code-runes:runes off` returns to plain language, and
`/code-runes:runes status` says which. `/code-runes:runes explain STREAM`
decodes a stream into plain English (with no stream, the last one in the
conversation).

The switch is one word in a file, read by the plugin's hooks:
`code-runes hook prompt` adds a short reminder to every message while it is
on, and `code-runes hook subagent` (a `SubagentStart` hook) tells each new
subagent to report in runes. Any harness that runs the prompt hook, such as
bro with `--plain`, follows the same switch. From a shell:

```sh
code-runes mode on        # or off, or status
```

The file is `$CODE_RUNES_STATE_DIR/mode`, else
`$XDG_STATE_HOME/code-runes/mode`, else `~/.local/state/code-runes/mode`.
`CODE_RUNES_MODE=on|off` overrides it for one process, and
`CODE_RUNES_HOOK=off` silences every hook. In a test with Claude Haiku 5.5
and Sonnet 5.5, both answered plain-English questions in runes while it was
on, and a subagent reported in runes.

## Envelopes

A rune says what to do; an envelope says who is asking and how sure they
are. `rune_grammar::Envelope` is a JSON object around a rune stream:

```json
{"id":"m2","from":{"name":"reviewer","role":"reviewer"},
 "runes":"[VERIFY:claim=gate_green:evidence0=60_passed]\n[REPORT:ticket=CR-12:gate=green]",
 "confidence":0.8,"context":{"task":"CR-12"},
 "entities":[{"name":"3f2a9c1","type":"commit"}]}
```

`id`, `from.name`, `runes` and `confidence` (0 to 1) are required;
`context` (`domain`, `task`, `memory`), `entities` and `constraints` are
optional. Loading refuses a confidence outside 0 to 1, and
`Envelope::check` validates the rest and parses the runes. The sender is
whatever the sender wrote: it is a claim, not an identity check.
`chain_confidence` gives a chain of envelopes the confidence of its weakest
link. `confidence_from_words` reads certainty words ("probably", "I doubt")
for a translator with nothing better.

```text
$ code-runes envelope examples/envelopes.jsonl
m1 from lead (0.95):
  Work order CR-12 in code-runes, files src/fsm.rs; done when tests_green.
m2 from reviewer (0.80):
  Verify gate_green against 60_passed.
  Report on CR-12: commit 3f2a9c1, gate green.
chain confidence 0.80
```

## Install

Install the binary (it lands in `~/.cargo/bin`, which must be on `PATH`):

```sh
cargo install code-runes                  # from crates.io
cargo install --path crates/code-runes    # or from a checkout
code-runes --help
```

### Claude Code

```text
/plugin marketplace add nixpt/code-runes
/plugin install code-runes@code-runes
```

(`/plugin marketplace add /path/to/code-runes` works with a local checkout.)

The plugin starts `code-runes mcp` in the project directory, registers the
prompt and subagent hooks, and adds the `/code-runes:runes` command (runes
mode and `explain`, see [Runes mode](#runes-mode)) and three skills:
- `code-runes`: batching lookups through the server;
- `speaking-runes`: how an agent writes, reads and economises runes when an
  order says to talk in runes;
- `writing-runes`: how to make new runes for a field of work, as a domain
  pack with examples and a tool.

Without the plugin system:

```sh
claude mcp add code-runes -- code-runes mcp
```

### opencode

Copy `opencode/opencode.json` into your project (or merge its `mcp` and
`instructions` entries into your config) and copy `opencode/code-runes.md`
to `.opencode/code-runes.md`. opencode starts the server from its own
server process, so `code-runes` must be on that process's `PATH`; if
`opencode mcp list` shows `NotFound: ChildProcess.spawn`, put the absolute
path to the binary in `command`. Details in [docs/PLUGINS.md](docs/PLUGINS.md).

### Any MCP client

Run `code-runes mcp [--root DIR] [--config FILE]` as a stdio server. Tools:
`runes_batch`, `runes_check`, `runes_spec`, `runes_from_order`,
`runes_explain`, `runes_glyphs`, `runes_guide`.

### Claude Duet, claude.ai and other remote clients

`code-runes mcp --http ADDR` serves MCP over HTTP at `/mcp`, with every tool
but `runes_batch`: it reads no files, so it can be put on the internet and
added as a custom connector. `CODE_RUNES_HTTP_TOKEN` guards it, and is
required on any address but loopback. The `Dockerfile` builds it with every
domain pack (run it with `-e CODE_RUNES_HTTP_TOKEN=...`), and `render.yaml`
deploys it on Render. Setup:
[docs/DUET.md](docs/DUET.md).

## CLI

```text
code-runes run [--root DIR] [--config FILE] [STREAM|-]   run read-only runes
code-runes check [--max-runes N] [STREAM|-]              validate + lint + economy notes
code-runes spec [--json]                                 print the grammar
code-runes order FILE                                    CAISON order -> rune stream
code-runes glyphs [--full] [STREAM|-]                    glyph line, or the stream in glyph form
code-runes unglyph [STREAM|-]                            glyph form -> ASCII stream
code-runes explain [--json] [STREAM|-]                   runes -> plain English, one sentence per rune
code-runes envelope [FILE|-]                             check JSON Lines envelopes, say who sent what
code-runes translate [--context Q] [--json] [TEXT|-]     English -> runes via $CODE_RUNES_TRANSLATOR
code-runes hook prompt [--plain]                         UserPromptSubmit hook: runes, glyphs, gestures; English via a model
code-runes hook subagent                                 SubagentStart hook: subagents speak runes in runes mode
code-runes mode [on|off|status]                          runes mode: agents and their subagents speak runes
code-runes mcp [--root DIR] [--config FILE]              MCP server on stdio
code-runes mcp --http ADDR [--files]                     MCP server over HTTP; no file reads unless --files (loopback only)

--pack FILE (any command, repeatable) adds a domain pack; so does CODE_RUNES_PACKS
```

CAISON documents (orders with a `runes` array, and the optional
`code-runes.caison` config) are parsed with the [`caison`](https://crates.io/crates/caison) crate.

## Safety

- Only read-role runes execute. Paths are resolved inside the working root;
  `..`, absolute paths and symlinks that leave the root are refused.
- Hidden files and directories and `target`, `node_modules`, `dist`, `build`,
  `__pycache__` are skipped; files over 2 MiB and non-UTF-8 files are skipped.
- No network, no writes, no processes. (`code-runes translate` and the
  prompt hook run the model command you set in `CODE_RUNES_TRANSLATOR`;
  the MCP server never does.)

More in [docs/SECURITY.md](docs/SECURITY.md).

## License

MIT or Apache-2.0, at your option.

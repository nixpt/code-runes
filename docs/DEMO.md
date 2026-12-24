# In-browser demo: measured

`site/` runs SmolLM2 in the browser and confines it with `rune-grammar`
compiled to WebAssembly. The page loads SmolLM2-360M-Instruct by default
and offers SmolLM2-135M-Instruct as the light option (139 MB instead of
367 MB, about twice as fast, weaker answers). Numbers below are from `node site/test/headless.mjs
--bench --offline` in headless Chrome 2026-12 on a 32-core x86 Linux box, no
GPU, served by `site/serve.mjs` without COOP/COEP headers (like GitHub Pages),
so ONNX Runtime Web runs on **one CPU thread**.

## Runtime

transformers.js 4.3.2 (ONNX Runtime Web 1.31 dev, wasm backend). A custom
`LogitsProcessor` asks the wasm module for the allowed-token mask before
every sampled token and sets every other logit to `-Infinity`; end of
sequence is admitted only when the stream ends in a complete rune. The mask
walks the model's 49,152-token byte table as a trie from the current `Fsm`
state, pruning at the first rejected byte. No hand-written second grammar: the
prompt's grammar section, the mask and the validator read the same spec table.
The demo keeps the token mask rather than the exported GBNF: the browser
runtime has no grammar engine, and the mask comes straight from `Fsm`, so it
admits every field order the parser does. Engines that take a grammar
instead of a mask, such as llama.cpp, get one generated from the same table;
see "GBNF export" in GRAMMAR.md.

The system prompt plus eight example turns (698 tokens) is run once after
load and its key/value cache is reused for every request, so a request only
prefills its own ~18 tokens.

## Load and speed

| | SmolLM2-135M-Instruct q8 | SmolLM2-360M-Instruct q8 |
|---|---:|---:|
| model files downloaded (first visit) | 139.3 MB | 366.7 MB |
| load, first visit (download + session) | 7.0 s | 14.5 s |
| load, cached (later visits) | 0.8-1.0 s | 1.1 s |
| prompt prefix prefill, once per load | 12.2 s | 23.2 s |
| first token, mean over 60 runs | 0.68 s | 1.23 s |
| first token without the prefix cache | 12.3 s | 23.4 s |
| decode speed, mean | 20 tokens/s | 10 tokens/s |
| grammar mask, per token | 1.7 ms | 1.6 ms |

Page without the model: 27.7 MB raw, 6.8 MB gzipped, almost all of it the
ONNX Runtime wasm (26.9 MB). The rune-grammar module is 284 KB (96 KB gzipped); it was 121 KB before pack files, whose JSON parsing it now carries.
With threads (`serve.mjs --isolated`, COOP/COEP) the 135M model's
full-prompt prefill fell from 13.0 s to 4.0 s and decode rose to about 25 tokens/s.

## Confined vs unconfined, 30 requests

Prompts: [demo-prompts.txt](demo-prompts.txt), written before either arm ran.
Greedy decoding, at most 64 new tokens and 3 runes. **Valid**: every line
parses in the code pack. **Lint-clean**: also canonical (required fields,
no duplicate keys, typed values). **Intent**: the first rune has the expected
intent.

| model | arm | valid | lint-clean | intent matches |
|---|---|---:|---:|---:|
| 360M (default) | confined | 30/30 | 27/30 | 22/30 |
| 360M (default) | unconfined | 14/30 | 14/30 | 12/30 |
| 135M (light) | confined | 27/30 | 24/30 | 9/30 |
| 135M (light) | unconfined | 8/30 | 8/30 | 2/30 |

### Before and after the repeated-key fix

The first run of this comparison used a grammar whose byte FSM admitted a
repeated fixed key (`symbol=..:symbol=..`) or list index (`span0=..:span0=..`);
only `lint` rejected them. The grammar now refuses both, in the validator
and the FSM, for every pack, and list keys must count up from 0. Same
prompts, same greedy decoding, confined arm:

| model | valid before | valid after | lint-clean before | lint-clean after | intent before | intent after |
|---|---:|---:|---:|---:|---:|---:|
| 360M | 28/30 | 30/30 | 23/30 | 27/30 | 22/30 | 22/30 |
| 135M | 27/30 | 27/30 | 24/30 | 24/30 | 9/30 | 9/30 |

For the 360M model the fix closed both failures: its two key-repeat
loops became complete runes (`[REFS:symbol=lib:max=10:scope=lib]` instead
of `symbol=` repeated until the cap, `[DEF:symbol=..:scope=..:kind=fn]`
likewise), and four runes that had repeated a key or skipped list indices
(`scope=..:scope=..`, `span0=..:span100=..`) came out canonical. Its 3
lint notes left are field order (2) and span syntax (1).

The 135M model did not move. Its 3 failures, before and after, are
64-token cutoffs in a loop the grammar allows: new list items with the
same value (`span0=main.rs:span1=main.rs:...:span8=main.rs`), which the
earlier note here wrongly counted as repeated keys. The 12-param cap ends
that loop only after the token budget; a repeated-value rule would be a
lint-level policy, not grammar, so it is left out. Its intent errors are
mostly `GREP` or `READ` for everything; the 360M model follows the
examples far better. The unconfined arm did not change (no mask).

## Task JSONL, 360M

`node site/run-tasks.mjs --model 360M examples/tasks.jsonl` on the same
machine (one CPU thread, model cached): [examples/tasks.jsonl](../examples/tasks.jsonl)
holds 8 tasks, two of them written as `WORK` runes. 5 of 8 passed their
`done_when`; exit status 1 because some did not.

| id | ok | runes | tokens | done_when failed |
|---|---|---|---:|---|
| t1 | no | `[REFS:symbol=MAX_PARAMS:scope=glob]` | 15 | intents: want DEF, REFS in order, got REFS |
| t2 | yes | `[DEF:symbol=parse_line:kind=fn]` | 13 | - |
| t3 | no | `[READ:span0=crates/rune-grammar/src/fsm.rs:span1=Cargo.toml:...` | 64 | valid: want true, got false; intents: want READ in order, got none |
| t4 | yes | `[GREP:pattern=TODO:glob=*.rs]` | 14 | - |
| t5 | yes | `[OUTLINE:path0=crates/code-runes/src/exec.rs]` | 21 | - |
| t6 | no | `[TEST:runner=cargo:target0=tests:target1=tests:target2=tests...` | 48 | valid: want true, got false; intents: want TEST in order, got none |
| t7 | yes | `[TEST:runner=cargo:target0=green]` | 13 | - |
| t8 | yes | `[WORK:ticket=CR-8:done_when=docs_updated:file0=README.md:fil...` | 37 | - |

t1 wanted `DEF` then `REFS` and got only `REFS`. t3 and t6 hit their
token budget inside a list of items with the same value (the loop the
grammar allows, see above). t8 passed, but the model wrote the task's
`WORK` rune back unchanged; the report says so in `doubts`.

The reports, as written to stdout:

```text
{"ok":false,"id":"t1","task":"Find where MAX_PARAMS is defined and every place it is used.","runes":"[REFS:symbol=MAX_PARAMS:scope=glob]","valid":true,"lint_clean":true,"done_when":{"passed":false,"failed":["intents: want DEF, REFS in order, got REFS"]},"summary":"Find whole-word uses of a symbol: symbol MAX_PARAMS, scope glob.","doubts":["paths, symbols and patterns are the model's guesses; nothing was looked up or run"],"usage":{"tokens":15,"first_token_ms":1528,"ms":2973,"model":"SmolLM2-360M-Instruct"}}
{"ok":true,"id":"t2","task":"Where is the function parse_line defined?","runes":"[DEF:symbol=parse_line:kind=fn]","valid":true,"lint_clean":true,"done_when":{"passed":true,"failed":[]},"summary":"Find where a symbol is defined: symbol parse_line, kind fn.","doubts":["paths, symbols and patterns are the model's guesses; nothing was looked up or run"],"usage":{"tokens":13,"first_token_ms":1086,"ms":2318,"model":"SmolLM2-360M-Instruct"}}
{"ok":false,"id":"t3","task":"Read lines 1-40 of crates/rune-grammar/src/fsm.rs and the Cargo.toml file.","runes":"[READ:span0=crates/rune-grammar/src/fsm.rs:span1=Cargo.toml:span2=fsm.rs:span3=fsm.rs:span4=fsm.rs:span5=fsm.rs:span","valid":false,"lint_clean":false,"done_when":{"passed":false,"failed":["valid: want true, got false","intents: want READ in order, got none"]},"summary":"Line 1 is not a rune.","doubts":["stopped at the 64-token budget before the stream was complete","line 1: not a single [INTENT:key=value] op (brackets)","paths, symbols and patterns are the model's guesses; nothing was looked up or run"],"usage":{"tokens":64,"first_token_ms":2379,"ms":8638,"model":"SmolLM2-360M-Instruct"}}
{"ok":true,"id":"t4","task":"Search the Rust files for TODO.","runes":"[GREP:pattern=TODO:glob=*.rs]","valid":true,"lint_clean":true,"done_when":{"passed":true,"failed":[]},"summary":"Find lines matching a regex, optionally limited by glob and scope: pattern TODO, glob *.rs.","doubts":["paths, symbols and patterns are the model's guesses; nothing was looked up or run"],"usage":{"tokens":14,"first_token_ms":969,"ms":2301,"model":"SmolLM2-360M-Instruct"}}
{"ok":true,"id":"t5","task":"Outline crates/code-runes/src/exec.rs.","runes":"[OUTLINE:path0=crates/code-runes/src/exec.rs]","valid":true,"lint_clean":true,"done_when":{"passed":true,"failed":[]},"summary":"List the definitions in each file, with line numbers: path0 crates/code-runes/src/exec.rs.","doubts":["paths, symbols and patterns are the model's guesses; nothing was looked up or run"],"usage":{"tokens":21,"first_token_ms":1458,"ms":3495,"model":"SmolLM2-360M-Instruct"}}
{"ok":false,"id":"t6","task":"Run the cargo tests for fsm_equiv.","runes":"[TEST:runner=cargo:target0=tests:target1=tests:target2=tests:target3=tests:target4=tests:target5=tests:target6=tests:target7=tests:","valid":false,"lint_clean":false,"done_when":{"passed":false,"failed":["valid: want true, got false","intents: want TEST in order, got none"]},"summary":"Line 1 is not a rune.","doubts":["stopped at the 48-token budget before the stream was complete","line 1: not a single [INTENT:key=value] op (brackets)","paths, symbols and patterns are the model's guesses; nothing was looked up or run"],"usage":{"tokens":48,"first_token_ms":1177,"ms":5665,"model":"SmolLM2-360M-Instruct"}}
{"ok":true,"id":"t7","task":"[WORK:ticket=CR-7:repo=crates/rune-grammar:done_when=cargo_test_green:file0=crates/rune-grammar/src/fsm.rs]","runes":"[TEST:runner=cargo:target0=green]","valid":true,"lint_clean":true,"done_when":{"passed":true,"failed":[]},"summary":"Name tests to run; the agent's own shell tool runs them: runner cargo, target0 green.","doubts":["paths, symbols and patterns are the model's guesses; nothing was looked up or run"],"usage":{"tokens":13,"first_token_ms":3427,"ms":4681,"model":"SmolLM2-360M-Instruct"}}
{"ok":true,"id":"t8","task":"[WORK:ticket=CR-8:done_when=docs_updated:file0=README.md:file1=docs/DEMO.md]","runes":"[WORK:ticket=CR-8:done_when=docs_updated:file0=README.md:file1=docs/DEMO.md]","valid":true,"lint_clean":true,"done_when":{"passed":true,"failed":[]},"summary":"A work order that points: ticket, repo, files, done condition: ticket CR-8, done_when docs_updated, file0 README.md, file1 docs/DEMO.md.","doubts":["the model wrote the task back unchanged","paths, symbols and patterns are the model's guesses; nothing was looked up or run"],"usage":{"tokens":37,"first_token_ms":2666,"ms":6305,"model":"SmolLM2-360M-Instruct"}}
```

## Offline

After one visit, the page reloaded with the network off (service worker for
the page, runtime and wasm; Cache API for the model) loaded the model in
0.8 s and wrote a valid confined stream.

## Notes

- q8 uses dynamic activation quantization, so a cached prefix plus a short
  suffix gives slightly different logits than one long prefill (max logit
  difference 6.4 on the first step; greedy outputs can differ). With the 4-bit
  model the two paths matched exactly (difference 0), but 4-bit decoding was
  4x slower on one thread (5 tokens/s), so the page uses q8.
- Model: SmolLM2 by Hugging Face, Apache-2.0, fetched at runtime from
  huggingface.co; nothing model-related is in this repository.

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
state, pruning at the first rejected byte. No GBNF or second grammar: the
prompt's grammar section, the mask and the validator read the same spec table.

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
ONNX Runtime wasm (26.9 MB). The rune-grammar module is 121 KB (43 KB gzipped).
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

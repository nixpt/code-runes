# In-browser demo: measured

`site/` runs SmolLM2 in the browser and confines it with `rune-grammar`
compiled to WebAssembly. Numbers below are from `node site/test/headless.mjs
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
| load, cached (later visits) | 0.8-1.0 s | not measured |
| prompt prefix prefill, once per load | 12.2 s | 23.2 s |
| first token, mean over 60 runs | 0.68 s | 1.23 s |
| first token without the prefix cache | 12.3 s | 23.4 s |
| decode speed, mean | 20 tokens/s | 10 tokens/s |
| grammar mask, per token | 1.4 ms | 1.3 ms |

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
| 135M | confined | 27/30 | 24/30 | 9/30 |
| 135M | unconfined | 8/30 | 8/30 | 2/30 |
| 360M | confined | 28/30 | 23/30 | 22/30 |
| 360M | unconfined | 14/30 | 14/30 | 12/30 |

Every confined failure is a 64-token cutoff: the model kept repeating a key
(`span0..span7=main.rs`, `symbol=..:symbol=..`) and ran out of budget before
`]`. The byte FSM admits repeated fixed keys (only `lint` rejects them), so
confinement cannot stop that loop today. The 135M model's intent errors are
mostly `GREP` for everything; the 360M model follows the examples far better.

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

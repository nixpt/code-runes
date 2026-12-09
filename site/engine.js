// The demo engine: rune-grammar (wasm) + SmolLM2 (transformers.js, ONNX
// Runtime Web on the CPU). Used by the page (app.js) and by the headless
// test (test/headless.mjs), so both measure the same code.
//
// Confinement: before each sampled token, rune-grammar walks the model's
// token byte table (a trie) from the current FSM state and returns the set
// of tokens it admits; every other logit is set to -Infinity. End of
// sequence is admitted only when the stream is a complete rune. The mask,
// the validator and the prompt's spec text all come from the same Rust
// spec table.

import {
  AutoModelForCausalLM,
  AutoTokenizer,
  DynamicCache,
  LogitsProcessor,
  LogitsProcessorList,
  env,
} from "./vendor/transformers.min.js";

const here = (p) => new URL(p, import.meta.url).href;

env.allowLocalModels = false;
env.useBrowserCache = true;
env.backends.onnx.wasm.wasmPaths = {
  mjs: here("./vendor/ort-wasm-simd-threaded.asyncify.mjs"),
  wasm: here("./vendor/ort-wasm-simd-threaded.asyncify.wasm"),
};

export const MODELS = {
  "SmolLM2-135M-Instruct": "HuggingFaceTB/SmolLM2-135M-Instruct",
  "SmolLM2-360M-Instruct": "HuggingFaceTB/SmolLM2-360M-Instruct",
};

// Grammar ids as in crates/rune-grammar-wasm: 0 core, 1 code, 2 both.
export const GRAMMAR_CODE = 1;

// ------------------------------------------------------------ rune-grammar

export class Runes {
  static async load(url = here("./pkg/rune_grammar_wasm.wasm")) {
    const { instance } = await WebAssembly.instantiateStreaming(fetch(url), {});
    return new Runes(instance.exports);
  }

  constructor(x) {
    this.x = x;
    this.enc = new TextEncoder();
    this.dec = new TextDecoder();
    this.maskPtr = 0;
    this.maskLen = 0;
  }

  mem() {
    return new Uint8Array(this.x.memory.buffer);
  }

  withBytes(bytes, f) {
    const p = this.x.cr_alloc(bytes.length);
    this.mem().set(bytes, p);
    try {
      return f(p, bytes.length);
    } finally {
      this.x.cr_free(p, bytes.length);
    }
  }

  readOut(len) {
    const p = this.x.cr_out_ptr();
    return JSON.parse(this.dec.decode(this.mem().slice(p, p + len)));
  }

  setGrammar(id) {
    this.x.cr_set_grammar(id);
  }

  spec() {
    return this.readOut(this.x.cr_spec());
  }

  check(text) {
    return this.withBytes(this.enc.encode(text), (p, n) => this.readOut(this.x.cr_check(p, n)));
  }

  // tokens: array of Uint8Array (empty for special tokens).
  loadVocab(tokens) {
    let size = 0;
    for (const t of tokens) size += 6 + t.length;
    const buf = new Uint8Array(size);
    const dv = new DataView(buf.buffer);
    let o = 0;
    tokens.forEach((t, id) => {
      dv.setUint32(o, id, true);
      dv.setUint16(o + 4, t.length, true);
      buf.set(t, o + 6);
      o += 6 + t.length;
    });
    const n = this.withBytes(buf, (p, len) => this.x.cr_load_vocab(p, len));
    if (n === 0) throw new Error("rune-grammar rejected the vocab table");
    return n;
  }

  begin(maxLines) {
    this.x.cr_begin(maxLines);
  }

  // Returns [Uint8Array view of the mask, allowed count]. The view is only
  // valid until the next wasm call that may grow memory.
  mask(vocabLen) {
    if (this.maskLen !== vocabLen) {
      if (this.maskPtr) this.x.cr_free(this.maskPtr, this.maskLen);
      this.maskPtr = this.x.cr_alloc(vocabLen);
      this.maskLen = vocabLen;
    }
    const n = this.x.cr_mask(this.maskPtr, vocabLen);
    return [new Uint8Array(this.x.memory.buffer, this.maskPtr, vocabLen), n];
  }

  canEnd() {
    return this.x.cr_can_end() === 1;
  }

  advance(id) {
    return this.x.cr_advance(id) === 1;
  }
}

// ------------------------------------------------- token byte table (BPE)

// GPT-2 byte-level BPE writes each byte as one printable code point.
function unicodeToByte() {
  const bs = [];
  for (let i = 33; i <= 126; i++) bs.push(i);
  for (let i = 161; i <= 172; i++) bs.push(i);
  for (let i = 174; i <= 255; i++) bs.push(i);
  const cs = bs.slice();
  let n = 0;
  for (let b = 0; b < 256; b++) {
    if (!bs.includes(b)) {
      bs.push(b);
      cs.push(256 + n);
      n++;
    }
  }
  const m = new Map();
  bs.forEach((b, i) => m.set(String.fromCodePoint(cs[i]), b));
  return m;
}

export function tokenByteTable(tokenizer) {
  const vocab = tokenizer.get_vocab();
  const special = new Set(tokenizer.all_special_ids);
  const u2b = unicodeToByte();
  let size = 0;
  for (const id of vocab.values()) size = Math.max(size, id + 1);
  const table = new Array(size).fill(null).map(() => new Uint8Array(0));
  for (const [tok, id] of vocab) {
    if (special.has(id)) continue;
    const bytes = [];
    let ok = true;
    for (const ch of tok) {
      const b = u2b.get(ch);
      if (b === undefined) {
        ok = false;
        break;
      }
      bytes.push(b);
    }
    if (ok) table[id] = Uint8Array.from(bytes);
  }
  return table;
}

// ----------------------------------------------------------------- prompt

function kindText(k) {
  if (k.kind === "enum") return "=" + k.values.join("|");
  if (k.kind === "int_range") return `=${k.min}..${k.max}`;
  if (k.kind === "bool") return "=true|false";
  return "";
}

// The system prompt's grammar section, generated from the spec table.
export function specText(spec) {
  const lines = [];
  for (const p of spec.packs) {
    for (const i of p.intents) {
      const keys = i.fields.map((f) =>
        f.field === "one"
          ? (f.required ? "" : "?") + f.name + kindText(f.kind)
          : f.stem + "0.." + kindText(f.kind),
      );
      lines.push(`[${i.name}:${keys.join(":")}]  ${i.doc}`);
    }
  }
  return lines.join("\n");
}

const SHOTS = [
  ["Where is the struct Config defined?", "[DEF:symbol=Config:kind=struct]"],
  ["Find uses of load_config, at most 10.", "[REFS:symbol=load_config:max=10]"],
  ["Search Python files for FIXME.", "[GREP:pattern=FIXME:glob=*.py]"],
  ["Read lines 5-30 of app/main.py and the setup.cfg file.", "[READ:span0=app/main.py#5-30:span1=setup.cfg]"],
  ["List files in lib, one level deep.", "[LIST:scope=lib:depth=1]"],
  ["Outline app/models.py.", "[OUTLINE:path0=app/models.py]"],
  ["Insert code at line 12 of app/views.py.", "[EDIT:span=app/views.py#12-12:action=insert]"],
  ["Run make check.", "[TEST:runner=make:target0=check]"],
];

export function buildMessages(spec, request) {
  const system =
    "You turn a coding request into code-runes: one rune per line, nothing else.\n" +
    "A rune is [INTENT:key=value:key=value]. Values have no spaces; write %20 for a space.\n" +
    "? marks an optional key; a|b lists the allowed values.\n" +
    specText(spec);
  const msgs = [{ role: "system", content: system }];
  for (const [u, a] of SHOTS) {
    msgs.push({ role: "user", content: u }, { role: "assistant", content: a });
  }
  msgs.push({ role: "user", content: request });
  return msgs;
}

// ------------------------------------------------------------------ model

export class Demo {
  static async load({ model = "SmolLM2-360M-Instruct", dtype = "q8", progress } = {}) {
    const t0 = performance.now();
    const runes = await Runes.load();
    runes.setGrammar(GRAMMAR_CODE);
    const spec = runes.spec();
    const id = MODELS[model] ?? model;
    const bytes = new Map();
    const cb = (p) => {
      if (p.status === "progress" && p.file) bytes.set(p.file, p.total ?? p.loaded ?? 0);
      if (p.status === "done" && p.file && !bytes.has(p.file)) bytes.set(p.file, 0);
      progress?.(p);
    };
    const tokenizer = await AutoTokenizer.from_pretrained(id, { progress_callback: cb });
    const model_ = await AutoModelForCausalLM.from_pretrained(id, {
      dtype,
      device: "wasm",
      progress_callback: cb,
    });
    const t1 = performance.now();
    const table = tokenByteTable(tokenizer);
    const vocabSize = runes.loadVocab(table);
    const t2 = performance.now();
    const demo = new Demo({
      runes,
      spec,
      tokenizer,
      model: model_,
      modelName: model,
      dtype,
      vocabSize,
      stats: {
        load_ms: Math.round(t1 - t0),
        vocab_table_ms: Math.round(t2 - t1),
        files: Object.fromEntries(bytes),
        download_bytes: [...bytes.values()].reduce((a, b) => a + b, 0),
      },
    });
    await demo.warmPrefix();
    demo.stats.prefix_ms = Math.round(performance.now() - t2);
    return demo;
  }

  // The system prompt and examples are the same for every request: run
  // them through the model once and reuse their key/value cache, so each
  // request only pays for its own few tokens before the first output.
  async warmPrefix() {
    const msgs = buildMessages(this.spec, "").slice(0, -1);
    const prefix = this.tokenizer.apply_chat_template(msgs, {
      add_generation_prompt: false,
      return_dict: true,
    });
    const out = await this.model.generate({
      ...prefix,
      max_new_tokens: 1,
      do_sample: false,
      return_dict_in_generate: true,
    });
    this.prefixIds = prefix.input_ids.tolist()[0].map(Number);
    this.prefixCache = { ...out.past_key_values };
    this.stats.prefix_tokens = this.prefixIds.length;
  }

  cacheFor(inputIds) {
    if (!this.prefixCache) return null;
    const ids = inputIds.tolist()[0];
    if (ids.length <= this.prefixIds.length) return null;
    for (let i = 0; i < this.prefixIds.length; i++) if (Number(ids[i]) !== this.prefixIds[i]) return null;
    // A fresh cache object each time: generation updates it in place.
    return new DynamicCache({ ...this.prefixCache });
  }

  constructor(o) {
    Object.assign(this, o);
    const eos = o.tokenizer.eos_token_id;
    this.eos = Array.isArray(eos) ? eos : [eos];
  }

  // Generate a rune stream for `request`. onToken(text) is called with the
  // decoded text so far after each token.
  async generate(request, { confined = true, maxLines = 3, maxNewTokens = 64, prefixCache = true, onToken } = {}) {
    const msgs = buildMessages(this.spec, request);
    const inputs = this.tokenizer.apply_chat_template(msgs, {
      add_generation_prompt: true,
      return_dict: true,
    });
    const promptLen = inputs.input_ids.dims.at(-1);
    const runes = this.runes;
    const eos = this.eos;
    let maskMs = 0;
    let steps = 0;
    let fed = 0;
    let rejected = false;

    class RuneMask extends LogitsProcessor {
      _call(input_ids, logits) {
        const t = performance.now();
        const ids = input_ids[0];
        // Feed the tokens sampled since the last call.
        while (promptLen + fed < ids.length) {
          if (!runes.advance(Number(ids[promptLen + fed]))) rejected = true;
          fed++;
        }
        const row = logits[0].data;
        const [mask] = runes.mask(row.length);
        // Special tokens (EOS included) are never in the mask; EosAware
        // restores EOS when the stream may end.
        for (let i = 0; i < row.length; i++) if (mask[i] === 0) row[i] = -Infinity;
        maskMs += performance.now() - t;
        steps++;
        return logits;
      }
    }

    const tokens = [];
    let firstMs = null;
    const t0 = performance.now();
    const streamer = {
      put: (ids) => {
        // The first put is the prompt.
        if (!streamer.started) {
          streamer.started = true;
          return;
        }
        if (firstMs === null) firstMs = performance.now() - t0;
        for (const row of ids) tokens.push(Number(row[0]));
        onToken?.(this.decode(tokens));
      },
      end: () => {},
      started: false,
    };

    let processors = null;
    if (confined) {
      runes.begin(maxLines);
      processors = new LogitsProcessorList();
      processors.push(new EosAware(new RuneMask(), runes, eos));
    }
    const cache = prefixCache ? this.cacheFor(inputs.input_ids) : null;
    await this.model.generate({
      ...inputs,
      ...(cache ? { past_key_values: cache } : {}),
      max_new_tokens: maxNewTokens,
      do_sample: false,
      logits_processor: processors,
      streamer,
    });
    const totalMs = performance.now() - t0;
    if (tokens.length && eos.includes(tokens.at(-1))) tokens.pop();
    const text = this.decode(tokens).trim();
    const check = runes.check(text);
    const n = tokens.length;
    return {
      request,
      confined,
      text,
      check,
      tokens: n,
      prompt_tokens: promptLen,
      cached_prefix_tokens: cache ? this.prefixIds.length : 0,
      first_token_ms: Math.round(firstMs ?? totalMs),
      total_ms: Math.round(totalMs),
      // Decode speed after the first token (prefill excluded).
      tokens_per_s: n > 1 ? +((n - 1) / ((totalMs - (firstMs ?? 0)) / 1000)).toFixed(2) : null,
      mask_ms_per_token: steps ? +(maskMs / steps).toFixed(2) : null,
      grammar_rejected: rejected,
    };
  }

  decode(ids) {
    return this.tokenizer.decode(ids, { skip_special_tokens: true });
  }
}

// Wraps the mask so EOS is admitted exactly when the stream may end: the
// mask itself never offers special tokens, so restore EOS's raw logit.
class EosAware extends LogitsProcessor {
  constructor(inner, runes, eos) {
    super();
    this.inner = inner;
    this.runes = runes;
    this.eos = eos;
  }

  _call(input_ids, logits) {
    const row = logits[0].data;
    const saved = this.eos.map((e) => row[e]);
    this.inner._call(input_ids, logits);
    if (this.runes.canEnd()) this.eos.forEach((e, k) => (row[e] = saved[k]));
    return logits;
  }
}

// ------------------------------------------------------------------ bench

// Parse docs/demo-prompts.txt: `INTENT<TAB>request`, # comments.
export function parsePrompts(text) {
  return text
    .split("\n")
    .filter((l) => l.trim() && !l.startsWith("#"))
    .map((l) => {
      const [expect, ...rest] = l.split("\t");
      return { expect: expect.trim(), request: rest.join("\t").trim() };
    });
}

// Run every prompt with and without confinement. onRow(row) after each.
export async function runBench(demo, prompts, { maxLines = 3, maxNewTokens = 64, onRow } = {}) {
  const rows = [];
  for (const arm of [true, false]) {
    for (const p of prompts) {
      const r = await demo.generate(p.request, { confined: arm, maxLines, maxNewTokens });
      const row = {
        ...r,
        expect: p.expect,
        valid: r.check.valid,
        lint_clean: r.check.lint_clean,
        intent_match: r.check.valid && r.check.intents[0] === p.expect,
        first_intent: r.check.intents[0] ?? null,
      };
      rows.push(row);
      onRow?.(row);
    }
  }
  const sum = (arm, k) => rows.filter((r) => r.confined === arm && r[k]).length;
  const avg = (arm, k) => {
    const v = rows.filter((r) => r.confined === arm && r[k] != null).map((r) => r[k]);
    return v.length ? +(v.reduce((a, b) => a + b, 0) / v.length).toFixed(2) : null;
  };
  const summary = {};
  for (const [name, arm] of [["confined", true], ["unconfined", false]]) {
    summary[name] = {
      n: prompts.length,
      valid: sum(arm, "valid"),
      lint_clean: sum(arm, "lint_clean"),
      intent_match: sum(arm, "intent_match"),
      mean_first_token_ms: avg(arm, "first_token_ms"),
      mean_tokens_per_s: avg(arm, "tokens_per_s"),
      mean_tokens: avg(arm, "tokens"),
      mean_mask_ms_per_token: avg(arm, "mask_ms_per_token"),
    };
  }
  return { summary, rows };
}

// Task JSONL: one task per line in, one JSON report per line out.
//
// A task asks the page's model for a rune stream and says, mechanically,
// when the stream is good enough (`done_when`). The report says what the
// model wrote, whether the grammar accepts it and whether `done_when`
// passed. Nothing is ever executed: this is generation only.
//
// Used by the page's Tasks panel (app.js) and by run-tasks.mjs (headless),
// so both doors run the same code.
//
// Task:
//   {"id":"t1","task":"find where MAX_PARAMS is defined and used",
//    "done_when":{"type":"runes","valid":true,"intents":["DEF","REFS"]},
//    "budget":{"max_tokens":64,"max_runes":3},"model":"360M"}
//
// - task: the request in words, or a rune itself (a WORK rune); either way
//   it goes to the model unchanged.
// - done_when (required): type "runes" with any of
//     valid: bool       the stream parses in the code pack (or must not)
//     lint_clean: bool  the stream is also canonical (or must not be)
//     intents: [..]     these intents appear in the stream in this order;
//                       other runes may come before, between or after
//   At least one check. Nothing free-form.
// - budget (optional): max_tokens 1..256 (default 64), max_runes 1..6
//   (default 3).
// - model (optional): "135M", "360M" or a full SmolLM2 name; the runner's
//   default otherwise.
// - id (optional): echoed back; defaults to the line number.

export const MODEL_ALIASES = {
  "135M": "SmolLM2-135M-Instruct",
  "360M": "SmolLM2-360M-Instruct",
};

const TASK_KEYS = new Set(["id", "task", "done_when", "budget", "model"]);
const DONE_KEYS = new Set(["type", "valid", "lint_clean", "intents"]);
const BUDGET_KEYS = new Set(["max_tokens", "max_runes"]);
export const LIMITS = { max_tokens: [1, 256, 64], max_runes: [1, 6, 3] };

function intake(line, lineNo, defaultModel) {
  let t;
  try {
    t = JSON.parse(line);
  } catch (e) {
    throw new Error(`line ${lineNo}: not JSON (${e.message})`);
  }
  if (t === null || typeof t !== "object" || Array.isArray(t)) throw new Error(`line ${lineNo}: a task is a JSON object`);
  const id = t.id === undefined ? String(lineNo) : t.id;
  const fail = (m) => {
    const e = new Error(m);
    e.id = id;
    e.task = typeof t.task === "string" ? t.task : null;
    return e;
  };
  for (const k of Object.keys(t)) if (!TASK_KEYS.has(k)) throw fail(`unknown task key ${JSON.stringify(k)}`);
  if (typeof id !== "string" && typeof id !== "number") throw fail("id must be a string or a number");
  if (typeof t.task !== "string" || !t.task.trim()) throw fail("task must be a non-empty string");
  const d = t.done_when;
  if (d === null || typeof d !== "object" || Array.isArray(d)) throw fail("done_when is required (an object)");
  for (const k of Object.keys(d)) if (!DONE_KEYS.has(k)) throw fail(`unknown done_when key ${JSON.stringify(k)}`);
  if (d.type !== "runes") throw fail('done_when.type must be "runes"');
  for (const k of ["valid", "lint_clean"]) {
    if (d[k] !== undefined && typeof d[k] !== "boolean") throw fail(`done_when.${k} must be true or false`);
  }
  if (d.intents !== undefined) {
    if (!Array.isArray(d.intents) || !d.intents.length || !d.intents.every((x) => typeof x === "string" && /^[A-Z]+$/.test(x))) {
      throw fail("done_when.intents must be a non-empty list of intent names");
    }
  }
  if (d.valid === undefined && d.lint_clean === undefined && d.intents === undefined) {
    throw fail("done_when needs at least one of valid, lint_clean, intents");
  }
  const b = t.budget ?? {};
  if (b === null || typeof b !== "object" || Array.isArray(b)) throw fail("budget must be an object");
  for (const k of Object.keys(b)) if (!BUDGET_KEYS.has(k)) throw fail(`unknown budget key ${JSON.stringify(k)}`);
  const budget = {};
  for (const [k, [lo, hi, def]] of Object.entries(LIMITS)) {
    const v = b[k] ?? def;
    if (!Number.isInteger(v) || v < lo || v > hi) throw fail(`budget.${k} must be an integer in ${lo}..${hi}`);
    budget[k] = v;
  }
  if (t.model !== undefined && typeof t.model !== "string") throw fail("model must be a string");
  const model = MODEL_ALIASES[t.model] ?? t.model ?? defaultModel;
  if (!Object.values(MODEL_ALIASES).includes(model)) {
    throw fail(`model must be one of ${Object.keys(MODEL_ALIASES).join(", ")}`);
  }
  return { id, task: t.task, done_when: d, budget, model };
}

// Are `want` intents a subsequence of `have`?
function inOrder(want, have) {
  let i = 0;
  for (const h of have) if (i < want.length && h === want[i]) i++;
  return i === want.length;
}

export function judge(done, check) {
  const failed = [];
  if (done.valid !== undefined && check.valid !== done.valid) failed.push(`valid: want ${done.valid}, got ${check.valid}`);
  if (done.lint_clean !== undefined && check.lint_clean !== done.lint_clean) {
    failed.push(`lint_clean: want ${done.lint_clean}, got ${check.lint_clean}`);
  }
  if (done.intents !== undefined && !inOrder(done.intents, check.intents)) {
    failed.push(`intents: want ${done.intents.join(", ")} in order, got ${check.intents.join(", ") || "none"}`);
  }
  return { passed: failed.length === 0, failed };
}

function unescape(v) {
  try {
    return decodeURIComponent(v);
  } catch {
    return v;
  }
}

// The stream in plain words, one line, from the spec's intent docs.
export function describe(spec, text, check) {
  const docs = new Map();
  for (const p of spec.packs) for (const i of p.intents) docs.set(i.name, i.doc);
  const parts = [];
  check.lines.forEach((l) => {
    if (!l.ok) {
      parts.push(`line ${l.line} is not a rune`);
      return;
    }
    const inner = l.text.trim().replace(/^\[|\]$/g, "");
    const [name, ...params] = inner.split(":");
    const args = params.map((p) => {
      const [k, v] = p.split(/=(.*)/s);
      return `${k} ${unescape(v ?? "")}`;
    });
    const doc = (docs.get(name) ?? name).replace(/^./, (c) => c.toLowerCase());
    parts.push(args.length ? `${doc}: ${args.join(", ")}` : doc);
  });
  if (!parts.length) return text ? "no runes, only text" : "nothing written";
  const s = parts.join("; then ");
  return s.charAt(0).toUpperCase() + s.slice(1) + ".";
}

function doubtsFor(r, task, budget) {
  const d = [];
  if (r.text === task.trim()) d.push("the model wrote the task back unchanged");
  if (!r.check.valid && r.tokens >= budget.max_tokens) {
    d.push(`stopped at the ${budget.max_tokens}-token budget before the stream was complete`);
  }
  for (const l of r.check.lines) {
    if (!l.ok) d.push(`line ${l.line}: ${l.error}`);
    for (const m of l.lints) d.push(`line ${l.line}: ${m}`);
  }
  if (r.grammar_rejected) d.push("the model produced a token the grammar refused");
  d.push("paths, symbols and patterns are the model's guesses; nothing was looked up or run");
  return d;
}

// Runs tasks with one model loaded at a time. `loadModel(name)` returns a
// loaded engine Demo; the runner keeps it while the next task wants the
// same model.
export class TaskRunner {
  constructor({ loadModel, defaultModel = MODEL_ALIASES["360M"] }) {
    this.loadModel = loadModel;
    this.defaultModel = MODEL_ALIASES[defaultModel] ?? defaultModel;
    this.demo = null;
  }

  // One task line -> one report object. Never throws.
  async run(line, lineNo) {
    let t;
    try {
      t = intake(line, lineNo, this.defaultModel);
    } catch (e) {
      return {
        ok: false,
        id: e.id ?? String(lineNo),
        task: e.task ?? null,
        blocked: e.message,
        done_when: { passed: false, failed: ["task refused at intake"] },
      };
    }
    try {
      if (!this.demo || this.demo.modelName !== t.model) {
        this.demo = null;
        this.demo = await this.loadModel(t.model);
      }
      const r = await this.demo.generate(t.task, {
        confined: true,
        maxLines: t.budget.max_runes,
        maxNewTokens: t.budget.max_tokens,
      });
      const verdict = judge(t.done_when, r.check);
      return {
        ok: verdict.passed,
        id: t.id,
        task: t.task,
        runes: r.text,
        valid: r.check.valid,
        lint_clean: r.check.lint_clean,
        done_when: verdict,
        summary: describe(this.demo.spec, r.text, r.check),
        doubts: doubtsFor(r, t.task, t.budget),
        usage: {
          tokens: r.tokens,
          first_token_ms: r.first_token_ms,
          ms: r.total_ms,
          model: t.model,
        },
      };
    } catch (e) {
      return {
        ok: false,
        id: t.id,
        task: t.task,
        blocked: `generation failed: ${e.message}`,
        done_when: { passed: false, failed: ["no stream was generated"] },
      };
    }
  }

  // Every non-blank line of a JSONL text, in order. onReport(report) after each.
  async runAll(text, onReport) {
    const out = [];
    const lines = text.split("\n");
    for (let i = 0; i < lines.length; i++) {
      if (!lines[i].trim()) continue;
      const rep = await this.run(lines[i], i + 1);
      out.push(rep);
      onReport?.(rep);
    }
    return out;
  }
}

// The playground: rune-grammar (wasm, 121 KB) checks what you type, as you
// type. No model is loaded for this part of the page. The rune reference
// table below it is rendered from the same spec table the checker uses.

import { Runes, GRAMMAR_CODE } from "./engine.js";

const $ = (id) => document.getElementById(id);
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

const SAMPLES = {
  "Find a definition": "[DEF:symbol=parse_line:kind=fn]",
  "Three lookups at once":
    "[DEF:symbol=parse_line:kind=fn]\n[REFS:symbol=MAX_PARAMS:scope=crates:max=20]\n[READ:span0=crates/rune-grammar/src/spec.rs#1-20:span1=Cargo.toml]",
  "Search with a space": "[GREP:pattern=fn%20transition:glob=*.rs]",
  "Hand off work": "[WORK:ticket=CR-12:repo=code-runes:done_when=tests_green:file0=src/fsm.rs]",
  "Report back": "[REPORT:ticket=CR-12:commit=3f2a9c1:tests=41_passed:gate=green:file0=src/fsm.rs]",
  "Broken: repeated key": "[DEF:symbol=a:symbol=b]",
  "Broken: unknown value": "[TEST:runner=gradle:target0=check]",
  "Broken: a sentence": "[GREP:pattern=where is the parser]",
};

function kindText(k) {
  if (k.kind === "enum") return k.values.join(" | ");
  if (k.kind === "int_range") return `${k.min}..${k.max}`;
  if (k.kind === "bool") return "true | false";
  if (k.kind === "span") return "path or path#START-END";
  if (k.kind === "path") return "relative path";
  return "token";
}

function fieldKey(f) {
  return f.field === "one" ? f.name : `${f.stem}0, ${f.stem}1, ...`;
}

function renderSpec(spec) {
  const rows = [];
  for (const p of spec.packs) {
    for (const i of p.intents) {
      const fields = i.fields
        .map((f) => {
          const opt = f.field === "one" && !f.required;
          return `<span class="field${opt ? " opt" : ""}" title="${esc(kindText(f.kind))}">` +
            `${esc(fieldKey(f))}<small>${esc(kindText(f.kind))}</small></span>`;
        })
        .join("");
      rows.push(
        `<tr><td><button class="intent" data-intent="${esc(i.name)}">${esc(i.name)}</button></td>` +
        `<td class="role role-${esc(i.role)}">${esc(i.role)}</td><td>${esc(i.doc)}</td><td>${fields}</td></tr>`,
      );
    }
  }
  $("spec-table").innerHTML =
    "<tr><th>rune</th><th>role</th><th>what it does</th><th>fields (dimmed = optional)</th></tr>" + rows.join("");
}

// A starting line for an intent: its required fields with a placeholder.
function template(spec, name) {
  for (const p of spec.packs) {
    const i = p.intents.find((x) => x.name === name);
    if (!i) continue;
    const parts = [];
    for (const f of i.fields) {
      const v = f.kind.kind === "enum" ? f.kind.values[0]
        : f.kind.kind === "int_range" ? String(f.kind.min)
        : f.kind.kind === "bool" ? "false"
        : f.kind.kind === "span" ? "src/main.rs#1-20"
        : f.kind.kind === "path" ? "src"
        : "x";
      if (f.field === "one" && f.required) parts.push(`${f.name}=${v}`);
      if (f.field === "list" && (f.min ?? 0) > 0) parts.push(`${f.stem}0=${v}`);
    }
    return `[${name}${parts.map((p) => ":" + p).join("")}]`;
  }
  return `[${name}]`;
}

function show(runes) {
  const text = $("pg-input").value;
  const v = runes.check(text);
  const verdict = $("pg-verdict");
  if (!text.trim()) {
    verdict.className = "verdict";
    verdict.textContent = "Type a rune, or pick an example.";
    $("pg-lines").innerHTML = "";
    return;
  }
  verdict.className = "verdict " + (v.lint_clean ? "ok" : v.valid ? "warn" : "bad");
  verdict.textContent = v.lint_clean
    ? `Valid and canonical: ${v.intents.join(" → ")}`
    : v.valid
      ? "Grammatical, with lint notes (see below)"
      : "Not a valid rune stream";
  $("pg-lines").innerHTML = v.lines
    .map((l) => {
      const cls = !l.ok ? "bad" : l.lints.length ? "warn" : "ok";
      const note = l.ok ? (l.lints.length ? l.lints.join("; ") : "ok") : l.error;
      return `<tr><td class="${cls}">${l.line}</td><td><code>${esc(l.text)}</code></td><td class="${cls}">${esc(note)}</td></tr>`;
    })
    .join("");
}

export async function startPlayground() {
  let runes;
  try {
    runes = await Runes.load();
  } catch (e) {
    $("pg-verdict").textContent = "Could not load the rune-grammar module: " + e.message;
    return;
  }
  runes.setGrammar(GRAMMAR_CODE);
  const spec = runes.spec();
  renderSpec(spec);

  const ex = $("pg-examples");
  for (const [label, text] of Object.entries(SAMPLES)) {
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = label;
    if (label.startsWith("Broken")) b.className = "broken";
    b.addEventListener("click", () => {
      $("pg-input").value = text;
      show(runes);
    });
    ex.append(b);
  }
  $("spec-table").addEventListener("click", (e) => {
    const name = e.target.closest("button.intent")?.dataset.intent;
    if (!name) return;
    const box = $("pg-input");
    const cur = box.value.replace(/\s+$/, "");
    box.value = (cur ? cur + "\n" : "") + template(spec, name);
    show(runes);
    box.scrollIntoView({ behavior: "smooth", block: "center" });
    box.focus();
  });
  $("pg-input").addEventListener("input", () => show(runes));
  $("pg-input").value = SAMPLES["Three lookups at once"];
  show(runes);
}

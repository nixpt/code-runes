import { Demo, parsePrompts, runBench } from "./engine.js";

const $ = (id) => document.getElementById(id);
let demo = null;
let prompts = [];
let busy = false;

if ("serviceWorker" in navigator && location.protocol !== "file:") {
  navigator.serviceWorker.register("sw.js").catch(() => {});
}

const esc = (s) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
const mb = (b) => (b / 1e6).toFixed(1) + " MB";

function setBusy(on) {
  busy = on;
  $("run").disabled = on || !demo;
  $("bench").disabled = on || !demo;
  $("load").disabled = on;
}

async function load() {
  setBusy(true);
  const bar = $("progress");
  bar.hidden = false;
  const files = new Map();
  try {
    demo = await Demo.load({
      model: document.querySelector('input[name="model"]:checked').value,
      progress: (p) => {
        if (p.status === "progress" && p.total) {
          files.set(p.file, [p.loaded, p.total]);
          let l = 0, t = 0;
          for (const [a, b] of files.values()) { l += a; t += b; }
          bar.value = (100 * l) / t;
          $("status").textContent = `Downloading ${p.file}: ${mb(l)} of ${mb(t)}`;
        } else if (p.status === "initiate") {
          $("status").textContent = `Fetching ${p.file}...`;
        }
      },
    });
    const s = demo.stats;
    $("status").textContent =
      `${demo.modelName} (${demo.dtype}) ready in ${((s.load_ms + s.prefix_ms) / 1000).toFixed(1)} s` +
      (s.download_bytes ? `, ${mb(s.download_bytes)} of model files` : " (from cache)") +
      `. Vocabulary: ${demo.vocabSize} tokens.`;
  } catch (e) {
    $("status").textContent = "Could not load the model: " + e.message;
    demo = null;
  } finally {
    bar.hidden = true;
    setBusy(false);
  }
}

function showResult(r) {
  $("output").textContent = r.text || "(empty)";
  const v = r.check;
  const verdict = $("verdict");
  verdict.className = "verdict " + (v.valid ? "ok" : "bad");
  verdict.textContent = v.valid
    ? `Valid rune stream (${v.intents.join(", ")})${v.lint_clean ? ", canonical" : ", grammatical with lint notes"}`
    : "Not a valid rune stream";
  const gl = $("glyph-line");
  gl.hidden = !$("glyphs").checked || !v.valid;
  gl.textContent = v.glyph;
  $("lines").innerHTML = v.lines
    .map((l) => `<tr><td class="${l.ok ? "ok" : "bad"}">${l.ok ? "ok" : "error"}</td>` +
      `<td><code>${esc(l.text)}</code></td><td>${esc(l.ok ? l.lints.join("; ") : l.error)}</td></tr>`)
    .join("");
  $("timing").textContent =
    `${r.tokens} tokens; first token ${r.first_token_ms} ms (prompt ${r.prompt_tokens} tokens); ` +
    `${r.tokens_per_s ?? "n/a"} tokens/s after that` +
    (r.confined ? `; grammar mask ${r.mask_ms_per_token} ms per token` : "");
}

async function run() {
  if (!demo || busy) return;
  setBusy(true);
  $("verdict").textContent = "";
  $("lines").innerHTML = "";
  try {
    const r = await demo.generate($("request").value, {
      confined: $("confined").checked,
      maxLines: Number($("max-lines").value) || 3,
      onToken: (t) => ($("output").textContent = t),
    });
    showResult(r);
  } catch (e) {
    $("output").textContent = "Error: " + e.message;
  } finally {
    setBusy(false);
  }
}

async function bench() {
  if (!demo || busy) return;
  setBusy(true);
  const t = $("bench-table");
  t.innerHTML = "<tr><th>arm</th><th>expect</th><th>request</th><th>output</th><th>valid</th><th>intent</th></tr>";
  try {
    const res = await runBench(demo, prompts, {
      onRow: (r) => {
        t.insertAdjacentHTML("beforeend",
          `<tr><td>${r.confined ? "confined" : "free"}</td><td>${r.expect}</td><td>${esc(r.request)}</td>` +
          `<td><code>${esc(r.text)}</code></td><td class="${r.valid ? "ok" : "bad"}">${r.valid ? "yes" : "no"}</td>` +
          `<td class="${r.intent_match ? "ok" : "bad"}">${r.intent_match ? "yes" : "no"}</td></tr>`);
      },
    });
    const s = res.summary;
    t.insertAdjacentHTML("afterbegin",
      `<tr><th colspan="6">confined: ${s.confined.valid}/30 valid, ${s.confined.intent_match}/30 intent; ` +
      `unconfined: ${s.unconfined.valid}/30 valid, ${s.unconfined.intent_match}/30 intent</th></tr>`);
  } finally {
    setBusy(false);
  }
}

$("load").addEventListener("click", load);
$("run").addEventListener("click", run);
$("bench").addEventListener("click", bench);
$("request").addEventListener("keydown", (e) => e.key === "Enter" && run());

fetch("demo-prompts.txt")
  .then((r) => r.text())
  .then((t) => {
    prompts = parsePrompts(t);
    const ex = $("examples");
    for (const p of prompts.filter((_, i) => i % 4 === 0)) {
      const b = document.createElement("button");
      b.textContent = p.request;
      b.addEventListener("click", () => { $("request").value = p.request; run(); });
      ex.append(b);
    }
  })
  .catch(() => {});

// For the headless test.
window.codeRunes = { Demo, runBench, parsePrompts, get demo() { return demo; } };

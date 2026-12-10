// Rune keyboard: keys and field forms come from the grammar's own spec
// (rune-grammar wasm, grammar 2 = core + code), so they can't drift from
// the engine; every built line is checked by that engine before you copy it.
import { Runes } from "./runes.js";
import { GlyphBook, glyphHtml } from "./glyphs.js";

{
  const STORE = "rune-keyboard-v1";
  const GRAMMAR_CORE_AND_CODE = 2;
  const GESTURES = [
    { g: "👍", name: "yes", doc: "Yes: answers your last question" },
    { g: "👎", name: "no", doc: "No: declines your last question" },
    { g: "🤠", name: "howdy?", doc: "How are you doing? Asks the agent for its status" },
  ];
  const EXAMPLE = [
    { intent: "VERIFY", vals: { claim: "the build is green", evidence: ["cargo test", "96 passed"] } },
    { intent: "EXECUTE", vals: { task: "merge the hook PR", async: "false" } },
  ];

  const $ = (id) => document.getElementById(id);
  const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
  const enc = new TextEncoder();

  let runes = null;
  let spec = null;
  let book = null; // the display and meaning layer over the grammar's glyphs
  const byName = new Map(); // intent name -> { it, pack }
  let tape = []; // rows: { intent, vals } or { gesture }
  let past = [];
  let fmt = "runes";
  let draft = null; // { intent, vals }
  let editing = -1;
  let example = false;

  // ---------------------------------------------------------------- values

  // Core text: printable, no : [ ] (the hook's core_text does the same).
  const cleanText = (v) => v.replace(/[\u0000-\u001f\u007f:[\]]/g, " ").replace(/\s+/g, " ").trim();
  // Code tokens: printable ASCII without space : = [ ] %, the rest %XX (escape_token).
  function escapeToken(v) {
    let out = "";
    for (const b of enc.encode(v.trim())) {
      const ok = b >= 0x21 && b <= 0x7e && b !== 0x3a && b !== 0x3d && b !== 0x5b && b !== 0x5d && b !== 0x25;
      out += ok ? String.fromCharCode(b) : "%" + b.toString(16).toUpperCase().padStart(2, "0");
    }
    return out;
  }
  const encodeValue = (pack, v) => {
    const s = String(v ?? "");
    if (!s.trim()) return "";
    return pack.values.class === "token" ? escapeToken(s) : cleanText(s);
  };

  function line(row) {
    if (row.gesture) return row.gesture;
    const { it, pack } = byName.get(row.intent);
    let s = "[" + row.intent;
    for (const f of it.fields) {
      if (f.field === "one") {
        const v = encodeValue(pack, row.vals[f.name]);
        if (v) s += `:${f.name}=${v}`;
      } else {
        (row.vals[f.stem] || []).map((v) => encodeValue(pack, v)).filter(Boolean)
          .forEach((v, i) => { s += `:${f.stem}${i}=${v}`; });
      }
    }
    return s + "]";
  }
  const glyphOf = (row) => row.gesture || (book ? book.glyphOf(row.intent) : byName.get(row.intent).it.glyph);
  const glyphForm = (row) => row.gesture ? row.gesture : "[" + glyphOf(row) + line(row).slice(1 + row.intent.length);
  const check = (text) => (runes && text.trim() ? runes.check(text) : null);

  // ---------------------------------------------------------------- state

  function save() {
    try { localStorage.setItem(STORE, JSON.stringify({ tape, fmt })); } catch { /* private mode */ }
  }
  function load() {
    try {
      const s = JSON.parse(localStorage.getItem(STORE) || "null");
      if (s && Array.isArray(s.tape)) {
        tape = s.tape.filter((r) => r && (r.gesture || byName.has(r.intent)));
        if (["runes", "glyphs", "line"].includes(s.fmt)) fmt = s.fmt;
        return true;
      }
    } catch { /* ignore */ }
    return false;
  }
  function commit(next) {
    example = false;
    past.push(JSON.stringify(tape));
    if (past.length > 100) past.shift();
    tape = next;
    save();
    renderTape();
  }

  // ---------------------------------------------------------------- render

  function renderKeys() {
    $("k-gesture").innerHTML = GESTURES.map((g) =>
      `<button type="button" class="key gesture" data-gesture="${esc(g.g)}" title="${esc(g.doc)}" aria-label="${esc(g.name + ": " + g.doc)}"><span class="g">${esc(g.g)}</span><span class="n">${esc(g.name)}</span></button>`).join("");
    for (const pack of spec.packs) {
      const host = $("k-" + pack.name);
      if (!host) continue;
      host.innerHTML = pack.intents.map((it) => {
        const e = book ? book.entry(it.name) : { glyph: it.glyph, asset: { type: "emoji" }, meaning: it.doc };
        return `<button type="button" class="key ${pack.name === "code" ? "code" : ""}" data-intent="${esc(it.name)}" aria-pressed="false" title="${esc(it.doc)}" aria-label="${esc(it.name + ": " + it.doc)}">${glyphHtml(e, "g")}<span class="n">${esc(it.name)}</span></button>`;
      }).join("");
    }
  }

  function renderTape() {
    const res = check(tape.filter((r) => !r.gesture).map(line).join("\n"));
    let k = 0;
    const host = $("tape");
    if (!tape.length) {
      host.innerHTML = `<li class="empty" style="display:block;border:0;background:none">Empty. Tap a key to start a rune, or a gesture to answer.</li>`;
    } else if (tape.length === 1 && tape[0].gesture) {
      const g = GESTURES.find((x) => x.g === tape[0].gesture);
      host.innerHTML = `<li style="display:block"><div class="big">${esc(tape[0].gesture)}</div><div class="msg ok" style="text-align:center">${esc(g ? g.doc : "gesture")}</div></li>`;
    } else {
      host.innerHTML = tape.map((r, i) => {
        if (r.gesture) return "";
        const ln = res ? res.lines[k++] : null;
        let msg = `<div class="msg warn">Not checked: the grammar engine isn't loaded.</div>`;
        if (ln && !ln.ok) msg = `<div class="msg bad">${esc(ln.error)}</div>`;
        else if (ln && ln.lints.length) msg = `<div class="msg warn">${esc(ln.lints.join("; "))}</div>`;
        else if (ln) msg = `<div class="msg ok">Checked</div>`;
        const cls = [ln && !ln.ok ? "bad" : "", i === editing ? "editing" : ""].join(" ");
        const ge = book ? book.entry(r.intent) : { glyph: glyphOf(r), asset: { type: "emoji" }, meaning: "" };
        return `<li class="${cls}"><span class="gl" aria-hidden="true">${glyphHtml(ge, "gl")}</span><div><code>${esc(line(r))}</code>${msg}</div><div class="act"><button type="button" class="b sm" data-edit="${i}" aria-label="Edit line ${i + 1}">Edit</button><button type="button" class="b sm" data-del="${i}" aria-label="Delete line ${i + 1}">✕</button></div></li>`;
      }).join("");
    }
    const gestureOnly = tape.length === 1 && tape[0].gesture;
    let text = "";
    if (gestureOnly) text = tape[0].gesture;
    else if (fmt === "runes") text = tape.map(line).join("\n");
    else if (fmt === "glyphs") text = tape.map(glyphForm).join("\n");
    else text = res && res.glyph ? res.glyph : tape.map(glyphOf).join(" → ");
    $("copytext").textContent = text || " ";
    $("sample").hidden = !example;
    for (const b of document.querySelectorAll(".seg button")) b.setAttribute("aria-pressed", String(b.dataset.fmt === fmt));
    $("copy").disabled = !tape.length;
    $("undo").disabled = !past.length;
    $("clear").disabled = !tape.length;
  }

  function hintFor(f) {
    const k = f.kind;
    if (k.kind === "path") return "a path";
    if (k.kind === "span") return "file or file#from-to";
    if (k.kind === "int_range") return `${k.min} to ${k.max}`;
    return "";
  }

  function fieldHtml(f) {
    const name = f.name || f.stem;
    const opt = f.field === "one" && !f.required ? " (optional)" : "";
    const hint = hintFor(f);
    const lab = `${esc(name)}<span class="hint">${opt}${hint ? ", " + esc(hint) : ""}</span>`;
    if (f.field === "list") {
      const items = draft.vals[f.stem];
      const min = f.min || 0;
      const rows = items.map((v, i) =>
        `<div class="item"><input type="text" id="f-${esc(f.stem)}-${i}" data-list="${esc(f.stem)}" data-i="${i}" value="${esc(v)}" autocomplete="off" spellcheck="false" aria-label="${esc(f.stem + " " + (i + 1))}">${items.length > Math.max(min, 1) ? `<button type="button" class="b sm" data-rm="${esc(f.stem)}" data-i="${i}" aria-label="Remove ${esc(f.stem)} ${i + 1}">✕</button>` : ""}</div>`).join("");
      return `<div class="field"><span class="lab">${esc(f.plural || f.stem)}<span class="hint">${min ? `, at least ${min}` : ", list"}${hint ? ", " + esc(hint) : ""}</span></span>${rows}<button type="button" class="b sm" data-addto="${esc(f.stem)}">Add ${esc(f.stem)}</button></div>`;
    }
    if (f.kind.kind === "enum" || f.kind.kind === "bool") {
      const vals = f.kind.kind === "bool" ? ["false", "true"] : f.kind.values;
      const cur = draft.vals[f.name] || "";
      const all = f.required ? vals : ["", ...vals];
      return `<div class="field"><span class="lab">${lab}</span><div class="chips" role="group" aria-label="${esc(name)}">${all.map((v) =>
        `<button type="button" data-chip="${esc(f.name)}" data-v="${esc(v)}" aria-pressed="${v === cur}">${v ? esc(v) : "none"}</button>`).join("")}</div></div>`;
    }
    const type = f.kind.kind === "int_range" ? "number" : "text";
    const mm = type === "number" ? ` min="${f.kind.min}" max="${f.kind.max}" inputmode="numeric"` : "";
    return `<div class="field"><label for="f-${esc(f.name)}">${lab}</label><input type="${type}"${mm} id="f-${esc(f.name)}" data-one="${esc(f.name)}" value="${esc(draft.vals[f.name] || "")}" autocomplete="off" spellcheck="false"></div>`;
  }

  function renderEditor(focusSel) {
    for (const k of document.querySelectorAll(".key[data-intent]")) k.setAttribute("aria-pressed", String(!!draft && k.dataset.intent === draft.intent));
    $("ed-empty").hidden = !!draft;
    $("ed-form").hidden = !draft;
    if (!draft) { $("ed-h").textContent = "Fields"; return; }
    const { it } = byName.get(draft.intent);
    $("ed-h").innerHTML = `${glyphHtml(book ? book.entry(it.name) : null, "g-inline")} ${esc(it.name)}`;
    $("ed-doc").textContent = it.doc + ".";
    $("ed-fields").innerHTML = it.fields.map(fieldHtml).join("");
    $("ed-add").textContent = editing >= 0 ? "Save line" : "Add line";
    renderPreview();
    const el = focusSel ? document.querySelector(focusSel) : $("ed-fields").querySelector("input");
    if (el) el.focus({ preventScroll: true });
  }

  function renderPreview() {
    const ln = line(draft);
    const res = check(ln);
    const l = res && res.lines[0];
    let msg = "";
    if (l && !l.ok) msg = `<div class="msg bad">${esc(l.error)}</div>`;
    else if (l && l.lints.length) msg = `<div class="msg warn">${esc(l.lints.join("; "))}</div>`;
    else if (l) msg = `<div class="msg ok">Checked</div>`;
    $("ed-preview").innerHTML = `<code>${esc(ln)}</code>${msg}`;
    // A line the engine rejects, or one missing a required field, can't be added.
    $("ed-add").disabled = !!l && (!l.ok || l.lints.some((x) => x.includes("required")));
  }

  function startDraft(intent, row, index) {
    const { it } = byName.get(intent);
    const vals = {};
    for (const f of it.fields) {
      if (f.field === "list") {
        const v = row && row.vals[f.stem] ? row.vals[f.stem].slice() : [];
        while (v.length < Math.max(f.min || 0, 1)) v.push("");
        vals[f.stem] = v;
      } else {
        vals[f.name] = row ? row.vals[f.name] || "" : f.kind.kind === "bool" && f.required ? "false" : "";
      }
    }
    draft = { intent, vals };
    editing = index ?? -1;
    renderEditor();
    renderTape();
    if (matchMedia("(max-width: 899px)").matches) $("editor").scrollIntoView({ block: "nearest", behavior: "smooth" });
  }

  function closeDraft() {
    draft = null;
    editing = -1;
    renderEditor();
    renderTape();
  }

  let toastT = 0;
  function toast(s) {
    const t = $("toast");
    t.textContent = s;
    t.classList.add("on");
    clearTimeout(toastT);
    toastT = setTimeout(() => t.classList.remove("on"), 1600);
  }

  // ---------------------------------------------------------------- glyph book

  function saveBook() {
    if (book) book.save();
  }

  // Defaults always come from the grammar; the book only overlays them, so
  // re-rendering the keys after every agreement keeps the two in step.
  function refreshGlyphs() {
    renderKeys();
    for (const k of document.querySelectorAll(".key[data-intent]")) {
      k.setAttribute("aria-pressed", String(!!draft && k.dataset.intent === draft.intent));
    }
    renderTape();
    renderGlyphBook();
  }

  function decodeText() {
    const text = $("gb-decode").value;
    if (!book || !text.trim()) return "";
    return book.decode(text).map((r) => `${r.from}  →  ${r.to ?? "? no meaning in this book"}`).join("\n");
  }

  function renderGlyphBook() {
    if (!book) return;
    const sel = $("gb-intent");
    const cur = sel.value;
    sel.innerHTML = [...byName.keys()].map((n) => `<option value="${esc(n)}">${esc(n)}</option>`).join("");
    if (cur && byName.has(cur)) sel.value = cur;
    const e = book.entry(sel.value);
    if (e) {
      $("gb-glyph").value = e.glyph;
      $("gb-type").value = e.asset.type;
      $("gb-src").value = e.asset.src || "";
    }
    $("gb-custom").innerHTML = book.custom.length
      ? book.custom.map((c) => `<li><span class="gl" aria-hidden="true">${esc(c.glyph)}</span><div><code>${esc(c.meaning)}</code>${c.rune ? `<div class="msg ok">${esc(c.rune)}</div>` : ""}</div><div class="act"><button type="button" class="b sm" data-cid="${esc(c.id)}" aria-label="Forget ${esc(c.glyph)}">✕</button></div></li>`).join("")
      : `<li class="empty">No agreed patterns yet. An emoji sequence can mean whatever you both decide.</li>`;
    const n = Object.keys(book.overrides).length;
    $("gb-status").textContent = `${book.custom.length} agreed pattern${book.custom.length === 1 ? "" : "s"}, ${n} glyph override${n === 1 ? "" : "s"}.`;
    $("gb-decoded").textContent = decodeText();
  }

  function wireGlyphBook() {
    $("gb-intent").addEventListener("change", () => renderGlyphBook());
    $("gb-set").addEventListener("click", () => {
      book.set($("gb-intent").value, {
        glyph: $("gb-glyph").value,
        asset: { type: $("gb-type").value, src: $("gb-src").value },
      });
      saveBook();
      refreshGlyphs();
    });
    $("gb-reset").addEventListener("click", () => {
      book.reset($("gb-intent").value);
      saveBook();
      refreshGlyphs();
    });
    $("gb-cadd").addEventListener("click", () => {
      if (!book.addCustom({ glyph: $("gb-cglyph").value, meaning: $("gb-cmean").value })) return;
      $("gb-cglyph").value = "";
      $("gb-cmean").value = "";
      saveBook();
      refreshGlyphs();
    });
    $("gb-custom").addEventListener("click", (e) => {
      const b = e.target.closest("button[data-cid]");
      if (!b) return;
      book.removeCustom(b.dataset.cid);
      saveBook();
      refreshGlyphs();
    });
    $("gb-decode").addEventListener("input", () => { $("gb-decoded").textContent = decodeText(); });
    $("gb-export").addEventListener("click", () => {
      const ta = $("gb-json");
      ta.hidden = false;
      ta.value = JSON.stringify(book.toJSON(), null, 2);
      ta.select();
    });
    $("gb-apply").addEventListener("click", () => {
      try {
        book.fromJSON($("gb-json").value);
      } catch {
        $("gb-status").textContent = "That is not a glyph book: fix the JSON and apply again.";
        return;
      }
      saveBook();
      refreshGlyphs();
    });
    $("gb-clear").addEventListener("click", () => {
      book.resetAll();
      $("gb-json").value = "";
      saveBook();
      refreshGlyphs();
    });
  }

  // ---------------------------------------------------------------- events

  $("case").addEventListener("click", (e) => {
    const k = e.target.closest(".key");
    if (!k) return;
    if (k.dataset.gesture) {
      draft = null; editing = -1;
      commit([{ gesture: k.dataset.gesture }]);
      renderEditor();
      return;
    }
    if (tape.length === 1 && tape[0].gesture) commit([]);
    startDraft(k.dataset.intent);
  });

  $("ed-fields").addEventListener("input", (e) => {
    const t = e.target;
    if (t.dataset.one) draft.vals[t.dataset.one] = t.value;
    if (t.dataset.list) draft.vals[t.dataset.list][+t.dataset.i] = t.value;
    renderPreview();
  });

  $("ed-fields").addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b) return;
    if (b.dataset.chip) {
      draft.vals[b.dataset.chip] = b.dataset.v;
      renderEditor(`[data-chip="${CSS.escape(b.dataset.chip)}"][data-v="${CSS.escape(b.dataset.v)}"]`);
    } else if (b.dataset.addto) {
      const s = b.dataset.addto;
      draft.vals[s].push("");
      renderEditor(`#f-${CSS.escape(s)}-${draft.vals[s].length - 1}`);
    } else if (b.dataset.rm) {
      draft.vals[b.dataset.rm].splice(+b.dataset.i, 1);
      renderEditor();
    }
  });

  $("ed-form").addEventListener("submit", (e) => {
    e.preventDefault();
    const row = { intent: draft.intent, vals: JSON.parse(JSON.stringify(draft.vals)) };
    for (const k of Object.keys(row.vals)) if (Array.isArray(row.vals[k])) row.vals[k] = row.vals[k].filter((v) => v.trim());
    const next = tape.filter((r) => !r.gesture);
    if (editing >= 0) next[editing] = row; else next.push(row);
    draft = null; editing = -1;
    commit(next);
    renderEditor();
  });
  $("ed-cancel").addEventListener("click", closeDraft);

  $("tape").addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b) return;
    if (b.dataset.edit) { const i = +b.dataset.edit; startDraft(tape[i].intent, tape[i], i); }
    if (b.dataset.del) {
      const i = +b.dataset.del;
      if (editing === i) { draft = null; editing = -1; renderEditor(); }
      commit(tape.filter((_, j) => j !== i));
    }
  });

  for (const b of document.querySelectorAll(".seg button")) {
    b.addEventListener("click", () => { fmt = b.dataset.fmt; save(); renderTape(); });
  }

  $("copy").addEventListener("click", async () => {
    const text = $("copytext").textContent;
    try {
      await navigator.clipboard.writeText(text);
      toast("Copied");
    } catch {
      const r = document.createRange();
      r.selectNodeContents($("copytext"));
      const s = getSelection(); s.removeAllRanges(); s.addRange(r);
      toast("Selected: press Ctrl+C or Copy");
    }
  });
  $("undo").addEventListener("click", () => {
    if (!past.length) return;
    tape = JSON.parse(past.pop());
    draft = null; editing = -1;
    save(); renderTape(); renderEditor();
  });
  $("clear").addEventListener("click", () => { draft = null; editing = -1; commit([]); renderEditor(); });

  // ---------------------------------------------------------------- boot

  async function boot() {
    try {
      runes = await Runes.load();
      runes.setGrammar(GRAMMAR_CORE_AND_CODE);
      spec = runes.spec();
      $("status").textContent = "Checked as you build by rune-grammar, the same engine as code-runes check.";
    } catch (err) {
      runes = null;
      try {
        spec = await (await fetch("spec.json")).json();
        $("status").textContent = "The grammar engine didn't load here, so lines are built from the spec but not checked.";
      } catch {
        $("status").textContent = "Couldn't load the grammar engine or the spec: " + (err && err.message ? err.message : err);
        return;
      }
    }
    for (const pack of spec.packs) for (const it of pack.intents) byName.set(it.name, { it, pack });
    book = GlyphBook.load(globalThis.localStorage, spec);
    renderKeys();
    wireGlyphBook();
    renderGlyphBook();
    if (!load()) { tape = EXAMPLE.map((r) => JSON.parse(JSON.stringify(r))); example = true; }
    renderTape();
    renderEditor();
  }
  boot();
}

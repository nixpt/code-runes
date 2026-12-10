// Rune keyboard: keys and field forms come from the grammar's own spec
// (rune-grammar wasm, grammar 2 = core + code), so they can't drift from
// the engine; every built line is checked by that engine before you copy it.
import { Runes } from "./runes.js";

{
  const STORE = "rune-keyboard-v1";
  const PACKS = "rune-keyboard-packs-v1";
  const AGREEMENT = "rune-keyboard-agreement-v1";
  const ROTATION_KEY = "rune-keyboard-rotation-key-v1";
  const GROUP_TITLES = { core: "Core intents", code: "Code pack" };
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
  const byName = new Map(); // intent name -> { it, pack }
  let tape = []; // rows: { intent, vals } or { gesture }
  let past = [];
  let fmt = "runes";
  let draft = null; // { intent, vals }
  let editing = -1;
  let example = false;
  let agreement = null; // { name, doc, pictures: {intent: url}, patterns: [] } in force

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
  const glyphOf = (row) => row.gesture || byName.get(row.intent).it.glyph || row.intent;
  const glyphForm = (row) => row.gesture ? row.gesture : "[" + glyphOf(row) + line(row).slice(1 + row.intent.length);
  const check = (text) => (runes && text.trim() ? runes.check(text) : null);
  // The picture an agreement gives an intent, as a URL, or null.
  const pictureOf = (intent) => (agreement && agreement.pictures[intent]) || null;
  // A glyph, as a picture when the agreement has one: the glyph text stays alt.
  const glyphHtml = (intent, glyph, cls) => {
    const pic = pictureOf(intent);
    return pic
      ? `<img class="${cls}" src="${esc(pic)}" alt="${esc(glyph)}" title="${esc(glyph)}" aria-hidden="true">`
      : `<span class="${cls}" aria-hidden="true">${esc(glyph)}</span>`;
  };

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
    $("groups").innerHTML = spec.packs.map((pack) => {
      const cls = pack.name === "core" ? "" : pack.name === "code" ? "code" : "pack";
      const title = GROUP_TITLES[pack.name] || `${pack.name[0].toUpperCase()}${pack.name.slice(1)} pack`;
      const keys = pack.intents.map((it) => {
        const glyph = it.glyph || it.name[0];
        return `<button type="button" class="key ${cls}" data-intent="${esc(it.name)}" aria-pressed="false" title="${esc(it.doc)}" aria-label="${esc(it.name + ": " + it.doc)}">${glyphHtml(it.name, glyph, "g")}<span class="n">${esc(it.name)}</span></button>`;
      }).join("");
      return `<div class="group"><h3>${esc(title)}</h3><div class="keys">${keys}</div></div>`;
    }).join("");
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
        return `<li class="${cls}">${glyphHtml(r.intent, glyphOf(r), "gl")}<div><code>${esc(line(r))}</code>${msg}</div><div class="act"><button type="button" class="b sm" data-edit="${i}" aria-label="Edit line ${i + 1}">Edit</button><button type="button" class="b sm" data-del="${i}" aria-label="Delete line ${i + 1}">✕</button></div></li>`;
      }).join("");
    }
    const gestureOnly = tape.length === 1 && tape[0].gesture;
    let text = "";
    if (gestureOnly) text = tape[0].gesture;
    else if (fmt === "runes") text = tape.map(line).join("\n");
    else if (fmt === "glyphs") {
      const canon = tape.map(glyphForm).join("\n");
      // A rotating agreement turns the glyph form; without one this is canon.
      text = runes && agreement && agreement.rotation ? runes.glyphForm(canon) : canon;
    } else text = res && res.glyph ? res.glyph : tape.map(glyphOf).join(" → ");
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
    if (k.kind === "date") return "YYYY-MM-DD";
    if (k.kind === "time") return "HHMM, 24-hour";
    if (k.kind === "money") return "like USD129.50";
    if (k.kind === "code") return k.min === k.max ? `${k.min} capital letters or digits` : `${k.min} to ${k.max} capital letters or digits`;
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
    $("ed-h").textContent = `${it.glyph} ${it.name}`;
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

  // ---------------------------------------------------------------- packs

  let packTexts = [];
  function savedPacks() {
    try { return JSON.parse(localStorage.getItem(PACKS) || "[]"); } catch { return []; }
  }
  function indexSpec() {
    byName.clear();
    for (const pack of spec.packs) for (const it of pack.intents) byName.set(it.name, { it, pack });
  }
  // Add one pack's JSON text; returns an error message or "".
  function addPack(text) {
    if (!runes) return "The grammar engine isn't loaded, so packs can't be added here.";
    const r = runes.addPack(text);
    if (!r.ok) return r.error;
    spec = runes.spec();
    indexSpec();
    packTexts.push(text);
    try { localStorage.setItem(PACKS, JSON.stringify(packTexts)); } catch { /* private mode */ }
    return "";
  }
  function afterPacks(msg) {
    renderKeys();
    renderTape();
    renderEditor();
    const names = spec.packs.map((p) => p.name).filter((n) => n !== "core" && n !== "code");
    $("pk-reset").hidden = !names.length;
    $("pk-travel").hidden = names.includes("travel");
    $("pk-status").textContent = msg || (names.length ? `Loaded: ${names.join(", ")}.` : $("pk-status").textContent);
  }
  $("packfile").addEventListener("change", async () => {
    const f = $("packfile").files[0];
    if (!f) return;
    const err = addPack(await f.text());
    $("packfile").value = "";
    afterPacks(err ? `${f.name}: ${err}` : "");
  });
  $("pk-travel").addEventListener("click", async () => {
    try {
      const r = await fetch("packs/travel.json");
      if (!r.ok) throw new Error(`HTTP ${r.status}`);
      const err = addPack(await r.text());
      afterPacks(err ? `travel.json: ${err}` : "");
    } catch (e) {
      afterPacks(`Couldn't fetch the travel pack: ${e.message}`);
    }
  });
  $("pk-reset").addEventListener("click", () => {
    standardGlyphs();
    draft = null; editing = -1;
    commit(tape.filter((r) => r.gesture || byName.has(r.intent)));
    afterPacks("Packs and agreement removed: the standard glyphs.");
    agreementStatus("");
  });

  // ---------------------------------------------------------------- agreements

  const sentence = (t) => { const x = String(t || "").trim(); return !x || /[.!?]$/.test(x) ? x : x + "."; };
  function agreementStatus(msg) {
    $("ag-status").textContent = msg || (agreement
      ? `Under agreement ${agreement.name}: ${sentence(agreement.doc)} Glyphs mean what this agreement says; someone without it reads them as plain emoji.`
      : "No agreement: the standard glyphs.");
    $("ag-select").value = agreement && [...$("ag-select").options].some((o) => o.value === agreement.name) ? agreement.name : "";
    renderAgreementExtras();
  }

  // The agreement's pictures are paths relative to the agreement file.
  const defaultBase = () => new URL("agreements/", location.href);

  // A rune stream back to tape rows, or null if this pack set can't read it.
  function unescapeToken(v) {
    return v.replace(/%([0-9A-Fa-f]{2})/g, (_, h) => String.fromCharCode(parseInt(h, 16)));
  }
  function rowsFromStream(stream) {
    const rows = [];
    for (const line of stream.split("\n")) {
      const m = /^\[([A-Z]+)((?::[^\]]*)?)\]$/.exec(line.trim());
      const known = m && byName.get(m[1]);
      if (!known) return null;
      const { it, pack } = known;
      const vals = {};
      for (const f of it.fields) if (f.field === "list") vals[f.stem] = [];
      for (const part of (m[2] || "").split(":").slice(1)) {
        const eq = part.indexOf("=");
        if (eq < 0) return null;
        const k = part.slice(0, eq);
        const raw = part.slice(eq + 1);
        const v = pack.values.class === "token" ? unescapeToken(raw) : raw;
        const one = it.fields.find((f) => f.field === "one" && f.name === k);
        if (one) { vals[k] = v; continue; }
        const li = /^(.+?)(\d+)$/.exec(k);
        const f = li && it.fields.find((x) => x.field === "list" && x.stem === li[1]);
        if (!f) return null;
        const i = +li[2];
        while (vals[f.stem].length <= i) vals[f.stem].push("");
        vals[f.stem][i] = v;
      }
      rows.push({ intent: m[1], vals });
    }
    return rows;
  }

  const savedKey = () => {
    try { return localStorage.getItem(ROTATION_KEY) || ""; } catch { return ""; }
  };
  function saveKey(k) {
    try { k ? localStorage.setItem(ROTATION_KEY, k) : localStorage.removeItem(ROTATION_KEY); } catch { /* private mode */ }
  }

  function renderAgreementExtras() {
    const pats = (agreement && agreement.patterns) || [];
    const rot = agreement && agreement.rotation;
    $("ag-patterns").hidden = !pats.length;
    $("ag-decode-row").hidden = !pats.length;
    $("ag-key-row").hidden = !rot;
    if (rot) {
      if (document.activeElement !== $("ag-key")) $("ag-key").value = savedKey();
      $("ag-key").placeholder = savedKey() ? "the agreed key" : "the agreement needs a key";
    }
    $("ag-patterns").innerHTML = pats.map((p, i) =>
      `<button type="button" class="b sm" data-pattern="${i}" title="${esc(p.means)}" aria-label="Insert ${esc(p.means)}">${esc(p.glyphs)}</button>`).join("");
    if (!pats.length) {
      $("ag-decode").value = "";
      $("ag-decoded").hidden = true;
      $("ag-decoded").textContent = "";
    }
  }
  // Resolve pack paths (relative to `base`) to pack objects, so the engine gets the agreement inline.
  async function inlineAgreement(a, base) {
    const packs = [];
    for (const p of a.packs || []) {
      if (typeof p !== "string") { packs.push(p); continue; }
      const r = await fetch(new URL(p, base));
      if (!r.ok) throw new Error(`${p}: HTTP ${r.status}`);
      packs.push(await r.json());
    }
    return { ...a, packs };
  }
  // Put an inline agreement in force; returns an error message or "".
  function applyAgreement(text, base = defaultBase()) {
    if (!runes) return "The grammar engine isn't loaded, so agreements can't be used here.";
    const r = runes.loadAgreement(text);
    if (!r.ok) return r.error;
    const a = JSON.parse(text);
    const pictures = {};
    for (const [k, p] of Object.entries(a.pictures || {})) pictures[k] = new URL(p, base).href;
    agreement = { name: r.name, doc: a.doc || "", pictures, patterns: r.patterns || [], rotation: r.rotation || null };
    // The key is never in the agreement here: the browser keeps it.
    if (agreement.rotation && savedKey()) runes.setRotationKey(savedKey());
    packTexts = [];
    spec = runes.spec();
    indexSpec();
    try {
      localStorage.setItem(AGREEMENT, text);
      localStorage.removeItem(PACKS);
    } catch { /* private mode */ }
    return "";
  }
  function afterAgreement(err) {
    draft = null; editing = -1;
    commit(tape.filter((r) => r.gesture || byName.has(r.intent)));
    afterPacks("");
    agreementStatus(err);
  }
  function standardGlyphs() {
    agreement = null;
    packTexts = [];
    try { localStorage.removeItem(AGREEMENT); localStorage.removeItem(PACKS); } catch { /* ignore */ }
    if (runes) runes.setGrammar(GRAMMAR_CORE_AND_CODE);
    spec = runes ? runes.spec() : spec;
    indexSpec();
  }
  async function loadAgreementFrom(a, base, label) {
    let err;
    try { err = applyAgreement(JSON.stringify(await inlineAgreement(a, base)), base); }
    catch (e) { err = e.message; }
    afterAgreement(err ? `${label}: ${err}` : "");
  }
  $("ag-patterns").addEventListener("click", (e) => {
    const b = e.target.closest("button[data-pattern]");
    if (!b || !agreement) return;
    const p = agreement.patterns[+b.dataset.pattern];
    const rows = p && rowsFromStream(p.stream);
    if (!rows) {
      agreementStatus(`Can't read ${p ? p.stream : "that pattern"} with the loaded packs.`);
      return;
    }
    commit(tape.filter((r) => !r.gesture).concat(rows));
  });
  $("ag-key").addEventListener("input", () => {
    if (!runes || !agreement || !agreement.rotation) return;
    const k = $("ag-key").value;
    saveKey(k);
    const r = runes.setRotationKey(k);
    agreementStatus(r.ok ? "" : r.error);
    renderTape();
  });
  $("ag-decode").addEventListener("input", () => {
    const v = $("ag-decode").value;
    const out = runes && agreement ? runes.decode(v) : "";
    $("ag-decoded").hidden = !v.trim();
    $("ag-decoded").textContent = !v.trim()
      ? ""
      : out === v
        ? `${v}: no change (not a pattern, or already ASCII)`
        : out;
  });
  $("ag-select").addEventListener("change", async () => {
    const name = $("ag-select").value;
    if (!name) { standardGlyphs(); afterAgreement(""); return; }
    const url = new URL(`agreements/${name}.json`, location.href);
    try {
      const r = await fetch(url);
      if (!r.ok) throw new Error(`HTTP ${r.status}`);
      await loadAgreementFrom(await r.json(), url, `${name}.json`);
    } catch (e) { agreementStatus(`Couldn't fetch ${name}: ${e.message}`); }
  });
  $("agfile").addEventListener("change", async () => {
    const f = $("agfile").files[0];
    if (!f) return;
    $("agfile").value = "";
    let a;
    try { a = JSON.parse(await f.text()); } catch (e) { agreementStatus(`${f.name}: ${e.message}`); return; }
    // Pack paths in a file from disk resolve against the site's agreements/ folder,
    // so "../packs/cafe.json" finds a shipped pack; inline pack objects need nothing.
    await loadAgreementFrom(a, new URL("agreements/", location.href), f.name);
  });
  async function listAgreements() {
    try {
      const r = await fetch("agreements/index.json");
      if (!r.ok) return;
      for (const a of await r.json()) {
        const o = document.createElement("option");
        o.value = a.name;
        o.textContent = a.name;
        o.title = a.doc;
        $("ag-select").append(o);
      }
    } catch { /* offline without the index: file loading still works */ }
  }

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
    indexSpec();
    await listAgreements();
    if (runes) {
      let saved = null;
      try { saved = localStorage.getItem(AGREEMENT); } catch { /* ignore */ }
      if (saved && applyAgreement(saved)) standardGlyphs();
      for (const t of savedPacks()) addPack(t);
    }
    afterPacks("");
    agreementStatus("");
    if (!load()) { tape = EXAMPLE.map((r) => JSON.parse(JSON.stringify(r))); example = true; }
    renderTape();
    renderEditor();
  }
  boot();
}

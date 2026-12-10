// Glyph book: the display and meaning layer over the grammar's glyphs.
//
// The grammar owns the intents, their fields and their default glyphs (the
// `glyph` in `code-runes spec`); this book only decides how a glyph is shown
// and what a glyph *pattern* means to one reader. The same emoji can mean
// different things to different people, so a book is a shared memory: a
// pattern decodes only if both sides agreed on it. Defaults always come from
// the grammar, so an empty or lost book still speaks the standard language.
//
// An asset glyph is an <img>: PNG and SVG for a still picture, GIF because a
// browser animates it for free. A renderer that paints those formats can host
// the same markup later (noonoo's image and svg crates, say, for an on-screen
// desktop keyboard); nothing here depends on the browser beyond an <img>.

export const STORE_KEY = "rune-keyboard-glyphs-v1";
export const ASSET_TYPES = ["emoji", "svg", "png", "gif"];

// A glyph is display text, but it also lands in the glyph form
// `[GLYPH:fields]`, so it can never carry the stream's own delimiters.
const cleanGlyph = (s) => String(s || "").replace(/[:\[\]]/g, "").trim();

const escText = (s) =>
  String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);

// The HTML for one glyph: emoji text by default, an <img> when the book gives
// it an asset. `cls` is the class of the element, so a key and a tape row can
// size it differently.
export function glyphHtml(entry, cls = "glyph") {
  if (!entry) return "";
  const glyph = escText(entry.glyph);
  const a = entry.asset || { type: "emoji" };
  const alt = escText(entry.glyph);
  const title = escText(entry.meaning || "");
  if (a.type !== "emoji" && a.src) {
    const anim = a.type === "gif" ? ' data-animated="true"' : "";
    return `<img class="${cls} asset" src="${escText(a.src)}" alt="${alt}" title="${title}" data-glyph="${alt}" data-asset="${a.type}"${anim}>`;
  }
  return `<span class="${cls}" aria-hidden="true" title="${title}" data-glyph="${alt}">${glyph}</span>`;
}

export class GlyphBook {
  constructor(spec, data) {
    this.base = new Map(); // intent -> { glyph, asset, meaning, pack }
    this.known = new Set();
    for (const pack of (spec && spec.packs) || []) {
      for (const it of pack.intents || []) {
        this.known.add(it.name);
        this.base.set(it.name, {
          glyph: it.glyph || it.name,
          asset: { type: "emoji" },
          meaning: it.doc || "",
          pack: pack.name,
        });
      }
    }
    this.overrides = {}; // intent -> { glyph?, asset?, meaning? }
    this.custom = []; // [{ id, glyph, meaning, rune? }]
    this.nextId = 1;
    if (data) this.fromJSON(data);
  }

  // ---------------------------------------------------------------- entries

  entry(intent) {
    const b = this.base.get(intent);
    if (!b) return null;
    const o = this.overrides[intent];
    return {
      intent,
      glyph: (o && o.glyph) || b.glyph,
      asset: (o && o.asset) || b.asset,
      meaning: (o && o.meaning) ?? b.meaning,
      pack: b.pack,
      overridden: !!o,
    };
  }

  entries() {
    return [...this.base.keys()].map((name) => this.entry(name));
  }

  glyphOf(intent) {
    const e = this.entry(intent);
    return e ? e.glyph : intent;
  }

  // Override one intent. An absent or empty field keeps the grammar's value;
  // clearing every field removes the override.
  set(intent, patch = {}) {
    if (!this.known.has(intent)) return null;
    const cur = { ...(this.overrides[intent] || {}) };
    if (patch.glyph !== undefined) {
      const g = cleanGlyph(patch.glyph);
      if (g) cur.glyph = g;
      else delete cur.glyph;
    }
    if (patch.asset !== undefined) {
      const a = patch.asset || {};
      if (ASSET_TYPES.includes(a.type) && a.type !== "emoji") cur.asset = { type: a.type, ...(a.src ? { src: String(a.src).trim() } : {}) };
      else delete cur.asset;
    }
    if (patch.meaning !== undefined) {
      const m = String(patch.meaning).trim();
      if (m) cur.meaning = m;
      else delete cur.meaning;
    }
    if (Object.keys(cur).length) this.overrides[intent] = cur;
    else delete this.overrides[intent];
    return this.entry(intent);
  }

  reset(intent) {
    delete this.overrides[intent];
    return this.entry(intent);
  }

  resetAll() {
    this.overrides = {};
    this.custom = [];
  }

  // ---------------------------------------------------------------- custom

  // Agree that a glyph pattern means something. The same glyph replaces its
  // earlier meaning, so a book never holds a pattern twice.
  addCustom({ glyph, meaning, rune }) {
    const g = cleanGlyph(glyph);
    const m = String(meaning || "").trim();
    if (!g || !m) return null;
    const r = String(rune || "").trim();
    this.custom = this.custom.filter((c) => c.glyph !== g);
    const c = { id: `c${this.nextId++}`, glyph: g, meaning: m, ...(r ? { rune: r } : {}) };
    this.custom.push(c);
    return c;
  }

  removeCustom(id) {
    this.custom = this.custom.filter((c) => c.id !== id);
  }

  // ---------------------------------------------------------------- decode

  // The intent whose shown glyph is `glyph`: an override wins over a default,
  // because a reader who reassigned an emoji means the new thing.
  intentForGlyph(glyph) {
    for (const [intent, o] of Object.entries(this.overrides)) if (o.glyph === glyph) return intent;
    for (const [intent, b] of this.base) if (b.glyph === glyph) return intent;
    return null;
  }

  // The longest agreed pattern that starts `text`.
  matchPattern(text) {
    const hits = this.custom.filter((c) => text.startsWith(c.glyph)).sort((a, b) => b.glyph.length - a.glyph.length);
    return hits[0] || null;
  }

  // One glyph line or pattern to its meaning, or null when nothing matches.
  decodeLine(line) {
    const t = String(line).trim();
    if (!t) return null;
    const m = /^\[([^:\]]+)((?::[^\]]*)?)\]$/.exec(t);
    if (m) {
      const intent = this.intentForGlyph(m[1]);
      return intent ? `[${intent}${m[2] || ""}]` : null;
    }
    const c = this.matchPattern(t);
    if (c) return (c.rune || c.meaning) + (t.slice(c.glyph.length) ? " " + t.slice(c.glyph.length).trim() : "");
    const intent = this.intentForGlyph(t);
    return intent ? `[${intent}]` : null;
  }

  decode(text) {
    return String(text)
      .split("\n")
      .map((l) => l.trim())
      .filter(Boolean)
      .map((l) => ({ from: l, to: this.decodeLine(l) }));
  }

  // ---------------------------------------------------------------- storage

  toJSON() {
    return {
      version: 1,
      overrides: JSON.parse(JSON.stringify(this.overrides)),
      custom: this.custom.map((c) => ({ ...c })),
    };
  }

  fromJSON(data) {
    let d = data;
    if (typeof d === "string") d = JSON.parse(d);
    this.overrides = {};
    this.custom = [];
    this.nextId = 1;
    if (!d || typeof d !== "object") return this;
    if (d.overrides && typeof d.overrides === "object") {
      for (const [intent, o] of Object.entries(d.overrides)) {
        if (!this.known.has(intent) || !o || typeof o !== "object") continue;
        const patch = {};
        if (typeof o.glyph === "string" && cleanGlyph(o.glyph)) patch.glyph = cleanGlyph(o.glyph);
        if (o.asset && ASSET_TYPES.includes(o.asset.type) && o.asset.type !== "emoji") {
          patch.asset = { type: o.asset.type, ...(o.asset.src ? { src: String(o.asset.src) } : {}) };
        }
        if (typeof o.meaning === "string" && o.meaning) patch.meaning = o.meaning;
        if (Object.keys(patch).length) this.overrides[intent] = patch;
      }
    }
    if (Array.isArray(d.custom)) {
      for (const c of d.custom) {
        if (!c || typeof c.glyph !== "string" || typeof c.meaning !== "string") continue;
        const g = cleanGlyph(c.glyph);
        if (!g || !c.meaning.trim()) continue;
        this.custom.push({
          id: `c${this.nextId++}`,
          glyph: g,
          meaning: c.meaning.trim(),
          ...(c.rune ? { rune: String(c.rune).trim() } : {}),
        });
      }
    }
    return this;
  }

  save(storage = globalThis.localStorage) {
    try {
      storage.setItem(STORE_KEY, JSON.stringify(this.toJSON()));
      return true;
    } catch {
      return false; // private mode: the book lives for this page only
    }
  }

  static load(storage, spec) {
    let data = null;
    try {
      data = JSON.parse((storage && storage.getItem(STORE_KEY)) || "null");
    } catch {
      data = null;
    }
    return new GlyphBook(spec, data);
  }
}

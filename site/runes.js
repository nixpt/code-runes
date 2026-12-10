// rune-grammar (wasm): check, spec, and the confinement automaton. Shared
// by the model demo (engine.js), the playground and the rune keyboard; it
// has no other dependency, so a page can load it without the model runtime.

const here = (p) => new URL(p, import.meta.url).href;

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

  // Add a domain pack (its JSON text) to the current grammar.
  // Returns { ok: true, pack } or { ok: false, error }.
  addPack(json) {
    return this.withBytes(this.enc.encode(json), (p, n) => this.readOut(this.x.cr_add_pack(p, n)));
  }

  // Replace the grammar with an agreement: core + code + its packs (inline
  // pack objects), with its glyphs. Returns { ok, name, packs } or { ok: false, error }.
  loadAgreement(json) {
    return this.withBytes(this.enc.encode(json), (p, n) => this.readOut(this.x.cr_load_agreement(p, n)));
  }

  check(text) {
    return this.withBytes(this.enc.encode(text), (p, n) => this.readOut(this.x.cr_check(p, n)));
  }

  // Expand agreed patterns (and turn a rotation back): text in, text out.
  expand(text) {
    return this.text(text, this.x.cr_expand);
  }

  // Read a glyph-form or pattern stream to ASCII under the agreement.
  decode(text) {
    return this.text(text, this.x.cr_decode);
  }

  // Write an ASCII stream as glyph form, turned by the agreement's rotation.
  glyphForm(text) {
    return this.text(text, this.x.cr_glyph_form);
  }

  // Set the rotation key (empty clears it). Returns {ok, block?, error?}.
  setRotationKey(key) {
    return this.withBytes(this.enc.encode(key), (p, n) => this.readOut(this.x.cr_set_rotation_key(p, n)));
  }

  // Call a wasm text function: UTF-8 in, UTF-8 out at cr_out_ptr.
  text(text, f) {
    return this.withBytes(this.enc.encode(text), (p, n) => {
      const len = f(p, n);
      const q = this.x.cr_out_ptr();
      return this.dec.decode(this.mem().slice(q, q + len));
    });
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


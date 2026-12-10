//! rune-grammar for the browser.
//!
//! Three things a page needs, all read from the same spec tables as the
//! Rust validator:
//!
//! - [`check_stream`]: validate a whole stream (parse, lint, glyph line) and
//!   report it as JSON.
//! - [`StreamState`]: the byte-level [`rune_grammar::Fsm`] lifted from one
//!   rune line to a stream of up to `max_lines` lines joined by `\n`.
//! - [`TokenTrie`]: a model's token byte table as a trie, so the set of
//!   tokens the grammar allows next is found by walking the trie from the
//!   current state and pruning at the first rejected byte. This is how a
//!   char-level automaton masks a BPE decoder.
//!
//! The `cr_*` functions at the bottom are raw wasm exports (no bindgen):
//! the page passes bytes through [`cr_alloc`] memory and reads results
//! from [`cr_out_ptr`] / the returned length.

use std::cell::RefCell;

use rune_grammar::agreement::Agreement;
use rune_grammar::fsm::State;
use rune_grammar::rotation::Rotation;
use rune_grammar::{
    from_glyphs, glyph_line, lint, load_pack_value, parse_stream, reglyph, Fsm, Grammar,
};

/// Pick a grammar by number: 0 core, 1 code, 2 core and code.
pub fn grammar_by_id(id: u32) -> Grammar {
    match id {
        0 => Grammar::core(),
        1 => Grammar::code(),
        _ => Grammar::core_and_code(),
    }
}

/// Validate a stream: every non-blank line must parse in `g`. Returns
/// `{valid, lint_clean, lines:[{line, text, ok, error?, intent?, lints[]}], glyph, intents[]}`.
/// `valid` is false for a stream with no runes.
pub fn check_stream(g: &Grammar, text: &str) -> serde_json::Value {
    let parsed = parse_stream(g, text);
    let src: Vec<&str> = text.lines().collect();
    let mut ops = Vec::new();
    let mut lines = Vec::new();
    let mut lint_clean = true;
    for (n, r) in &parsed {
        let line_text = src.get(n - 1).copied().unwrap_or("");
        match r {
            Ok(op) => {
                let l: Vec<String> = lint(g, op)
                    .into_iter()
                    .map(|x| match x.key {
                        Some(k) => format!("{k}: {}", x.message),
                        None => x.message,
                    })
                    .collect();
                lint_clean &= l.is_empty();
                lines.push(serde_json::json!({
                    "line": n, "text": line_text, "ok": true,
                    "intent": op.intent, "lints": l,
                }));
                ops.push(op.clone());
            }
            Err(e) => {
                lint_clean = false;
                lines.push(serde_json::json!({
                    "line": n, "text": line_text, "ok": false,
                    "error": e.to_string(), "lints": [],
                }));
            }
        }
    }
    let valid = !parsed.is_empty() && parsed.iter().all(|(_, r)| r.is_ok());
    serde_json::json!({
        "valid": valid,
        "lint_clean": valid && lint_clean,
        "lines": lines,
        "glyph": glyph_line(g, &ops),
        "intents": ops.iter().map(|o| o.intent.clone()).collect::<Vec<_>>(),
    })
}

/// Where a confined stream is: the current line's FSM state and how many
/// complete lines came before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamState {
    pub line: State,
    pub lines_before: u32,
}

impl StreamState {
    pub fn new() -> Self {
        StreamState {
            line: State::Init,
            lines_before: 0,
        }
    }

    /// Successor on byte `b`, or `None` if the stream may not continue
    /// with it. After a complete rune only `\n` (if another line fits) may
    /// follow.
    pub fn step(&self, g: &Grammar, max_lines: u32, b: u8) -> Option<StreamState> {
        if self.line == State::Done {
            return (b == b'\n' && self.lines_before + 1 < max_lines).then(|| StreamState {
                line: State::Init,
                lines_before: self.lines_before + 1,
            });
        }
        let next = Fsm::transition(g, &self.line, b);
        (next != State::Error).then_some(StreamState {
            line: next,
            lines_before: self.lines_before,
        })
    }

    /// The stream may end here (the current line is a complete rune).
    pub fn can_end(&self) -> bool {
        self.line == State::Done
    }
}

impl Default for StreamState {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Default)]
struct Node {
    /// (byte, child node index), sorted by byte.
    children: Vec<(u8, u32)>,
    /// Token ids whose bytes end exactly here.
    tokens: Vec<u32>,
}

/// A token byte table as a trie.
#[derive(Debug)]
pub struct TokenTrie {
    nodes: Vec<Node>,
    vocab: Vec<Vec<u8>>,
}

impl TokenTrie {
    /// `tokens[i]` are the bytes of token id `i`. Empty entries (special
    /// tokens, holes) are never offered by [`TokenTrie::mask`].
    pub fn new(tokens: Vec<Vec<u8>>) -> Self {
        let mut nodes = vec![Node::default()];
        for (id, bytes) in tokens.iter().enumerate() {
            if bytes.is_empty() {
                continue;
            }
            let mut at = 0usize;
            for &b in bytes {
                at = match nodes[at].children.binary_search_by_key(&b, |c| c.0) {
                    Ok(k) => nodes[at].children[k].1 as usize,
                    Err(k) => {
                        let next = nodes.len() as u32;
                        nodes[at].children.insert(k, (b, next));
                        nodes.push(Node::default());
                        next as usize
                    }
                };
            }
            nodes[at].tokens.push(id as u32);
        }
        TokenTrie {
            nodes,
            vocab: tokens,
        }
    }

    pub fn vocab_size(&self) -> usize {
        self.vocab.len()
    }

    pub fn token_bytes(&self, id: u32) -> &[u8] {
        self.vocab.get(id as usize).map_or(&[], |v| v.as_slice())
    }

    /// Set `out[id] = 1` for every token the grammar admits next from `st`,
    /// 0 otherwise. Returns how many are allowed.
    pub fn mask(&self, g: &Grammar, max_lines: u32, st: &StreamState, out: &mut [u8]) -> u32 {
        out.iter_mut().for_each(|x| *x = 0);
        let mut count = 0u32;
        let mut stack: Vec<(u32, StreamState)> = vec![(0, st.clone())];
        while let Some((node, s)) = stack.pop() {
            for &(b, child) in &self.nodes[node as usize].children {
                if let Some(s2) = s.step(g, max_lines, b) {
                    for &id in &self.nodes[child as usize].tokens {
                        if let Some(slot) = out.get_mut(id as usize) {
                            *slot = 1;
                            count += 1;
                        }
                    }
                    if !self.nodes[child as usize].children.is_empty() {
                        stack.push((child, s2));
                    }
                }
            }
        }
        count
    }

    /// Advance `st` over token `id`. `None` if the grammar rejects it.
    pub fn advance(
        &self,
        g: &Grammar,
        max_lines: u32,
        st: &StreamState,
        id: u32,
    ) -> Option<StreamState> {
        let bytes = self.token_bytes(id);
        if bytes.is_empty() {
            return None;
        }
        bytes
            .iter()
            .try_fold(st.clone(), |s, &b| s.step(g, max_lines, b))
    }
}

/// Parse the vocab buffer the page sends: repeated `[u32 LE id][u16 LE len][bytes]`.
pub fn parse_vocab(buf: &[u8]) -> Option<Vec<Vec<u8>>> {
    let mut out: Vec<Vec<u8>> = Vec::new();
    let mut i = 0usize;
    while i < buf.len() {
        let id = u32::from_le_bytes(buf.get(i..i + 4)?.try_into().ok()?) as usize;
        let len = u16::from_le_bytes(buf.get(i + 4..i + 6)?.try_into().ok()?) as usize;
        let bytes = buf.get(i + 6..i + 6 + len)?;
        if out.len() <= id {
            out.resize(id + 1, Vec::new());
        }
        out[id] = bytes.to_vec();
        i += 6 + len;
    }
    Some(out)
}

// ---------------------------------------------------------------- exports

struct Session {
    grammar: Grammar,
    agreement: Option<Agreement>,
    /// The agreement's keyed rotation, once a key is known.
    rotation: Option<Rotation>,
    /// A rotation waiting for its key (the agreement's block size).
    rotation_pending: Option<u64>,
    trie: Option<TokenTrie>,
    state: StreamState,
    max_lines: u32,
    out: Vec<u8>,
}

thread_local! {
    static S: RefCell<Session> = RefCell::new(Session {
        grammar: Grammar::code(),
        agreement: None,
        rotation: None,
        rotation_pending: None,
        trie: None,
        state: StreamState::new(),
        max_lines: 1,
        out: Vec::new(),
    });
}

/// # Safety
/// Raw wasm memory helpers; the page owns the pointer until [`cr_free`].
#[no_mangle]
pub extern "C" fn cr_alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len.max(1));
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// # Safety
/// `ptr`/`len` must come from [`cr_alloc`].
#[no_mangle]
pub unsafe extern "C" fn cr_free(ptr: *mut u8, len: usize) {
    drop(Vec::from_raw_parts(ptr, 0, len.max(1)));
}

/// Pointer to the last result written by [`cr_check`] or [`cr_spec`].
#[no_mangle]
pub extern "C" fn cr_out_ptr() -> *const u8 {
    S.with(|s| s.borrow().out.as_ptr())
}

/// Choose the grammar (see [`grammar_by_id`]). Resets the session state.
#[no_mangle]
pub extern "C" fn cr_set_grammar(id: u32) {
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.grammar = grammar_by_id(id);
        s.agreement = None;
        s.rotation = None;
        s.rotation_pending = None;
        s.state = StreamState::new();
    })
}

/// Load the token byte table (see [`parse_vocab`]). Returns vocab size, 0 on a bad buffer.
///
/// # Safety
/// `ptr..ptr+len` must be readable wasm memory.
#[no_mangle]
pub unsafe extern "C" fn cr_load_vocab(ptr: *const u8, len: usize) -> u32 {
    let buf = std::slice::from_raw_parts(ptr, len);
    match parse_vocab(buf) {
        Some(v) => S.with(|s| {
            let t = TokenTrie::new(v);
            let n = t.vocab_size() as u32;
            s.borrow_mut().trie = Some(t);
            n
        }),
        None => 0,
    }
}

/// Start a confined stream of at most `max_lines` runes.
#[no_mangle]
pub extern "C" fn cr_begin(max_lines: u32) {
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.state = StreamState::new();
        s.max_lines = max_lines.max(1);
    })
}

/// Write the allowed-token mask (one byte per token id, `out_len` bytes)
/// and return how many tokens are allowed.
///
/// # Safety
/// `out..out+out_len` must be writable wasm memory.
#[no_mangle]
pub unsafe extern "C" fn cr_mask(out: *mut u8, out_len: usize) -> u32 {
    let out = std::slice::from_raw_parts_mut(out, out_len);
    S.with(|s| {
        let s = s.borrow();
        match &s.trie {
            Some(t) => t.mask(&s.grammar, s.max_lines, &s.state, out),
            None => 0,
        }
    })
}

/// 1 if the stream may end now (end-of-sequence allowed).
#[no_mangle]
pub extern "C" fn cr_can_end() -> u32 {
    S.with(|s| s.borrow().state.can_end() as u32)
}

/// Feed token `id`. Returns 1 if accepted; on 0 the state is unchanged.
#[no_mangle]
pub extern "C" fn cr_advance(id: u32) -> u32 {
    S.with(|s| {
        let mut s = s.borrow_mut();
        let next = s
            .trie
            .as_ref()
            .and_then(|t| t.advance(&s.grammar, s.max_lines, &s.state, id));
        match next {
            Some(n) => {
                s.state = n;
                1
            }
            None => 0,
        }
    })
}

/// Validate a UTF-8 stream with the current grammar; JSON result at
/// [`cr_out_ptr`], length returned.
///
/// # Safety
/// `ptr..ptr+len` must be readable wasm memory.
#[no_mangle]
pub unsafe extern "C" fn cr_check(ptr: *const u8, len: usize) -> usize {
    let text = String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned();
    S.with(|s| {
        let mut s = s.borrow_mut();
        let text = decode(&s, &text);
        let mut v = check_stream(&s.grammar, &text);
        if let Some(r) = &s.rotation {
            let line = v["glyph"].as_str().unwrap_or("").to_string();
            v["glyph"] = serde_json::Value::String(r.encode_line(&line));
        }
        s.out = v.to_string().into_bytes();
        s.out.len()
    })
}

/// Read `text` under the session's agreement: patterns expand and a rotation
/// turns glyphs back.
fn decode(s: &Session, text: &str) -> String {
    match (&s.agreement, &s.rotation) {
        (Some(a), Some(r)) => r.decode_stream(&a.patterns, text),
        (Some(a), None) => a.expand(text),
        _ => text.to_string(),
    }
}

/// Expand agreed patterns in a UTF-8 text with the agreement in force. The
/// result is plain UTF-8 at [`cr_out_ptr`], length returned; without an
/// agreement the text comes back unchanged.
///
/// # Safety
/// `ptr..ptr+len` must be readable wasm memory.
#[no_mangle]
pub unsafe extern "C" fn cr_expand(ptr: *const u8, len: usize) -> usize {
    let text = String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned();
    S.with(|s| {
        let mut s = s.borrow_mut();
        let out = decode(&s, &text);
        s.out = out.into_bytes();
        s.out.len()
    })
}

/// Write a UTF-8 ASCII rune stream as glyph form, turned by the rotation in
/// force. The result is at [`cr_out_ptr`], length returned.
///
/// # Safety
/// `ptr..ptr+len` must be readable wasm memory.
#[no_mangle]
pub unsafe extern "C" fn cr_glyph_form(ptr: *const u8, len: usize) -> usize {
    let text = String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned();
    S.with(|s| {
        let mut s = s.borrow_mut();
        let out = match &s.rotation {
            Some(r) => r.encode_glyphs(&text),
            None => text,
        };
        s.out = out.into_bytes();
        s.out.len()
    })
}

/// Read a UTF-8 glyph-form or pattern stream to ASCII under the agreement in
/// force, then read any remaining glyph form. The result is at
/// [`cr_out_ptr`], length returned.
///
/// # Safety
/// `ptr..ptr+len` must be readable wasm memory.
#[no_mangle]
pub unsafe extern "C" fn cr_decode(ptr: *const u8, len: usize) -> usize {
    let text = String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned();
    S.with(|s| {
        let mut s = s.borrow_mut();
        let out = from_glyphs(&s.grammar, &decode(&s, &text));
        s.out = out.into_bytes();
        s.out.len()
    })
}

/// Set the key of the agreement's rotation. Writes
/// `{"ok": true, "block": B}` or `{"ok": false, "error"}` at [`cr_out_ptr`]
/// and returns its length.
///
/// # Safety
/// `ptr..ptr+len` must be readable wasm memory.
#[no_mangle]
pub unsafe extern "C" fn cr_set_rotation_key(ptr: *const u8, len: usize) -> usize {
    let key = String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned();
    S.with(|s| {
        let mut s = s.borrow_mut();
        let block = s
            .rotation
            .as_ref()
            .map(|r| r.block())
            .or(s.rotation_pending);
        let v = match block {
            Some(block) => {
                s.rotation = Some(Rotation::new(&s.grammar, block, &key));
                s.rotation_pending = None;
                serde_json::json!({ "ok": true, "block": block })
            }
            None => serde_json::json!({ "ok": false, "error": "no rotation under the current agreement" }),
        };
        s.out = v.to_string().into_bytes();
        s.out.len()
    })
}

/// The current grammar as JSON (the same export as `code-runes spec --json`
/// for that grammar) at [`cr_out_ptr`], length returned.
#[no_mangle]
pub extern "C" fn cr_spec() -> usize {
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.out = s.grammar.to_json().to_string().into_bytes();
        s.out.len()
    })
}

/// Add a domain pack (JSON, as `rune_grammar::load_pack` reads it) to the
/// current grammar. Writes `{"ok":true,"pack":NAME}` or
/// `{"ok":false,"error":MSG}` at [`cr_out_ptr`] and returns its length. On
/// success the stream state resets; [`cr_set_grammar`] drops added packs.
///
/// # Safety
/// `ptr..ptr+len` must be readable wasm memory.
#[no_mangle]
pub unsafe extern "C" fn cr_add_pack(ptr: *const u8, len: usize) -> usize {
    let text = String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned();
    S.with(|s| {
        let mut s = s.borrow_mut();
        let res =
            rune_grammar::load_pack(&text).and_then(|p| s.grammar.with_packs(&[p]).map(|g| (p, g)));
        let v = match res {
            Ok((p, g)) => {
                s.grammar = g;
                s.state = StreamState::new();
                serde_json::json!({ "ok": true, "pack": p.name })
            }
            Err(e) => serde_json::json!({ "ok": false, "error": e.to_string() }),
        };
        s.out = v.to_string().into_bytes();
        s.out.len()
    })
}

/// Replace the grammar with an agreement: core + code + its packs, with its
/// glyphs, pictures and patterns. The JSON is
/// `{"name", "doc", "packs": [pack, ...], "glyphs": {}, "pictures": {},
/// "patterns": [...]}` with each pack inline (the page fetches pack files
/// itself; picture paths are the page's to resolve). Writes
/// `{"ok": true, "name", "packs": [...], "pictures": {...}, "patterns": [...],
/// "rotation": null | {"block": B, "needs_key": BOOL}}` or
/// `{"ok": false, "error"}`. From then on [`cr_check`], [`cr_expand`],
/// [`cr_decode`] and [`cr_glyph_form`] use its patterns and rotation until
/// the grammar is replaced. A rotation with no key in the file waits for
/// [`cr_set_rotation_key`].
///
/// # Safety
/// `ptr..ptr+len` must be readable wasm memory.
#[no_mangle]
pub unsafe extern "C" fn cr_load_agreement(ptr: *const u8, len: usize) -> usize {
    let text = String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned();
    S.with(|s| {
        let mut s = s.borrow_mut();
        let v = match agreement_grammar(&text) {
            Ok((a, g)) => {
                s.grammar = g;
                s.state = StreamState::new();
                let rotation = match &a.rotation {
                    Some(spec) => {
                        match &spec.key {
                            Some(k) => {
                                s.rotation = Some(Rotation::new(&s.grammar, spec.block, k));
                                s.rotation_pending = None;
                            }
                            None => {
                                s.rotation = None;
                                s.rotation_pending = Some(spec.block);
                            }
                        }
                        serde_json::json!({"block": spec.block, "needs_key": spec.key.is_none()})
                    }
                    None => {
                        s.rotation = None;
                        s.rotation_pending = None;
                        serde_json::Value::Null
                    }
                };
                let packs: Vec<&str> = s.grammar.packs().iter().map(|p| p.name).collect();
                let pictures: std::collections::BTreeMap<&str, &str> = a
                    .pictures
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                let v = serde_json::json!({
                    "ok": true, "name": a.name, "packs": packs,
                    "pictures": pictures, "patterns": a.patterns,
                    "rotation": rotation,
                });
                s.agreement = Some(a);
                v
            }
            Err(e) => serde_json::json!({ "ok": false, "error": e }),
        };
        s.out = v.to_string().into_bytes();
        s.out.len()
    })
}

fn agreement_grammar(text: &str) -> Result<(Agreement, Grammar), String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let a = Agreement::from_json(&v)?;
    let mut packs = Grammar::core_and_code().packs().to_vec();
    for p in &a.packs {
        packs.push(load_pack_value(p.clone()).map_err(|e| e.to_string())?);
    }
    let packs = reglyph(&packs, &a.glyphs).map_err(|e| e.to_string())?;
    let g = Grammar::from_packs(packs).map_err(|e| format!("agreement {}: {e}", a.name))?;
    a.check(&g)?;
    Ok((a, g))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toy_vocab() -> Vec<Vec<u8>> {
        [
            "", "[", "DEF", ":", "symbol", "=", "parse", "_line", "]", "\n", "]\n[", "kind", "fn",
            "x y", "D", "EF:", "GREP", "REFS", "max", "100", "1001", "\u{0120}",
        ]
        .iter()
        .map(|s| s.as_bytes().to_vec())
        .collect()
    }

    fn allowed(t: &TokenTrie, g: &Grammar, max_lines: u32, st: &StreamState) -> Vec<String> {
        let mut out = vec![0u8; t.vocab_size()];
        let n = t.mask(g, max_lines, st, &mut out);
        let ids: Vec<String> = out
            .iter()
            .enumerate()
            .filter(|(_, &m)| m == 1)
            .map(|(i, _)| String::from_utf8_lossy(t.token_bytes(i as u32)).into_owned())
            .collect();
        assert_eq!(n as usize, ids.len());
        ids
    }

    fn run(t: &TokenTrie, g: &Grammar, max_lines: u32, toks: &[&str]) -> Option<StreamState> {
        let mut st = StreamState::new();
        for tok in toks {
            let id = (0..t.vocab_size() as u32).find(|&i| t.token_bytes(i) == tok.as_bytes())?;
            st = t.advance(g, max_lines, &st, id)?;
        }
        Some(st)
    }

    #[test]
    fn mask_starts_with_bracket_only() {
        let g = Grammar::code();
        let t = TokenTrie::new(toy_vocab());
        assert_eq!(allowed(&t, &g, 2, &StreamState::new()), ["["]);
    }

    #[test]
    fn mask_follows_names_keys_and_typed_values() {
        let g = Grammar::code();
        let t = TokenTrie::new(toy_vocab());
        let st = run(&t, &g, 1, &["["]).unwrap();
        let a = allowed(&t, &g, 1, &st);
        assert!(a.contains(&"DEF".to_string()) && a.contains(&"GREP".to_string()));
        assert!(a.contains(&"D".to_string()) && !a.contains(&"symbol".to_string()));
        let st = run(&t, &g, 1, &["[", "DEF", ":"]).unwrap();
        let a = allowed(&t, &g, 1, &st);
        assert!(a.contains(&"symbol".to_string()) && a.contains(&"kind".to_string()));
        assert!(!a.contains(&"max".to_string()));
        // Typed: GREP max is 1..=1000, so 1001 is not offered.
        let st = run(&t, &g, 1, &["[", "GREP", ":", "max", "="]).unwrap();
        let a = allowed(&t, &g, 1, &st);
        assert!(a.contains(&"100".to_string()) && !a.contains(&"1001".to_string()));
        // Token values have no spaces.
        let st = run(&t, &g, 1, &["[", "DEF", ":", "symbol", "="]).unwrap();
        assert!(!allowed(&t, &g, 1, &st).contains(&"x y".to_string()));
    }

    #[test]
    fn stream_lines_and_end() {
        let g = Grammar::code();
        let t = TokenTrie::new(toy_vocab());
        let one = ["[", "DEF", ":", "symbol", "=", "parse", "_line", "]"];
        let st = run(&t, &g, 2, &one).unwrap();
        assert!(st.can_end());
        let a = allowed(&t, &g, 2, &st);
        assert_eq!(a, ["\n"]);
        // With one line allowed, nothing may follow a complete rune.
        let st1 = run(&t, &g, 1, &one).unwrap();
        assert!(allowed(&t, &g, 1, &st1).is_empty());
        // A token spanning the line break is walked byte by byte.
        let st = run(
            &t,
            &g,
            2,
            &["[", "DEF", ":", "symbol", "=", "parse", "]\n["],
        )
        .unwrap();
        assert!(!st.can_end());
        assert_eq!(st.lines_before, 1);
        assert!(run(
            &t,
            &g,
            1,
            &["[", "DEF", ":", "symbol", "=", "parse", "]\n["]
        )
        .is_none());
    }

    #[test]
    fn every_masked_token_advances_and_no_other_does() {
        let g = Grammar::core_and_code();
        let t = TokenTrie::new(toy_vocab());
        let st = run(&t, &g, 3, &["[", "DEF", ":"]).unwrap();
        let mut out = vec![0u8; t.vocab_size()];
        t.mask(&g, 3, &st, &mut out);
        for id in 0..t.vocab_size() as u32 {
            assert_eq!(
                out[id as usize] == 1,
                t.advance(&g, 3, &st, id).is_some(),
                "token {id}"
            );
        }
    }

    #[test]
    fn check_reports_valid_lint_and_glyph() {
        let g = Grammar::core_and_code();
        let v = check_stream(&g, "[DEF:symbol=parse_line:kind=fn]\n[TEST:runner=cargo]");
        assert_eq!(v["valid"], true);
        assert_eq!(v["lint_clean"], true);
        assert_eq!(v["intents"], serde_json::json!(["DEF", "TEST"]));
        let v = check_stream(&g, "[DEF:kind=fn]");
        assert_eq!(v["valid"], true);
        assert_eq!(v["lint_clean"], false);
        let v = check_stream(&g, "find parse_line");
        assert_eq!(v["valid"], false);
        assert_eq!(check_stream(&g, "")["valid"], false);
    }

    #[test]
    fn vocab_buffer_roundtrip() {
        let mut buf = Vec::new();
        for (id, s) in [(0u32, "ab"), (3, "c")] {
            buf.extend(id.to_le_bytes());
            buf.extend((s.len() as u16).to_le_bytes());
            buf.extend(s.as_bytes());
        }
        let v = parse_vocab(&buf).unwrap();
        assert_eq!(v, vec![b"ab".to_vec(), vec![], vec![], b"c".to_vec()]);
        assert!(parse_vocab(&buf[..buf.len() - 1]).is_none());
    }

    #[test]
    fn an_agreement_moves_a_glyph_and_refuses_a_clash() {
        let pack = r#"{"name": "shop", "intents": [{"name": "TILL", "glyph": "🧾", "doc": "x"}]}"#;
        let a = format!(
            r#"{{"name": "corner-shop", "doc": "x", "packs": [{pack}], "glyphs": {{"TILL": "💰"}}}}"#
        );
        let (ag, g) = agreement_grammar(&a).unwrap();
        assert_eq!(ag.name, "corner-shop");
        assert_eq!(g.intent("TILL").unwrap().1.glyph, Some("💰"));
        let search = Grammar::core().intent("SEARCH").unwrap().1.glyph.unwrap();
        let clash = format!(
            r#"{{"name": "x", "doc": "x", "packs": [{pack}], "glyphs": {{"TILL": "{search}"}}}}"#
        );
        assert!(agreement_grammar(&clash).unwrap_err().contains("glyph"));
        assert!(agreement_grammar(r#"{"name": "Bad Name", "doc": "x"}"#).is_err());
        assert!(agreement_grammar(r#"{"name": "x", "doc": "x", "colour": 1}"#).is_err());
    }

    /// Call a raw export with `text`, returning what it wrote (copied out
    /// before the next call).
    fn call(f: unsafe extern "C" fn(*const u8, usize) -> usize, text: &str) -> String {
        unsafe {
            let p = cr_alloc(text.len());
            std::slice::from_raw_parts_mut(p, text.len()).copy_from_slice(text.as_bytes());
            let n = f(p, text.len());
            cr_free(p, text.len());
            let q = cr_out_ptr();
            String::from_utf8_lossy(std::slice::from_raw_parts(q, n)).into_owned()
        }
    }

    #[test]
    fn the_session_rotates_by_position() {
        cr_set_grammar(2);
        let pack = r#"{"name": "shop", "intents": [{"name": "TILL", "glyph": "🧾", "doc": "x"}]}"#;
        let a = format!(
            r#"{{"name": "corner-shop", "doc": "x", "packs": [{pack}], "rotation": {{"block": 1}}}}"#
        );
        let r = call(cr_load_agreement, &a);
        assert!(
            r.contains("\"ok\":true") && r.contains("\"needs_key\":true"),
            "{r}"
        );
        // No key yet: writing is unchanged (the caller must ask for one).
        assert_eq!(call(cr_glyph_form, "[TILL]"), "[TILL]");
        let r = call(cr_set_rotation_key, "the key");
        assert!(r.contains("\"ok\":true"), "{r}");
        // The same intent at three positions turns: glyph form in, turned
        // glyph form out, and decode brings it back to ASCII.
        let canon = "[🧾]\n[🧾]\n[🧾]";
        let turned = call(cr_glyph_form, canon);
        assert!(turned.lines().count() == 3 && turned != canon, "{turned}");
        assert_eq!(call(cr_decode, &turned), "[TILL]\n[TILL]\n[TILL]");
        let c = call(cr_check, &turned);
        assert!(c.contains("\"valid\":true"), "{c}");
        // Another key reads it differently.
        call(cr_set_rotation_key, "another key");
        assert_ne!(call(cr_decode, &turned), "[TILL]\n[TILL]\n[TILL]");
        // Leaving the agreement drops the rotation.
        cr_set_grammar(2);
        assert_eq!(call(cr_decode, "🧾"), "🧾");
    }

    #[test]
    fn an_agreement_carries_pictures_and_patterns() {
        let pack = r#"{"name": "shop", "intents": [{"name": "TILL", "glyph": "🧾", "doc": "x"}]}"#;
        let a = format!(
            r#"{{"name": "corner-shop", "doc": "x", "packs": [{pack}],
                "pictures": {{"TILL": "pics/till.svg"}},
                "patterns": [{{"glyphs": "🧾🪙", "means": "a sale", "stream": "[TILL]"}}]}}"#
        );
        let (ag, _) = agreement_grammar(&a).unwrap();
        assert_eq!(
            ag.pictures,
            vec![("TILL".to_string(), "pics/till.svg".to_string())]
        );
        assert_eq!(ag.expand(" 🧾🪙\u{FE0F} "), "[TILL]");
        assert_eq!(ag.expand("[ASK:question=q]"), "[ASK:question=q]");
        // A picture for an intent no pack has, or of a type a browser can't draw.
        for bad in [
            format!(
                r#"{{"name": "x", "doc": "x", "packs": [{pack}], "pictures": {{"NOPE": "a.svg"}}}}"#
            ),
            format!(
                r#"{{"name": "x", "doc": "x", "packs": [{pack}], "pictures": {{"TILL": "a.txt"}}}}"#
            ),
            // A URL would make the page fetch from another host.
            format!(
                r#"{{"name": "x", "doc": "x", "packs": [{pack}], "pictures": {{"TILL": "https://tracker.example/x.png"}}}}"#
            ),
        ] {
            assert!(agreement_grammar(&bad).is_err(), "{bad}");
        }
        // A pattern that is an intent's own glyph, or whose stream is not clean.
        for bad in [
            format!(
                r#"{{"name": "x", "doc": "x", "packs": [{pack}], "patterns": [{{"glyphs": "🧾", "means": "x", "stream": "[TILL]"}}]}}"#
            ),
            format!(
                r#"{{"name": "x", "doc": "x", "packs": [{pack}], "patterns": [{{"glyphs": "🧾🪙", "means": "x", "stream": "[TILL:note=1]"}}]}}"#
            ),
        ] {
            assert!(agreement_grammar(&bad).is_err(), "{bad}");
        }
    }
}

//! Keyed rotation: a glyph's meaning depends on its position in the stream.
//!
//! The table `T` is the agreement's grammar in grammar order (core, code,
//! then packs in load order), restricted to intents that have a glyph. A
//! different pack set gives a different table, so it reads wrong too.
//!
//! The key turns `T`. For position `p` (rune lines and glyph-line entries,
//! counted from 0) and block size `B`:
//!
//! ```text
//! h    = fnv1a64(key)
//! b    = p / B
//! r(p) = splitmix64(h ^ b) mod n          (n = T.len())
//! ```
//!
//! Writing: the rune at table index `i`, position `p`, shows the glyph of
//! `T[(i + r(p)) mod n]`. Reading: a glyph at table index `j`, position `p`,
//! is `T[(j - r(p)) mod n]`. Agreed patterns turn the same way over the
//! pattern list.
//!
//! Rotation is obscurity, not security: the fields of a glyph-form line can
//! still give the rune away, and a rotor is breakable with samples. For
//! secrecy, encrypt the stream.

use crate::agreement::Pattern;
use crate::glyphs::bare;
use crate::Grammar;

/// The largest block size an agreement may set.
pub const MAX_BLOCK: u64 = 64;

/// 64-bit FNV-1a: the key's hash.
///
/// ```
/// use rune_grammar::rotation::fnv1a64;
/// assert_eq!(fnv1a64(""), 0xcbf2_9ce4_8422_2325);
/// assert_eq!(fnv1a64("a"), 0xaf63_dc4c_8601_ec8c);
/// assert_eq!(fnv1a64("foobar"), 0x8594_4171_f739_67e8);
/// ```
pub fn fnv1a64(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// splitmix64, one step: add the golden gamma, then mix.
///
/// ```
/// use rune_grammar::rotation::splitmix64;
/// assert_eq!(splitmix64(0), 0xe220_a839_7b1d_cdaf);
/// assert_eq!(splitmix64(0x9e37_79b9_7f4a_7c15), 0x6e78_9e6a_a1b9_65f4);
/// ```
pub fn splitmix64(x: u64) -> u64 {
    let z = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// A keyed rotation over an agreement's glyph table.
#[derive(Debug, Clone)]
pub struct Rotation {
    block: u64,
    key: u64,
    table: Vec<(&'static str, &'static str)>, // (intent, glyph), grammar order
}

impl Rotation {
    /// The rotation over `g`'s glyphs, with `block` and `key`.
    /// `block` is clamped to 1..=[`MAX_BLOCK`].
    pub fn new(g: &Grammar, block: u64, key: &str) -> Rotation {
        let table = g
            .intents()
            .filter_map(|(_, i)| i.glyph.map(|gl| (i.name, gl)))
            .collect();
        Rotation {
            block: block.clamp(1, MAX_BLOCK),
            key: fnv1a64(key),
            table,
        }
    }

    /// The table: intent and glyph, grammar order, only intents with a glyph.
    pub fn table(&self) -> &[(&'static str, &'static str)] {
        &self.table
    }

    /// How many intents have a glyph.
    pub fn len(&self) -> usize {
        self.table.len()
    }

    /// No intent has a glyph, so nothing turns.
    pub fn is_empty(&self) -> bool {
        self.table.is_empty()
    }

    /// The block size.
    pub fn block(&self) -> u64 {
        self.block
    }

    /// The key's hash (not the key).
    pub fn key_hash(&self) -> u64 {
        self.key
    }

    /// Change the key.
    pub fn set_key(&mut self, key: &str) {
        self.key = fnv1a64(key);
    }

    /// The raw mixer output for a position: `splitmix64(h ^ (p / B))`.
    pub fn seed(&self, position: usize) -> u64 {
        splitmix64(self.key ^ (position as u64 / self.block))
    }

    /// Turn `index` in a ring of `n` by `r(p)`, forward (writing) or back
    /// (reading).
    pub fn turn(&self, position: usize, index: usize, n: usize, back: bool) -> usize {
        if n == 0 {
            return index;
        }
        let r = (self.seed(position) % n as u64) as usize;
        if back {
            (index + n - r) % n
        } else {
            (index + r) % n
        }
    }

    /// `r(p)` over the glyph table.
    pub fn offset(&self, position: usize) -> usize {
        self.turn(position, 0, self.table.len(), false)
    }

    /// The table index of `intent`, if it has a glyph.
    pub fn intent_index(&self, intent: &str) -> Option<usize> {
        self.table.iter().position(|(i, _)| *i == intent)
    }

    /// The table index of `glyph` (U+FE0F ignored), if the table has it.
    pub fn glyph_index(&self, glyph: &str) -> Option<usize> {
        let want = bare(glyph);
        self.table.iter().position(|(_, gl)| bare(gl) == want)
    }

    /// The intent whose glyph starts `s`, and the glyph's length in bytes:
    /// the same longest match `from_glyphs` does, over the table.
    fn glyph_at(&self, s: &str) -> Option<(usize, usize)> {
        let mut best: Option<(usize, usize)> = None;
        for (i, (_, glyph)) in self.table.iter().enumerate() {
            let b = bare(glyph);
            if let Some(rest) = s.strip_prefix(b) {
                let len = b.len()
                    + if rest.starts_with('\u{FE0F}') {
                        '\u{FE0F}'.len_utf8()
                    } else {
                        0
                    };
                let longer = match best {
                    None => true,
                    Some((_, l)) => len > l,
                };
                if longer {
                    best = Some((i, len));
                }
            }
        }
        best
    }

    /// Read a stream back to ASCII: a pattern line turns back to its pattern
    /// (and expands to its stream), a glyph-form line's glyph turns back to
    /// its intent name. Other lines pass through, and every non-blank line is
    /// one position.
    pub fn decode_stream(&self, patterns: &[Pattern], text: &str) -> String {
        self.walk(patterns, text, true)
    }

    /// Write a stream in canonical glyph form (`[GLYPH:...]` lines) turned
    /// forward. Every non-blank line is one position.
    pub fn encode_glyphs(&self, text: &str) -> String {
        self.walk(&[], text, false)
    }

    /// Write pattern lines turned forward: pattern `k` at position `p` shows
    /// as pattern `(k + r(p)) mod m`.
    pub fn encode_patterns(&self, patterns: &[Pattern], text: &str) -> String {
        self.walk(patterns, text, false)
    }

    fn walk(&self, patterns: &[Pattern], text: &str, back: bool) -> String {
        let mut out: Vec<String> = Vec::new();
        let mut p = 0usize;
        for line in text.lines() {
            if line.trim().is_empty() {
                out.push(line.to_string());
                continue;
            }
            if !patterns.is_empty() {
                let t = line.trim();
                let want = Pattern::bare(t);
                if let Some(k) = patterns
                    .iter()
                    .position(|x| Pattern::bare(&x.glyphs) == want)
                {
                    let k = self.turn(p, k, patterns.len(), back);
                    if back {
                        out.extend(patterns[k].stream.lines().map(str::to_string));
                    } else {
                        out.push(patterns[k].glyphs.clone());
                    }
                    p += 1;
                    continue;
                }
            }
            let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
            let (lead, rest) = line.split_at(indent);
            if let Some(r) = rest.strip_prefix('[') {
                if let Some((j, len)) = self.glyph_at(r) {
                    let i = self.turn(p, j, self.table.len(), back);
                    let entry = if back {
                        self.table[i].0
                    } else {
                        self.table[i].1
                    };
                    out.push(format!("{lead}[{entry}{}", &r[len..]));
                    p += 1;
                    continue;
                }
            }
            out.push(line.to_string());
            p += 1;
        }
        let mut s = out.join("\n");
        if text.ends_with('\n') && !s.is_empty() {
            s.push('\n');
        }
        s
    }

    /// Write a glyph line (`A → B → C`) turned forward: each entry is one
    /// position.
    pub fn encode_line(&self, line: &str) -> String {
        line.split(" → ")
            .enumerate()
            .map(|(p, entry)| {
                let t = entry.trim();
                match self.glyph_index(t) {
                    Some(j) => self.table[self.turn(p, j, self.table.len(), false)].1,
                    None => t,
                }
            })
            .collect::<Vec<_>>()
            .join(" → ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{from_glyphs, to_glyphs, Grammar, Op};

    fn ops(g: &Grammar, n: usize) -> Vec<Op> {
        // A deterministic LCG picks intents and params: every intent shows up,
        // and the stream is long enough that positions matter.
        let mut seed = 7u64;
        let mut next = || {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            seed
        };
        let specs: Vec<&str> = g.intents().map(|(_, s)| s.name).collect();
        (0..n)
            .map(|_| Op {
                intent: specs[(next() as usize) % specs.len()].to_string(),
                params: vec![
                    (format!("k{}", next() % 5), format!("v{}", next() % 9)),
                    (format!("j{}", next() % 3), format!("w{}", next() % 4)),
                ],
            })
            .collect()
    }

    fn texts(g: &Grammar, ops: &[Op]) -> (String, String) {
        let ascii = ops
            .iter()
            .map(Op::to_compact)
            .collect::<Vec<_>>()
            .join("\n");
        let canon = ops
            .iter()
            .map(|o| to_glyphs(g, o).unwrap())
            .collect::<Vec<_>>()
            .join("\n");
        (ascii, canon)
    }

    #[test]
    fn a_stream_round_trips() {
        let g = Grammar::core_and_code();
        let r = Rotation::new(&g, 1, "correct horse");
        let ops = ops(&g, 40);
        let (ascii, canon) = texts(&g, &ops);
        let turned = r.encode_glyphs(&canon);
        assert_ne!(turned, canon, "no glyph moved");
        let back = r.decode_stream(&[], &turned);
        assert_eq!(back, ascii);
        assert_eq!(from_glyphs(&g, &back), ascii);
        // Every intent on its own, too.
        for (_, s) in g.intents() {
            let op = Op {
                intent: s.name.to_string(),
                params: vec![],
            };
            let turned = r.encode_glyphs(&to_glyphs(&g, &op).unwrap());
            assert_eq!(r.decode_stream(&[], &turned), op.to_compact(), "{}", s.name);
        }
    }

    #[test]
    fn a_wrong_key_reads_differently() {
        let g = Grammar::core_and_code();
        let right = Rotation::new(&g, 1, "the agreed key");
        let wrong = Rotation::new(&g, 1, "another key");
        let ops = ops(&g, 40);
        let (_, canon) = texts(&g, &ops);
        let turned = right.encode_glyphs(&canon);
        assert_ne!(wrong.decode_stream(&[], &turned), canon);
    }

    #[test]
    fn one_intent_two_positions_usually_two_glyphs() {
        let g = Grammar::core_and_code();
        let r = Rotation::new(&g, 1, "rune");
        let i = r.intent_index("SEARCH").unwrap();
        let p1 = (1..64).find(|p| r.offset(*p) != r.offset(0)).unwrap();
        let shown = |p: usize| r.table()[r.turn(p, i, r.len(), false)].1;
        assert_ne!(shown(0), shown(p1));
    }

    #[test]
    fn a_block_keeps_its_rotation() {
        let g = Grammar::core_and_code();
        let r = Rotation::new(&g, 4, "rune");
        for p in 0..4 {
            assert_eq!(r.offset(p), r.offset(0), "position {p}");
            assert_eq!(r.offset(4 + p), r.offset(4), "position {}", 4 + p);
        }
        assert!((4..256).any(|p| r.offset(p) != r.offset(0)));
        // The block size is clamped to 1..=MAX_BLOCK.
        assert_eq!(Rotation::new(&g, 0, "k").block(), 1);
        assert_eq!(Rotation::new(&g, 1000, "k").block(), MAX_BLOCK);
    }

    #[test]
    fn patterns_turn_and_turn_back() {
        let g = Grammar::core_and_code();
        let r = Rotation::new(&g, 2, "rune");
        let patterns = vec![
            Pattern {
                glyphs: "🌱💰".into(),
                means: "growth".into(),
                stream: "[SEARCH:target=growth]".into(),
            },
            Pattern {
                glyphs: "🦐🌻".into(),
                means: "lunch".into(),
                stream: "[RECALL:key=lunch]".into(),
            },
        ];
        for p in 0..8 {
            for k in 0..patterns.len() {
                let shown = r.turn(p, k, patterns.len(), false);
                assert_eq!(r.turn(p, shown, patterns.len(), true), k);
            }
        }
        let text = "🌱💰\n🦐🌻";
        let shown = r.encode_patterns(&patterns, text);
        assert_ne!(shown, text);
        assert_eq!(
            r.decode_stream(&patterns, &shown),
            "[SEARCH:target=growth]\n[RECALL:key=lunch]"
        );
    }

    #[test]
    fn a_glyph_line_turns_by_entry() {
        let g = Grammar::core_and_code();
        let r = Rotation::new(&g, 1, "rune");
        let line = "✅️ → 📍️ → ⚡️";
        let turned = r.encode_line(line);
        let entries: Vec<&str> = turned.split(" → ").collect();
        assert_eq!(entries.len(), 3);
        // Entry k is the forward turn of the original entry at position k.
        for (p, want) in ["✅️", "📍️", "⚡️"].iter().enumerate() {
            let j = r.glyph_index(want).unwrap();
            assert_eq!(entries[p], r.table()[r.turn(p, j, r.len(), false)].1);
        }
    }
}

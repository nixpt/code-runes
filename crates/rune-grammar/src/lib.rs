//! Rune compact-stream grammar.
//!
//! A rune is one operation on one line: `[INTENT:key=value:key=value]`.
//! A stream is rune lines joined by `\n`. One table ([`spec`]) says which
//! intents exist, which keys each may carry and in what order, and what a
//! value may contain. Everything here reads that table:
//!
//! - [`parse_line`] / [`parse_stream`]: the validator (strict parser). Each
//!   fixed key at most once; list keys `stem0`, `stem1`, ... in sequence.
//! - [`Op::to_compact`] / [`encode`]: the writer, canonical field order.
//! - [`Fsm`]: a byte-level automaton that admits exactly what
//!   [`parse_line`] accepts, for grammar-confined decoding.
//! - [`lint`]: canonical-form checks above the grammar (order, required
//!   fields, typed values).
//! - [`glyph_line`]: the human-readable intent sequence.
//!
//! ```
//! use rune_grammar::{encode, parse_line, FieldValue, Grammar};
//!
//! let g = Grammar::core();
//! let op = encode(&g, "SEARCH", &[("target", FieldValue::one("coffee shop"))]).unwrap();
//! assert_eq!(op.to_compact(), "[SEARCH:target=coffee shop]");
//! assert_eq!(parse_line(&g, "[SEARCH:target=coffee shop]").unwrap(), op);
//! assert!(rune_grammar::Fsm::accepts(&g, "[SEARCH:target=coffee shop]"));
//! ```

#![warn(missing_docs)]

// The README's Rust example runs as a doctest.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeDoctests;

pub mod agreement;
pub mod codec;
pub mod economy;
pub mod envelope;
pub mod explain;
pub mod fsm;
pub mod gbnf;
pub mod glyphs;
pub mod packfile;
pub mod spec;

pub use codec::{
    encode, glyph_line, lint, parse_line, parse_stream, EncodeError, FieldValue, Lint, Op,
    ParseError,
};
pub use economy::{economy, over_budget, Budget, Note};
pub use envelope::{chain_confidence, Envelope, EnvelopeError, Sender};
pub use explain::{explain, explain_stream, Explained};
pub use fsm::Fsm;
pub use gbnf::{to_gbnf, to_lark, ExportError, ExportOptions};
pub use glyphs::{expand_typed, from_glyphs, to_glyphs, typed_glyph};
pub use packfile::{load_pack, load_pack_value, pack_clashes, reglyph, Clash, PackError};
pub use spec::{
    Field, IntentSpec, Kind, Pack, Role, ValueClass, CODE, CODE_TOKEN_MAX, CORE, MAX_PARAMS,
};

/// The set of packs a stream may use. Intent names are unique across packs.
#[derive(Debug, Clone, Copy)]
pub struct Grammar {
    packs: &'static [&'static Pack],
}

static CORE_ONLY: [&Pack; 1] = [&CORE];
static CORE_AND_CODE: [&Pack; 2] = [&CORE, &CODE];
static CODE_ONLY: [&Pack; 1] = [&CODE];

impl Grammar {
    /// The 11 core intents only. This grammar is byte-compatible with
    /// existing single-op rune decoders.
    pub fn core() -> Self {
        Grammar { packs: &CORE_ONLY }
    }

    /// The coding pack only.
    pub fn code() -> Self {
        Grammar { packs: &CODE_ONLY }
    }

    /// Core plus the coding pack.
    pub fn core_and_code() -> Self {
        Grammar {
            packs: &CORE_AND_CODE,
        }
    }

    /// A grammar over any static set of packs.
    pub fn new(packs: &'static [&'static Pack]) -> Self {
        Grammar { packs }
    }

    /// This grammar plus `extra` packs (from [`load_pack`]), after checking
    /// that pack names, intent names and glyphs stay unique and that no
    /// intent name is a prefix of another. With no extra packs it returns
    /// `self` unchanged; otherwise the combined pack list lives for the rest
    /// of the process, so build each combination once.
    pub fn with_packs(self, extra: &[&'static Pack]) -> Result<Self, PackError> {
        if extra.is_empty() {
            return Ok(self);
        }
        let all: Vec<&'static Pack> = self
            .packs
            .iter()
            .copied()
            .chain(extra.iter().copied())
            .collect();
        packfile::check_names(&all)?;
        Ok(Grammar {
            packs: Box::leak(all.into_boxed_slice()),
        })
    }

    /// A grammar over exactly `packs`, after the same checks as
    /// [`Grammar::with_packs`]. Use it for an agreement, whose packs may be
    /// re-glyphed copies of core and code (see [`reglyph`]).
    pub fn from_packs(packs: Vec<&'static Pack>) -> Result<Self, PackError> {
        packfile::check_names(&packs)?;
        Ok(Grammar {
            packs: Box::leak(packs.into_boxed_slice()),
        })
    }

    /// The packs, in lookup order.
    pub fn packs(&self) -> &'static [&'static Pack] {
        self.packs
    }

    /// Look up an intent by exact (uppercase) name.
    pub fn intent(&self, name: &str) -> Option<(&'static Pack, &'static IntentSpec)> {
        self.packs
            .iter()
            .flat_map(|p| p.intents.iter().map(move |i| (*p, i)))
            .find(|(_, i)| i.name == name)
    }

    /// Every intent, pack order then table order.
    pub fn intents(&self) -> impl Iterator<Item = (&'static Pack, &'static IntentSpec)> {
        self.packs
            .iter()
            .flat_map(|p| p.intents.iter().map(move |i| (*p, i)))
    }

    /// The whole grammar as data, for vendoring into decoders and for docs.
    ///
    /// `fixed` and `stems` per intent are the key-set columns a decoder
    /// needs; `fields` keeps canonical order, required flags and kinds.
    pub fn to_json(&self) -> serde_json::Value {
        let packs: Vec<serde_json::Value> = self
            .packs
            .iter()
            .map(|p| {
                let intents: Vec<serde_json::Value> = p
                    .intents
                    .iter()
                    .map(|i| {
                        serde_json::json!({
                            "name": i.name,
                            "glyph": i.glyph,
                            "role": i.role,
                            "doc": i.doc,
                            "fixed": i.fixed_keys(),
                            "stems": i.stems(),
                            "fields": i.fields,
                        })
                    })
                    .collect();
                serde_json::json!({
                    "name": p.name,
                    "values": p.values,
                    "typed": p.typed,
                    "intents": intents,
                })
            })
            .collect();
        serde_json::json!({
            "format": "[INTENT:key=value:key=value]",
            "max_params": MAX_PARAMS,
            "leading_whitespace": "spaces and tabs before '[' are allowed",
            "packs": packs,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eleven_core_intents_in_canonical_order() {
        let names: Vec<_> = CORE.intents.iter().map(|i| i.name).collect();
        assert_eq!(
            names,
            [
                "SEARCH",
                "PLAN",
                "REASON",
                "COMPARE",
                "VERIFY",
                "REFLECT",
                "RECALL",
                "CREATE",
                "EXECUTE",
                "ASK",
                "SUMMARIZE"
            ]
        );
    }

    #[test]
    fn names_are_unique_and_prefix_free_across_packs() {
        let g = Grammar::core_and_code();
        let names: Vec<_> = g.intents().map(|(_, i)| i.name).collect();
        for a in &names {
            assert!(a.bytes().all(|b| b.is_ascii_uppercase()), "{a}");
            for b in &names {
                if a != b {
                    assert!(!b.starts_with(a), "{a} is a prefix of {b}");
                }
            }
        }
    }

    #[test]
    fn keys_are_unambiguous_within_an_intent() {
        for (_, i) in Grammar::core_and_code().intents() {
            let keys: Vec<_> = i.fields.iter().map(|f| f.key()).collect();
            for (x, a) in keys.iter().enumerate() {
                assert!(
                    a.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'),
                    "{a}"
                );
                for b in keys.iter().skip(x + 1) {
                    assert_ne!(a, b, "{} repeats key {a}", i.name);
                }
            }
            assert!(i.fields.len() <= MAX_PARAMS as usize);
        }
    }

    #[test]
    fn core_key_sets_match_the_vendored_decoder_table() {
        // The (fixed, stems) columns grammar-confined decoders vendor.
        let expected: &[(&str, &[&str], &[&str])] = &[
            ("SEARCH", &["target", "constraint"], &[]),
            ("PLAN", &["goal"], &["step"]),
            ("REASON", &["method"], &["premise"]),
            ("COMPARE", &[], &["subject", "criterion"]),
            ("VERIFY", &["claim"], &["evidence"]),
            ("REFLECT", &["subject", "question"], &[]),
            ("RECALL", &["key", "context"], &[]),
            ("CREATE", &["pattern"], &["constraint"]),
            ("EXECUTE", &["task", "async"], &[]),
            ("ASK", &["question", "scope"], &[]),
            ("SUMMARIZE", &["focus"], &["input"]),
        ];
        for (i, (name, fixed, stems)) in CORE.intents.iter().zip(expected) {
            assert_eq!(i.name, *name);
            assert_eq!(i.fixed_keys(), *fixed, "{name}");
            assert_eq!(i.stems(), *stems, "{name}");
        }
    }
}

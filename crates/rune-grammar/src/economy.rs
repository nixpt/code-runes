//! Economy: say the least that carries the meaning.
//!
//! The grammar decides what a rune may look like, not how much a message
//! says. [`economy`] looks at a whole stream and reports what costs tokens
//! without adding meaning: a value that has grown into a sentence, the same
//! rune twice, or a stream past its length. The findings are notes: they
//! never make a stream invalid. Only an explicit [`Budget::max_runes`] is a
//! limit, and [`over_budget`] says when a stream breaks it.

use crate::codec::{decode_value, Op};
use crate::spec::Kind;
use crate::Grammar;

/// Free-text values longer than this many characters get a note.
pub const LONG_VALUE_CHARS: usize = 60;
/// Streams longer than this many runes get a note.
pub const LONG_STREAM_RUNES: usize = 8;

/// Limits a caller sets on one stream.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Budget {
    /// The most runes the stream may hold; `None` means no limit.
    pub max_runes: Option<usize>,
}

/// One economy finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// 1-based index of the rune in the stream, or `None` for the stream.
    pub rune: Option<usize>,
    /// What costs tokens, in plain words.
    pub message: String,
}

/// Economy notes for a parsed stream (`ops` in stream order).
///
/// - a free-text value over [`LONG_VALUE_CHARS`] characters (paths, spans
///   and closed sets are exempt: their length is not a choice);
/// - a rune identical to an earlier one;
/// - a stream over [`LONG_STREAM_RUNES`] runes, or over the budget.
pub fn economy(g: &Grammar, ops: &[Op], budget: Budget) -> Vec<Note> {
    let mut out = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        let n = i + 1;
        if let Some(prev) = ops[..i].iter().position(|p| p == op) {
            out.push(Note {
                rune: Some(n),
                message: format!("same rune as rune {}; say it once", prev + 1),
            });
        }
        let Some((pack, spec)) = g.intent(&op.intent) else {
            continue;
        };
        for (k, v) in &op.params {
            let Some((fi, _)) = spec.field_for_key(k) else {
                continue;
            };
            if spec.fields[fi].kind() != Kind::Any {
                continue;
            }
            let chars = decode_value(pack, v)
                .map(|d| d.chars().count())
                .unwrap_or_else(|_| v.chars().count());
            if chars > LONG_VALUE_CHARS {
                out.push(Note {
                    rune: Some(n),
                    message: format!(
                        "{k} is {chars} characters (over {LONG_VALUE_CHARS}); name the fact, put detail in a file and point to it"
                    ),
                });
            }
        }
    }
    match budget.max_runes {
        Some(max) if ops.len() > max => out.push(Note {
            rune: None,
            message: format!("{} runes, over the budget of {max}", ops.len()),
        }),
        None if ops.len() > LONG_STREAM_RUNES => out.push(Note {
            rune: None,
            message: format!(
                "{} runes (over {LONG_STREAM_RUNES}); could fewer carry the same meaning?",
                ops.len()
            ),
        }),
        _ => {}
    }
    out
}

/// True when `ops` breaks the budget's rune limit.
pub fn over_budget(ops: &[Op], budget: Budget) -> bool {
    budget.max_runes.is_some_and(|m| ops.len() > m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::parse_line;

    fn ops(lines: &[&str]) -> Vec<Op> {
        let g = Grammar::core_and_code();
        lines.iter().map(|l| parse_line(&g, l).unwrap()).collect()
    }

    fn notes(lines: &[&str], budget: Budget) -> Vec<Note> {
        economy(&Grammar::core_and_code(), &ops(lines), budget)
    }

    #[test]
    fn a_short_stream_has_no_notes() {
        let n = notes(
            &[
                "[DEF:symbol=parse_line:kind=fn]",
                "[REFS:symbol=parse_line]",
            ],
            Budget::default(),
        );
        assert!(n.is_empty(), "{n:?}");
    }

    #[test]
    fn long_free_text_value_is_noted() {
        let long = "x".repeat(LONG_VALUE_CHARS + 1);
        let n = notes(&[&format!("[VERIFY:claim={long}]")], Budget::default());
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].rune, Some(1));
        assert!(n[0].message.starts_with("claim is 61 characters"), "{n:?}");
        // Exactly at the limit is fine.
        let ok = "x".repeat(LONG_VALUE_CHARS);
        assert!(notes(&[&format!("[VERIFY:claim={ok}]")], Budget::default()).is_empty());
    }

    #[test]
    fn percent_escapes_count_as_one_character() {
        // 30 spaces written as %20 are 90 wire bytes but 30 characters.
        let v = "%20".repeat(30);
        assert!(notes(&[&format!("[GREP:pattern=a{v}b]")], Budget::default()).is_empty());
    }

    #[test]
    fn paths_and_spans_are_exempt() {
        let p = format!("{}/lib.rs", "deep/".repeat(15));
        assert!(notes(&[&format!("[READ:span0={p}#1-9]")], Budget::default()).is_empty());
        assert!(notes(&[&format!("[OUTLINE:path0={p}]")], Budget::default()).is_empty());
    }

    #[test]
    fn repeated_rune_is_noted_once_per_repeat() {
        let n = notes(
            &[
                "[ASK:question=go]",
                "[ASK:question=stop]",
                "[ASK:question=go]",
            ],
            Budget::default(),
        );
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].rune, Some(3));
        assert!(n[0].message.contains("rune 1"));
    }

    #[test]
    fn long_stream_and_budget() {
        let lines: Vec<String> = (0..9).map(|i| format!("[ASK:question=q{i}]")).collect();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let n = notes(&refs, Budget::default());
        assert_eq!(n.len(), 1);
        assert!(n[0].rune.is_none() && n[0].message.starts_with("9 runes (over 8)"));

        let b = Budget { max_runes: Some(3) };
        let n = notes(&refs, b);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].message, "9 runes, over the budget of 3");
        assert!(over_budget(&ops(&refs), b));
        assert!(!over_budget(&ops(&refs[..3]), b));
        assert!(!over_budget(&ops(&refs), Budget::default()));
        // A budget above the soft limit replaces it.
        assert!(notes(
            &refs,
            Budget {
                max_runes: Some(12)
            }
        )
        .is_empty());
    }
}

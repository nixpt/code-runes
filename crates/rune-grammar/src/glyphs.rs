//! The glyph form of a rune: the intent's glyph in place of its name, the
//! fields unchanged.
//!
//! ```text
//! [SEARCH:target=coffee_shop]   <->   [🔍️:target=coffee_shop]
//! ```
//!
//! The glyph form is a display and typing layer over the ASCII compact
//! stream, which stays the only format the grammar, the FSM and the
//! executor read. [`to_glyphs`] writes it; [`from_glyphs`] turns it back
//! into the ASCII stream, byte for byte. Keys and values stay ASCII on
//! purpose: an emoji costs a tokenizer two to four tokens where an intent
//! name costs one or two, so a glyph key would make every rune longer.
//!
//! A glyph is matched with or without its trailing U+FE0F variation
//! selector, so a glyph typed from an emoji keyboard that drops it still
//! reads. Intents without a glyph keep their name in the glyph form.

use crate::codec::Op;
use crate::Grammar;

const VS16: char = '\u{FE0F}';

pub(crate) fn bare(glyph: &str) -> &str {
    glyph.trim_end_matches(VS16)
}

/// The glyph form of one op: `[glyph:key=value...]`. An intent with no
/// glyph keeps its name. Returns `None` when the intent is not in `g`.
///
/// ```
/// use rune_grammar::{parse_line, to_glyphs, Grammar};
///
/// let g = Grammar::core_and_code();
/// let op = parse_line(&g, "[DEF:symbol=parse_line:kind=fn]").unwrap();
/// assert_eq!(to_glyphs(&g, &op).unwrap(), "[\u{1F4CD}\u{FE0F}:symbol=parse_line:kind=fn]");
/// ```
pub fn to_glyphs(g: &Grammar, op: &Op) -> Option<String> {
    let (_, spec) = g.intent(&op.intent)?;
    let compact = op.to_compact();
    Some(match spec.glyph {
        Some(glyph) => format!("[{glyph}{}", &compact[1 + op.intent.len()..]),
        None => compact,
    })
}

/// The intent whose glyph starts `s`, and the glyph's length in bytes
/// (including a trailing U+FE0F when present).
fn glyph_at(g: &Grammar, s: &str) -> Option<(&'static str, usize)> {
    let mut best: Option<(&'static str, usize)> = None;
    for (_, spec) in g.intents() {
        let Some(glyph) = spec.glyph else { continue };
        let b = bare(glyph);
        if let Some(rest) = s.strip_prefix(b) {
            let mut len = b.len();
            if rest.starts_with(VS16) {
                len += VS16.len_utf8();
            }
            // Longest match wins, so a glyph that is a prefix of another
            // cannot shadow it.
            let longer = match best {
                None => true,
                Some((_, l)) => len > l,
            };
            if longer {
                best = Some((spec.name, len));
            }
        }
    }
    best
}

/// Turn a stream in glyph form (or mixed with ASCII lines) back into the
/// ASCII compact stream. Each line that starts, after optional spaces or
/// tabs, with `[` followed by a known glyph gets the intent name in its
/// place; every other line is passed through unchanged, so the result
/// can go straight to [`crate::parse_stream`], which reports anything
/// still wrong. Line endings are kept.
///
/// ```
/// use rune_grammar::{from_glyphs, Grammar};
///
/// let g = Grammar::core_and_code();
/// assert_eq!(
///     from_glyphs(&g, "[\u{1F50D}:target=docs]\n[VERIFY:claim=ok]"),
///     "[SEARCH:target=docs]\n[VERIFY:claim=ok]"
/// );
/// ```
pub fn from_glyphs(g: &Grammar, text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
        let (lead, rest) = line.split_at(indent);
        match rest
            .strip_prefix('[')
            .and_then(|r| glyph_at(g, r).map(|m| (r, m)))
        {
            Some((r, (name, len))) => {
                out.push_str(lead);
                out.push('[');
                out.push_str(name);
                out.push_str(&r[len..]);
            }
            None => out.push_str(line),
        }
    }
    out
}

/// The glyph a typed stand-in names, for people who cannot type or see
/// emoji: a shortcode `:name:` (an intent name in any case, so `:verify:`
/// is ✅️) or a codepoint written `0x1F44D`, `0x0001F44D` or `U+1F44D`.
/// A codepoint may name any character that is not a control character;
/// a shortcode only names an intent that has a glyph.
///
/// ```
/// use rune_grammar::{typed_glyph, Grammar};
///
/// let g = Grammar::core_and_code();
/// assert_eq!(typed_glyph(&g, ":search:").as_deref(), Some("\u{1F50D}\u{FE0F}"));
/// assert_eq!(typed_glyph(&g, "0x0001F44D").as_deref(), Some("\u{1F44D}"));
/// assert_eq!(typed_glyph(&g, "U+1F44D").as_deref(), Some("\u{1F44D}"));
/// assert_eq!(typed_glyph(&g, "hello"), None);
/// ```
pub fn typed_glyph(g: &Grammar, token: &str) -> Option<String> {
    if let Some(name) = token
        .strip_prefix(':')
        .and_then(|t| t.strip_suffix(':'))
        .filter(|n| !n.is_empty())
    {
        let (_, spec) = g.intent(&name.to_ascii_uppercase())?;
        return spec.glyph.map(str::to_string);
    }
    let hex = token
        .strip_prefix("0x")
        .or_else(|| token.strip_prefix("0X"))
        .or_else(|| token.strip_prefix("U+"))
        .or_else(|| token.strip_prefix("u+"))?;
    if hex.is_empty() || hex.len() > 8 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let c = char::from_u32(u32::from_str_radix(hex, 16).ok()?)?;
    (!c.is_control()).then(|| c.to_string())
}

/// Replace every whitespace-separated token that [`typed_glyph`] knows
/// with its glyph. Other text, whitespace and line endings are kept, and a
/// token inside a rune (between `[` and `]`) is never a whole token, so
/// rune values are left alone.
///
/// ```
/// use rune_grammar::{expand_typed, Grammar};
///
/// let g = Grammar::core_and_code();
/// assert_eq!(expand_typed(&g, "U+1F44D"), "\u{1F44D}");
/// assert_eq!(expand_typed(&g, ":verify: then :execute:\n"), "\u{2705}\u{FE0F} then \u{26A1}\u{FE0F}\n");
/// assert_eq!(expand_typed(&g, "[GREP:pattern=0x1F44D]"), "[GREP:pattern=0x1F44D]");
/// ```
pub fn expand_typed(g: &Grammar, text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut token = String::new();
    let flush = |token: &mut String, out: &mut String| {
        match typed_glyph(g, token) {
            Some(glyph) => out.push_str(&glyph),
            None => out.push_str(token),
        }
        token.clear();
    };
    for c in text.chars() {
        if c.is_whitespace() {
            flush(&mut token, &mut out);
            out.push(c);
        } else {
            token.push(c);
        }
    }
    flush(&mut token, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse_line, parse_stream};

    #[test]
    fn every_intent_round_trips() {
        let g = Grammar::core_and_code();
        for (_, spec) in g.intents() {
            let op = Op {
                intent: spec.name.to_string(),
                params: vec![("k".into(), "v".into())],
            };
            let glyph = to_glyphs(&g, &op).unwrap();
            assert_eq!(from_glyphs(&g, &glyph), op.to_compact(), "{}", spec.name);
            if let Some(gl) = spec.glyph {
                assert!(glyph.starts_with(&format!("[{gl}:")), "{glyph}");
                // Without the variation selector it still reads.
                let stripped = glyph.replace(VS16, "");
                assert_eq!(
                    from_glyphs(&g, &stripped),
                    op.to_compact(),
                    "{} bare",
                    spec.name
                );
            }
        }
    }

    #[test]
    fn typed_stand_ins() {
        let g = Grammar::core_and_code();
        for (_, spec) in g.intents() {
            let code = format!(":{}:", spec.name.to_ascii_lowercase());
            assert_eq!(typed_glyph(&g, &code).as_deref(), spec.glyph, "{code}");
        }
        assert_eq!(typed_glyph(&g, ":DEF:"), typed_glyph(&g, ":def:"));
        assert_eq!(typed_glyph(&g, ":nope:"), None);
        assert_eq!(typed_glyph(&g, "::"), None);
        assert_eq!(typed_glyph(&g, "0x"), None);
        assert_eq!(typed_glyph(&g, "0x7"), None); // a control character
        assert_eq!(typed_glyph(&g, "0xD800"), None); // a surrogate is not a char
        assert_eq!(typed_glyph(&g, "0x110000"), None);
        assert_eq!(typed_glyph(&g, "0x1F44DZ"), None);
        assert_eq!(typed_glyph(&g, "0x0001F44D0"), None); // 9 digits
                                                          // Expansion keeps everything that is not a whole stand-in.
        assert_eq!(
            expand_typed(&g, "  0x1F44D\t:ask:  "),
            "  \u{1F44D}\t\u{2753}  "
        );
        assert_eq!(expand_typed(&g, "see 0x1F44Dx"), "see 0x1F44Dx");
        // A typed glyph rune reads back as ASCII.
        assert_eq!(
            from_glyphs(&g, &expand_typed(&g, ":search:")),
            "\u{1F50D}\u{FE0F}"
        );
    }

    #[test]
    fn glyphs_are_unique_and_never_prefixes() {
        let g = Grammar::core_and_code();
        let all: Vec<(&str, &str)> = g
            .intents()
            .filter_map(|(_, s)| s.glyph.map(|gl| (s.name, bare(gl))))
            .collect();
        for (i, (a, ga)) in all.iter().enumerate() {
            for (b, gb) in &all[i + 1..] {
                assert_ne!(ga, gb, "{a} and {b} share a glyph");
                assert!(!ga.starts_with(gb) && !gb.starts_with(ga), "{a}/{b}");
            }
        }
    }

    #[test]
    fn stream_keeps_indent_ascii_lines_and_endings() {
        let g = Grammar::core_and_code();
        let ascii = "  [DEF:symbol=a]\r\n[READ:span0=src/lib.rs#1-9]\n\nnot a rune\n[\u{2705}\u{FE0F}:claim=ok]";
        let back = from_glyphs(&g, ascii);
        assert_eq!(
            back,
            "  [DEF:symbol=a]\r\n[READ:span0=src/lib.rs#1-9]\n\nnot a rune\n[VERIFY:claim=ok]"
        );
    }

    #[test]
    fn unknown_glyph_is_left_for_the_parser() {
        let g = Grammar::core_and_code();
        let back = from_glyphs(&g, "[\u{1F600}:target=x]");
        assert_eq!(back, "[\u{1F600}:target=x]");
        assert!(parse_stream(&g, &back)[0].1.is_err());
    }

    #[test]
    fn values_are_untouched() {
        let g = Grammar::core_and_code();
        let line = "[SEARCH:target=find \u{1F50D}\u{FE0F} in text]";
        let op = parse_line(&g, line).unwrap();
        let glyph = to_glyphs(&g, &op).unwrap();
        assert_eq!(from_glyphs(&g, &glyph), line);
    }
}

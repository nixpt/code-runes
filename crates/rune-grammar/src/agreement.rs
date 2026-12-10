//! Agreements: what two sides settle on before a glyph means anything.
//!
//! A glyph has no meaning of its own. An agreement writes one down: which
//! packs are in force, which glyph stands for which intent, which picture
//! draws a glyph, and which glyph *pattern* stands for a whole rune stream.
//! Inside one agreement a glyph or pattern has exactly one meaning; between
//! agreements the same glyph may mean different things.
//!
//! None of this is a Unicode assignment. The file is a private agreement,
//! enforced by the code here and the fonts and files that go with it, and
//! nothing outside that agreement can read it.
//!
//! This module holds the shared part: the file's shape, the checks that need
//! the grammar in force, and pattern expansion. Reading files (packs,
//! pictures) is the caller's job, since a page has no filesystem.

use serde_json::Value;

use crate::{lint, parse_stream, Grammar};

/// The most bytes a glyph may take (the same limit a pack's glyph has).
pub const GLYPH_MAX: usize = 32;

/// The variation selector a glyph is compared without: 🔍 and 🔍️ are one glyph.
pub const VARIATION: char = '\u{FE0F}';

/// One agreed glyph sequence and the rune stream it stands for.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pattern {
    /// The glyph sequence that is written, e.g. `🌱💰`.
    pub glyphs: String,
    /// One line of English: what it means.
    pub means: String,
    /// The rune stream it expands to: one or more `[INTENT:...]` lines.
    pub stream: String,
}

impl Pattern {
    /// `s` without U+FE0F: how glyphs and patterns are compared.
    pub fn bare(s: &str) -> String {
        s.chars().filter(|&c| c != VARIATION).collect()
    }
}

/// What an agreement says about rotation: how often the table turns, and
/// optionally the key itself (usually the key is kept out of the file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RotationSpec {
    /// Positions per rotation step, 1 to [`crate::rotation::MAX_BLOCK`].
    pub block: u64,
    /// The key written in the file, if it is.
    pub key: Option<String>,
}

/// An agreement file, parsed.
///
/// `packs` stay raw JSON: a CLI reads paths, a page sends inline objects.
/// [`Agreement::from_json`] checks the shape; [`Agreement::check`] checks
/// the rest against the grammar in force.
#[derive(Debug, Clone, Default)]
pub struct Agreement {
    /// Lowercase letters, digits and `-`; envelopes cite it.
    pub name: String,
    /// One line on who agreed and for what.
    pub doc: String,
    /// Pack files (paths) or inline pack objects, as written.
    pub packs: Vec<Value>,
    /// Intent name and the glyph it carries under the agreement.
    pub glyphs: Vec<(String, String)>,
    /// Intent name and the picture that draws its key, a path.
    pub pictures: Vec<(String, String)>,
    /// Agreed glyph sequences and the streams they stand for.
    pub patterns: Vec<Pattern>,
    /// Keyed rotation, if the agreement has one.
    pub rotation: Option<RotationSpec>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AgreementFile {
    name: String,
    doc: String,
    #[serde(default)]
    packs: Vec<Value>,
    #[serde(default)]
    glyphs: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pictures: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    patterns: Vec<Pattern>,
    #[serde(default)]
    rotation: Option<RotationFile>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RotationFile {
    #[serde(default = "one")]
    block: u64,
    #[serde(default)]
    key: Option<String>,
}

fn one() -> u64 {
    1
}

impl Agreement {
    /// Read an agreement's JSON.
    ///
    /// Checks the shape: unknown keys are an error, the name is 1 to 64 of
    /// `a-z`, `0-9` and `-`, and the doc is one non-empty line. Glyphs,
    /// pictures and patterns are checked by [`Agreement::check`], which
    /// needs the grammar in force.
    pub fn from_json(v: &Value) -> Result<Agreement, String> {
        let f: AgreementFile =
            serde_json::from_value(v.clone()).map_err(|e| format!("agreement file: {e}"))?;
        if f.name.is_empty()
            || f.name.len() > 64
            || !f
                .name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(format!(
                "agreement name {:?}: 1 to 64 of a-z, 0-9 and -",
                f.name
            ));
        }
        if f.doc.trim().is_empty() || f.doc.contains(['\n', '\r']) {
            return Err("doc is one line".into());
        }
        let rotation = match f.rotation {
            Some(r) => {
                if !(1..=crate::rotation::MAX_BLOCK).contains(&r.block) {
                    return Err(format!(
                        "rotation block {}: want 1 to {}",
                        r.block,
                        crate::rotation::MAX_BLOCK
                    ));
                }
                if r.key.as_deref().is_some_and(|k| k.trim().is_empty()) {
                    return Err("rotation key is empty".into());
                }
                Some(RotationSpec {
                    block: r.block,
                    key: r.key,
                })
            }
            None => None,
        };
        Ok(Agreement {
            name: f.name,
            doc: f.doc,
            packs: f.packs,
            glyphs: f.glyphs.into_iter().collect(),
            pictures: f.pictures.into_iter().collect(),
            patterns: f.patterns,
            rotation,
        })
    }

    /// Every check that needs the agreement's grammar in force: pictures name
    /// a loaded intent and an allowed file type, patterns are well formed,
    /// unique, not an intent's glyph, and their streams check clean.
    pub fn check(&self, g: &Grammar) -> Result<(), String> {
        self.check_pictures(g)?;
        self.check_patterns(g)
    }

    /// Each picture names an intent the grammar has, with a `.svg`, `.png`
    /// or `.gif` path relative to the agreement and inside its folder.
    /// Whether the file exists is the reader's check.
    ///
    /// A path with a scheme (`https:`, `data:`), a leading `/` or `\`, a
    /// `..` segment or a backslash is refused: a reader resolves the path
    /// against the agreement's folder, so an absolute one would make it
    /// fetch from somewhere else.
    pub fn check_pictures(&self, g: &Grammar) -> Result<(), String> {
        for (intent, path) in &self.pictures {
            if g.intent(intent).is_none() {
                return Err(format!("picture for {intent}, which no loaded pack has"));
            }
            if path.trim().is_empty() {
                return Err(format!("picture for {intent} is an empty path"));
            }
            let ext = path.rsplit('.').next().unwrap_or("");
            if !matches!(ext, "svg" | "png" | "gif") {
                return Err(format!(
                    "picture {path:?} for {intent}: want .svg, .png or .gif"
                ));
            }
            let first = path.split('/').next().unwrap_or("");
            if path.contains('\\')
                || path.starts_with('/')
                || first.contains(':')
                || path.split('/').any(|s| s == "..")
            {
                return Err(format!(
                    "picture {path:?} for {intent}: want a path relative to the agreement, inside its folder"
                ));
            }
        }
        Ok(())
    }

    /// Each pattern has a valid glyph sequence, a one-line meaning, a stream
    /// that parses and lints clean under `g`, is unique, and is not already
    /// an intent's glyph.
    pub fn check_patterns(&self, g: &Grammar) -> Result<(), String> {
        let mut seen: Vec<String> = Vec::new();
        for p in &self.patterns {
            if p.means.trim().is_empty() || p.means.contains(['\n', '\r']) {
                return Err(format!("pattern {:?}: means is one line", p.glyphs));
            }
            crate::packfile::check_glyph(&format!("pattern {:?}", p.glyphs), &p.glyphs)
                .map_err(|e| e.0)?;
            let bare = Pattern::bare(&p.glyphs);
            if seen.contains(&bare) {
                return Err(format!("pattern {bare:?} is agreed twice"));
            }
            if g.intents()
                .any(|(_, i)| i.glyph.is_some_and(|x| Pattern::bare(x) == bare))
            {
                return Err(format!(
                    "pattern {bare:?} is already an intent's glyph: a line would mean two things"
                ));
            }
            seen.push(bare);
            check_stream_clean(g, &p.stream).map_err(|e| format!("pattern {:?}: {e}", p.glyphs))?;
        }
        Ok(())
    }

    /// The pattern a line is, after trimming and ignoring U+FE0F.
    pub fn pattern_for(&self, line: &str) -> Option<&Pattern> {
        let bare = Pattern::bare(line.trim());
        self.patterns
            .iter()
            .find(|p| Pattern::bare(&p.glyphs) == bare)
    }

    /// `text` with every line that is exactly a pattern replaced by its
    /// stream. Other lines, including blank ones, stay as they are.
    pub fn expand(&self, text: &str) -> String {
        expand(&self.patterns, text)
    }
}

/// `text` with every line that is exactly one of `patterns` replaced by its
/// stream (see [`Agreement::pattern_for`]).
pub fn expand(patterns: &[Pattern], text: &str) -> String {
    if patterns.is_empty() {
        return text.to_string();
    }
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let bare = Pattern::bare(line.trim());
        match patterns.iter().find(|p| Pattern::bare(&p.glyphs) == bare) {
            Some(p) => lines.extend(p.stream.lines().map(str::to_string)),
            None => lines.push(line.to_string()),
        }
    }
    let mut s = lines.join("\n");
    if text.ends_with('\n') && !s.is_empty() {
        s.push('\n');
    }
    s
}

/// `Ok(())` when `stream` has at least one rune line, every line parses and
/// none lints.
pub fn check_stream_clean(g: &Grammar, stream: &str) -> Result<(), String> {
    let parsed = parse_stream(g, stream);
    if parsed.is_empty() {
        return Err("stream has no rune lines".into());
    }
    for (line, r) in parsed {
        let op = r.map_err(|e| format!("stream line {line}: {e}"))?;
        if let Some(n) = lint(g, &op).into_iter().next() {
            return Err(format!("stream line {line}: {}", n.message));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{reglyph, Pack};

    fn grammar(glyphs: &[(&str, &str)]) -> Grammar {
        let glyphs: Vec<(String, String)> = glyphs
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
        let packs = reglyph(Grammar::core_and_code().packs(), &glyphs).unwrap();
        Grammar::from_packs(packs).unwrap()
    }

    fn agreement(glyphs: &str, means: &str, stream: &str) -> Value {
        serde_json::json!({
            "name": "test", "doc": "for tests",
            "patterns": [{"glyphs": glyphs, "means": means, "stream": stream}]
        })
    }

    fn err(v: &Value, g: &Grammar) -> String {
        Agreement::from_json(v).unwrap().check(g).unwrap_err()
    }

    #[test]
    fn reads_the_shape_and_refuses_bad_ones() {
        let a = Agreement::from_json(&serde_json::json!({"name": "x-y", "doc": "d"})).unwrap();
        assert_eq!(a.name, "x-y");
        assert!(a.pictures.is_empty() && a.patterns.is_empty());
        for bad in [
            serde_json::json!({"name": "Bad Name", "doc": "d"}),
            serde_json::json!({"name": "x", "doc": "two\nlines"}),
            serde_json::json!({"name": "x", "doc": " "}),
            serde_json::json!({"name": "x", "doc": "d", "colour": 1}),
        ] {
            assert!(Agreement::from_json(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn reads_rotation() {
        let a =
            Agreement::from_json(&serde_json::json!({"name":"x","doc":"d","rotation":{"block":4}}))
                .unwrap();
        assert_eq!(
            a.rotation,
            Some(RotationSpec {
                block: 4,
                key: None
            })
        );
        let a =
            Agreement::from_json(&serde_json::json!({"name":"x","doc":"d","rotation":{}})).unwrap();
        assert_eq!(
            a.rotation,
            Some(RotationSpec {
                block: 1,
                key: None
            })
        );
        let a = Agreement::from_json(
            &serde_json::json!({"name":"x","doc":"d","rotation":{"block":2,"key":"k"}}),
        )
        .unwrap();
        assert_eq!(a.rotation.unwrap().key.as_deref(), Some("k"));
        for bad in [
            serde_json::json!({"name":"x","doc":"d","rotation":{"block":0}}),
            serde_json::json!({"name":"x","doc":"d","rotation":{"block":65}}),
            serde_json::json!({"name":"x","doc":"d","rotation":{"key":""}}),
            serde_json::json!({"name":"x","doc":"d","rotation":{"turn":1}}),
        ] {
            assert!(Agreement::from_json(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn checks_patterns_against_the_grammar() {
        let g = grammar(&[]);
        let ok = agreement("🌱💰", "growth", "[REFLECT:subject=growth:question=up]");
        Agreement::from_json(&ok).unwrap().check(&g).unwrap();

        assert!(
            err(&agreement("", "x", "[REFLECT:subject=a:question=b]"), &g).contains("short symbol")
        );
        assert!(
            err(&agreement("a:b", "x", "[REFLECT:subject=a:question=b]"), &g)
                .contains("short symbol")
        );
        assert!(err(
            &agreement("🌱💰", "two\nlines", "[REFLECT:subject=a:question=b]"),
            &g
        )
        .contains("one line"));
        assert!(err(&agreement("🌱💰", "x", "not a rune"), &g).contains("stream line"));
        assert!(err(&agreement("🌱💰", "x", "[REFLECT:subject=a]"), &g).contains("required"));
        // The same pattern twice, and a pattern that is an intent glyph.
        let twice = serde_json::json!({"name": "x", "doc": "x", "patterns": [
            {"glyphs": "🌱💰", "means": "a", "stream": "[RECALL:key=k]"},
            {"glyphs": "🌱💰\u{FE0F}", "means": "b", "stream": "[RECALL:key=k]"}]});
        assert!(err(&twice, &g).contains("agreed twice"));
        let search = Grammar::core().intent("SEARCH").unwrap().1.glyph.unwrap();
        assert!(err(&agreement(search, "x", "[RECALL:key=k]"), &g)
            .contains("already an intent's glyph"));
    }

    #[test]
    fn checks_pictures() {
        let g = grammar(&[]);
        let mut v = serde_json::json!({"name": "x", "doc": "x", "pictures": {"SEARCH": "a.svg"}});
        Agreement::from_json(&v).unwrap().check(&g).unwrap();
        for good in ["a.svg", "pics/a.png", "a/b/c.gif"] {
            v["pictures"] = serde_json::json!({"SEARCH": good});
            Agreement::from_json(&v).unwrap().check(&g).unwrap();
        }
        v["pictures"] = serde_json::json!({"NOPE": "a.svg"});
        assert!(err(&v, &g).contains("no loaded pack"));
        v["pictures"] = serde_json::json!({"SEARCH": "a.txt"});
        assert!(err(&v, &g).contains("want .svg, .png or .gif"));
        // A picture is a path inside the agreement's folder, never a URL,
        // an absolute path or a way out.
        for bad in [
            "https://tracker.example/x.png",
            "//host/x.png",
            "/abs/x.png",
            "data:image/png;base64,x.png",
            "../x.png",
            "a/../../x.png",
            "sub\\x.png",
            "a:b.svg",
        ] {
            v["pictures"] = serde_json::json!({"SEARCH": bad});
            let e = err(&v, &g);
            assert!(
                e.contains("want a path relative to the agreement, inside its folder"),
                "{bad}: {e}"
            );
        }
    }

    #[test]
    fn expands_whole_lines_ignoring_variation() {
        let a = Agreement::from_json(&agreement(
            "👁✅",
            "look then check",
            "[REFLECT:subject=build:question=green]\n[VERIFY:claim=green]",
        ))
        .unwrap();
        assert_eq!(
            a.expand("👁✅"),
            "[REFLECT:subject=build:question=green]\n[VERIFY:claim=green]"
        );
        assert_eq!(a.expand("👁\u{FE0F}✅\u{FE0F}"), a.expand("👁✅"));
        assert_eq!(a.expand("  👁✅  "), a.expand("👁✅"));
        assert_eq!(a.expand("x 👁✅"), "x 👁✅");
        assert_eq!(
            a.expand("👁✅\n[ASK:question=q]\n"),
            "[REFLECT:subject=build:question=green]\n[VERIFY:claim=green]\n[ASK:question=q]\n"
        );
        assert_eq!(a.expand("nothing"), "nothing");
    }

    #[test]
    fn a_pattern_is_not_a_glyph_without_the_agreement() {
        // Expansion is the agreement's doing: the grammar itself never knows
        // a pattern, and a pack glyph of the same text means something else.
        let p: &'static Pack = crate::load_pack(
            r#"{"name": "p", "intents": [{"name": "THING", "glyph": "👁✅", "doc": "x"}]}"#,
        )
        .unwrap();
        let g = Grammar::core_and_code().with_packs(&[p]).unwrap();
        assert!(g.intent("THING").is_some());
        let a = Agreement::from_json(&serde_json::json!({"name": "x", "doc": "x"})).unwrap();
        assert_eq!(a.expand("👁✅"), "👁✅");
    }
}

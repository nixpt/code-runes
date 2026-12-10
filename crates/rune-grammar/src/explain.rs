//! Runes to plain English: one sentence per rune.
//!
//! [`explain`] renders a parsed [`Op`] as a sentence a person can read
//! without knowing the wire format. The 11 core intents and the code pack
//! have hand-written phrasing; any other pack falls back to the intent's
//! `doc` line followed by its fields. Token values are percent-decoded
//! (`fn%20transition` reads `fn transition`); text values are shown as
//! written.
//!
//! The rendering is lossy on purpose: it says what the rune asks for, not
//! how it is spelled. Use [`Op::to_compact`] for the exact form.

use crate::codec::{decode_value, parse_stream, Op};
use crate::spec::{Field, IntentSpec, Pack};
use crate::Grammar;

/// One rune as a plain-English sentence, ending with a full stop.
///
/// Returns `None` when the intent is not in `g`.
///
/// ```
/// use rune_grammar::{explain, parse_line, Grammar};
///
/// let g = Grammar::core_and_code();
/// let op = parse_line(&g, "[REFS:symbol=MAX_PARAMS:scope=crates:max=20]").unwrap();
/// assert_eq!(
///     explain(&g, &op).unwrap(),
///     "Find uses of `MAX_PARAMS` under crates, at most 20."
/// );
/// ```
pub fn explain(g: &Grammar, op: &Op) -> Option<String> {
    let (pack, spec) = g.intent(&op.intent)?;
    let r = Reader { pack, op };
    let s = match (pack.name, spec.name) {
        ("core", name) => core(name, &r),
        ("code", name) => code(name, &r),
        _ => None,
    }
    .unwrap_or_else(|| generic(spec, &r));
    Some(finish(s))
}

/// One line of an explained stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Explained {
    /// 1-based line number in the input.
    pub line: usize,
    /// The sentence, or why the line is not a rune.
    pub text: String,
    /// Whether the line parsed.
    pub ok: bool,
}

/// Explain every non-blank line of a stream, in order. A line that does
/// not parse is reported with the parse error instead of a sentence.
pub fn explain_stream(g: &Grammar, text: &str) -> Vec<Explained> {
    parse_stream(g, text)
        .into_iter()
        .map(|(line, r)| match r {
            Ok(op) => Explained {
                line,
                text: explain(g, &op).unwrap_or_else(|| format!("unknown intent {}", op.intent)),
                ok: true,
            },
            Err(e) => Explained {
                line,
                text: format!("not a rune: {e}"),
                ok: false,
            },
        })
        .collect()
}

struct Reader<'a> {
    pack: &'static Pack,
    op: &'a Op,
}

impl Reader<'_> {
    fn decode(&self, v: &str) -> String {
        decode_value(self.pack, v).unwrap_or_else(|_| v.to_string())
    }

    fn one(&self, key: &str) -> Option<String> {
        self.op.get(key).map(|v| self.decode(v))
    }

    fn list(&self, stem: &str) -> Vec<String> {
        self.op
            .list(stem)
            .into_iter()
            .map(|v| self.decode(v))
            .collect()
    }
}

/// `a`, `a and b`, `a, b and c`.
fn and(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [a] => a.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

fn code_span(s: &str) -> String {
    format!("`{s}`")
}

/// `path#5-30` -> `lines 5-30 of path`; `path#12-12` -> `line 12 of path`.
fn span(s: &str) -> String {
    match s.split_once('#') {
        Some((path, range)) => match range.split_once('-') {
            Some((a, b)) if a == b => format!("line {a} of {path}"),
            Some((a, b)) => format!("lines {a}-{b} of {path}"),
            None => format!("{range} of {path}"),
        },
        None => s.to_string(),
    }
}

fn finish(mut s: String) -> String {
    if let Some(c) = s.get(..1) {
        let up = c.to_uppercase();
        s.replace_range(..1, &up);
    }
    if !s.ends_with(['.', '?', '!']) {
        s.push('.');
    }
    s
}

fn core(name: &str, r: &Reader) -> Option<String> {
    let s = match name {
        "SEARCH" => {
            let mut s = format!("search for {}", r.one("target")?);
            if let Some(c) = r.one("constraint") {
                s += &format!(" ({c})");
            }
            s
        }
        "PLAN" => {
            let mut s = format!("plan {}", r.one("goal")?);
            let steps = r.list("step");
            if !steps.is_empty() {
                s += ": ";
                s += &steps
                    .iter()
                    .enumerate()
                    .map(|(i, x)| format!("{}) {x}", i + 1))
                    .collect::<Vec<_>>()
                    .join(", ");
            }
            s
        }
        "REASON" => {
            let mut s = format!("reason by {}", r.one("method")?);
            let p = r.list("premise");
            if !p.is_empty() {
                s += &format!(" from {}", and(&p));
            }
            s
        }
        "COMPARE" => {
            let subjects = r.list("subject");
            let mut s = if subjects.is_empty() {
                "compare the options".to_string()
            } else {
                format!("compare {}", and(&subjects))
            };
            let c = r.list("criterion");
            if !c.is_empty() {
                s += &format!(" on {}", and(&c));
            }
            s
        }
        "VERIFY" => {
            let mut s = format!("verify {}", r.one("claim")?);
            let e = r.list("evidence");
            if !e.is_empty() {
                s += &format!(" against {}", and(&e));
            }
            s
        }
        "REFLECT" => format!(
            "reflect on {}: {}",
            r.one("subject")?,
            r.one("question").unwrap_or_default()
        ),
        "RECALL" => {
            let mut s = format!("recall {}", r.one("key")?);
            if let Some(c) = r.one("context") {
                s += &format!(" from {c}");
            }
            s
        }
        "CREATE" => {
            let mut s = format!("create {}", r.one("pattern")?);
            let c = r.list("constraint");
            if !c.is_empty() {
                s += &format!(" with {}", and(&c));
            }
            s
        }
        "EXECUTE" => {
            let mut s = format!("do {}", r.one("task")?);
            if r.one("async").as_deref() == Some("true") {
                s += " without waiting for it";
            }
            s
        }
        "ASK" => {
            let mut s = format!("ask: {}", r.one("question")?);
            if let Some(c) = r.one("scope") {
                s += &format!(" (about {c})");
            }
            s
        }
        "SUMMARIZE" => {
            let inputs = r.list("input");
            let mut s = if inputs.is_empty() {
                "summarize".to_string()
            } else {
                format!("summarize {}", and(&inputs))
            };
            if let Some(f) = r.one("focus") {
                s += &format!(", focusing on {f}");
            }
            s
        }
        _ => return None,
    };
    Some(s)
}

fn code(name: &str, r: &Reader) -> Option<String> {
    let under = |s: &mut String| {
        if let Some(sc) = r.one("scope") {
            *s += &format!(" under {sc}");
        }
    };
    let s = match name {
        "READ" => {
            let spans: Vec<String> = r.list("span").iter().map(|x| span(x)).collect();
            format!("read {}", and(&spans))
        }
        "GREP" => {
            let mut s = format!(
                "search for lines matching {}",
                code_span(&r.one("pattern")?)
            );
            if let Some(gl) = r.one("glob") {
                s += &format!(" in files matching {gl}");
            }
            under(&mut s);
            if let Some(m) = r.one("max") {
                s += &format!(", at most {m}");
            }
            s
        }
        "DEF" => {
            let sym = code_span(&r.one("symbol")?);
            let mut s = match r.one("kind") {
                Some(k) => format!("find where the {k} {sym} is defined"),
                None => format!("find where {sym} is defined"),
            };
            under(&mut s);
            s
        }
        "REFS" => {
            let mut s = format!("find uses of {}", code_span(&r.one("symbol")?));
            under(&mut s);
            if let Some(m) = r.one("max") {
                s += &format!(", at most {m}");
            }
            s
        }
        "LIST" => {
            let mut s = "list files".to_string();
            under(&mut s);
            if let Some(gl) = r.one("glob") {
                s += &format!(" matching {gl}");
            }
            if let Some(d) = r.one("depth") {
                let unit = if d == "1" { "level" } else { "levels" };
                s += &format!(", {d} {unit} deep");
            }
            if let Some(m) = r.one("max") {
                s += &format!(", at most {m}");
            }
            s
        }
        "OUTLINE" => format!("outline the definitions in {}", and(&r.list("path"))),
        "EDIT" => {
            let at = span(&r.one("span")?);
            let verb = match r.one("action").as_deref() {
                Some("insert") => format!("insert at {at}"),
                Some("delete") => format!("delete {at}"),
                _ => format!("replace {at}"),
            };
            format!("{verb} (with the agent's own edit tool)")
        }
        "TEST" => {
            let mut s = format!("run the {} tests", r.one("runner")?);
            let t = r.list("target");
            if !t.is_empty() {
                s += &format!(" for {}", and(&t));
            }
            s + " (with the agent's own shell tool)"
        }
        "WORK" => {
            let mut s = format!("work order {}", r.one("ticket")?);
            if let Some(repo) = r.one("repo") {
                s += &format!(" in {repo}");
            }
            let f = r.list("file");
            if !f.is_empty() {
                s += &format!(", files {}", and(&f));
            }
            if let Some(d) = r.one("done_when") {
                s += &format!("; done when {d}");
            }
            s
        }
        "REPORT" => {
            let mut s = match r.one("ticket") {
                Some(t) => format!("report on {t}"),
                None => "report".to_string(),
            };
            let mut facts = Vec::new();
            for key in ["commit", "branch", "tests", "gate"] {
                if let Some(v) = r.one(key) {
                    facts.push(format!("{key} {v}"));
                }
            }
            let f = r.list("file");
            if !f.is_empty() {
                facts.push(format!("files {}", and(&f)));
            }
            if facts.is_empty() {
                s += " with no facts";
            } else {
                s += &format!(": {}", facts.join(", "));
            }
            s
        }
        _ => return None,
    };
    Some(s)
}

/// Any pack: the intent's doc line, then `key value` pairs.
fn generic(spec: &IntentSpec, r: &Reader) -> String {
    let mut parts = Vec::new();
    for f in spec.fields {
        match f {
            Field::One { name, .. } => {
                if let Some(v) = r.one(name) {
                    parts.push(format!("{name} {v}"));
                }
            }
            Field::List { stem, plural, .. } => {
                let items = r.list(stem);
                if !items.is_empty() {
                    parts.push(format!("{plural} {}", and(&items)));
                }
            }
        }
    }
    let doc = spec.doc.trim_end_matches('.');
    if parts.is_empty() {
        doc.to_string()
    } else {
        format!("{doc}: {}", parts.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_line;

    fn say(line: &str) -> String {
        let g = Grammar::core_and_code();
        explain(&g, &parse_line(&g, line).unwrap()).unwrap()
    }

    #[test]
    fn core_intents() {
        let cases = [
            ("[SEARCH:target=coffee_shop:constraint=near_downtown]", "Search for coffee_shop (near_downtown)."),
            ("[SEARCH:target=the release notes]", "Search for the release notes."),
            ("[PLAN:goal=ship:step0=grammar:step1=pack]", "Plan ship: 1) grammar, 2) pack."),
            ("[PLAN:goal=ship]", "Plan ship."),
            ("[REASON:method=study:premise0=glyph.rs:premise1=operations.rs]", "Reason by study from glyph.rs and operations.rs."),
            ("[COMPARE:subject0=rust:subject1=go:criterion0=memory_safety:criterion1=performance]", "Compare rust and go on memory_safety and performance."),
            ("[VERIFY:claim=build_is_green:evidence0=cargo_test:evidence1=41_passing]", "Verify build_is_green against cargo_test and 41_passing."),
            ("[REFLECT:subject=the last release:question=what went wrong?]", "Reflect on the last release: what went wrong?"),
            ("[RECALL:key=runes_spec:context=projects/runes]", "Recall runes_spec from projects/runes."),
            ("[CREATE:pattern=a release note:constraint0=short:constraint1=plain words]", "Create a release note with short and plain words."),
            ("[EXECUTE:task=run_migration:async=true]", "Do run_migration without waiting for it."),
            ("[EXECUTE:task=run_migration:async=false]", "Do run_migration."),
            ("[ASK:question=which branch should I use?:scope=release]", "Ask: which branch should I use? (about release)."),
            ("[SUMMARIZE:input0=meeting_notes:input1=followups:focus=action_items]", "Summarize meeting_notes and followups, focusing on action_items."),
            ("[SUMMARIZE]", "Summarize."),
        ];
        for (rune, want) in cases {
            assert_eq!(say(rune), want, "{rune}");
        }
    }

    #[test]
    fn code_intents() {
        let cases = [
            (
                "[READ:span0=crates/rune-grammar/src/spec.rs#1-20:span1=Cargo.toml]",
                "Read lines 1-20 of crates/rune-grammar/src/spec.rs and Cargo.toml.",
            ),
            (
                "[GREP:pattern=fn%20transition:glob=*.rs]",
                "Search for lines matching `fn transition` in files matching *.rs.",
            ),
            (
                "[GREP:pattern=TODO:scope=src:max=5]",
                "Search for lines matching `TODO` under src, at most 5.",
            ),
            (
                "[DEF:symbol=parse_line:kind=fn]",
                "Find where the fn `parse_line` is defined.",
            ),
            (
                "[DEF:symbol=Config:scope=crates]",
                "Find where `Config` is defined under crates.",
            ),
            (
                "[REFS:symbol=MAX_PARAMS:scope=crates:max=20]",
                "Find uses of `MAX_PARAMS` under crates, at most 20.",
            ),
            ("[LIST]", "List files."),
            (
                "[LIST:scope=lib:depth=1]",
                "List files under lib, 1 level deep.",
            ),
            (
                "[LIST:scope=src:glob=*.rs:depth=2:max=50]",
                "List files under src matching *.rs, 2 levels deep, at most 50.",
            ),
            (
                "[OUTLINE:path0=app/models.py:path1=app/views.py]",
                "Outline the definitions in app/models.py and app/views.py.",
            ),
            (
                "[EDIT:span=app/views.py#12-12:action=insert]",
                "Insert at line 12 of app/views.py (with the agent's own edit tool).",
            ),
            (
                "[EDIT:span=src/lib.rs#10-12:action=delete]",
                "Delete lines 10-12 of src/lib.rs (with the agent's own edit tool).",
            ),
            (
                "[EDIT:span=src/lib.rs#3-9:action=replace]",
                "Replace lines 3-9 of src/lib.rs (with the agent's own edit tool).",
            ),
            (
                "[TEST:runner=make:target0=check]",
                "Run the make tests for check (with the agent's own shell tool).",
            ),
            (
                "[TEST:runner=cargo]",
                "Run the cargo tests (with the agent's own shell tool).",
            ),
            (
                "[WORK:ticket=CR-12:repo=code-runes:done_when=tests_green:file0=src/fsm.rs]",
                "Work order CR-12 in code-runes, files src/fsm.rs; done when tests_green.",
            ),
            ("[WORK:ticket=CR-12]", "Work order CR-12."),
            (
                "[REPORT:ticket=CR-12:commit=3f2a9c1:tests=41_passed:gate=green:file0=src/fsm.rs]",
                "Report on CR-12: commit 3f2a9c1, tests 41_passed, gate green, files src/fsm.rs.",
            ),
            ("[REPORT]", "Report with no facts."),
        ];
        for (rune, want) in cases {
            assert_eq!(say(rune), want, "{rune}");
        }
    }

    #[test]
    fn every_intent_explains() {
        // Every intent in both packs yields a sentence from its bare form or
        // its required fields, so a new intent without phrasing still reads.
        let g = Grammar::core_and_code();
        for (pack, i) in g.intents() {
            let op = Op {
                intent: i.name.to_string(),
                params: i
                    .fields
                    .iter()
                    .map(|f| match f {
                        Field::One { name, .. } => (name.to_string(), "x".to_string()),
                        Field::List { stem, .. } => (format!("{stem}0"), "x".to_string()),
                    })
                    .map(|(k, v)| {
                        let v = if k == "async" { "true".into() } else { v };
                        (k, v)
                    })
                    .collect(),
            };
            let s = explain(&g, &op).unwrap();
            assert!(s.ends_with('.') || s.ends_with('?'), "{}: {s}", i.name);
            assert!(!s.is_empty(), "{} in {}", i.name, pack.name);
        }
    }

    #[test]
    fn stream_reports_bad_lines() {
        let g = Grammar::core_and_code();
        let out = explain_stream(&g, "[DEF:symbol=a]\n\n[DEF:symbol=a:symbol=b]\nhello");
        assert_eq!(out.len(), 3);
        assert!(out[0].ok);
        assert_eq!(out[0].line, 1);
        assert!(!out[1].ok && out[1].line == 3 && out[1].text.starts_with("not a rune"));
        assert!(!out[2].ok && out[2].line == 4);
    }

    #[test]
    fn unknown_intent_is_none() {
        let g = Grammar::core();
        let op = Op {
            intent: "READ".into(),
            params: vec![],
        };
        assert!(explain(&g, &op).is_none());
    }
}

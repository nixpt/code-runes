//! The English -> runes test set (eval/translate/cases.jsonl) must be
//! self-consistent: every reference stream parses, passes lint, and passes
//! its own case under the grading rule in eval/translate/README.md.
//!
//! The set lives at the repository root, outside the published crate; the
//! test is skipped when the file is absent (as in a crates.io package).

use rune_grammar::{lint, parse_stream, Grammar, Op};
use serde_json::Value;

const CASES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../eval/translate/cases.jsonl"
);

const SWARM_CASES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../eval/translate/swarm.jsonl"
);

const SWARM_PACK: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/swarm.json");

/// Lowercase, `_` as a space: how `must` terms and values are compared.
fn norm(s: &str) -> String {
    s.to_lowercase().replace('_', " ")
}

/// The grading rule: the stream is valid, its intents equal one accepted
/// sequence, and every `must` term appears in some decoded value.
fn grade(g: &Grammar, case: &Value, stream: &str) -> Result<(), String> {
    let mut ops: Vec<Op> = Vec::new();
    for (line, r) in parse_stream(g, stream) {
        ops.push(r.map_err(|e| format!("line {line}: {e}"))?);
    }
    if ops.is_empty() {
        return Err("no runes".into());
    }
    let intents: Vec<&str> = ops.iter().map(|o| o.intent.as_str()).collect();
    let accepted = case["intents"].as_array().unwrap();
    if !accepted.iter().any(|seq| {
        let seq: Vec<&str> = seq
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        seq == intents
    }) {
        return Err(format!("intents {intents:?} not accepted"));
    }
    let mut values = String::new();
    for op in &ops {
        let (pack, _) = g.intent(&op.intent).unwrap();
        for (_, v) in &op.params {
            let v = rune_grammar::codec::decode_value(pack, v).unwrap_or_else(|_| v.clone());
            values.push_str(&norm(&v));
            values.push('\n');
        }
    }
    for term in case["must"].as_array().unwrap() {
        let t = norm(term.as_str().unwrap());
        if !values.contains(&t) {
            return Err(format!("missing {t:?}"));
        }
    }
    Ok(())
}

#[test]
fn references_pass_their_own_cases() {
    let Ok(text) = std::fs::read_to_string(CASES) else {
        eprintln!("skipped: {CASES} not found");
        return;
    };
    let g = Grammar::core_and_code();
    let mut ids = std::collections::HashSet::new();
    let mut n = 0;
    for (i, line) in text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
    {
        let case: Value =
            serde_json::from_str(line).unwrap_or_else(|e| panic!("line {}: {e}", i + 1));
        let id = case["id"].as_str().expect("id").to_string();
        assert!(ids.insert(id.clone()), "duplicate id {id}");
        for key in ["text", "reference", "source"] {
            assert!(case[key].is_string(), "{id}: {key} must be a string");
        }
        assert!(
            case["intents"].as_array().is_some_and(|a| !a.is_empty()),
            "{id}: intents"
        );
        let reference = case["reference"].as_str().unwrap();
        for (line, r) in parse_stream(&g, reference) {
            let op = r.unwrap_or_else(|e| panic!("{id} line {line}: {e}"));
            let l = lint(&g, &op);
            assert!(l.is_empty(), "{id}: reference not canonical: {l:?}");
        }
        grade(&g, &case, reference).unwrap_or_else(|e| panic!("{id}: reference fails: {e}"));
        n += 1;
    }
    assert!(n >= 50, "only {n} cases");
}

/// The swarm pack's cases hold to the same rule, with the pack loaded.
#[test]
fn swarm_references_pass_their_own_cases() {
    let Ok(text) = std::fs::read_to_string(SWARM_CASES) else {
        eprintln!("skipped: {SWARM_CASES} not found");
        return;
    };
    let g = code_runes::packs::build(&[SWARM_PACK.into()]).unwrap();
    let mut used = std::collections::HashSet::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let case: Value = serde_json::from_str(line).unwrap();
        let id = case["id"].as_str().expect("id");
        let reference = case["reference"].as_str().unwrap();
        for (line, r) in parse_stream(&g, reference) {
            let op = r.unwrap_or_else(|e| panic!("{id} line {line}: {e}"));
            let l = lint(&g, &op);
            assert!(l.is_empty(), "{id}: reference not canonical: {l:?}");
            used.insert(op.intent.clone());
        }
        grade(&g, &case, reference).unwrap_or_else(|e| panic!("{id}: reference fails: {e}"));
    }
    for intent in ["SUBTASK", "HANDOFF", "BLOCKED", "NEED"] {
        assert!(used.contains(intent), "no swarm case uses {intent}");
    }
}

#[test]
fn grading_rejects_wrong_answers() {
    let g = Grammar::core_and_code();
    let case: Value = serde_json::json!({
        "intents": [["DEF"]], "must": ["parse line"]
    });
    assert!(grade(&g, &case, "[DEF:symbol=parse_line:kind=fn]").is_ok());
    assert!(
        grade(&g, &case, "[REFS:symbol=parse_line]").is_err(),
        "wrong intent"
    );
    assert!(
        grade(&g, &case, "[DEF:symbol=lex_line]").is_err(),
        "missing term"
    );
    assert!(
        grade(&g, &case, "[DEF:symbol=a b]").is_err(),
        "invalid rune"
    );
    assert!(grade(&g, &case, "").is_err(), "empty");
}

#[test]
fn references_round_trip_through_glyph_form() {
    let Ok(text) = std::fs::read_to_string(CASES) else {
        return;
    };
    let g = Grammar::core_and_code();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let case: Value = serde_json::from_str(line).unwrap();
        let reference = case["reference"].as_str().unwrap();
        let glyph: Vec<String> = parse_stream(&g, reference)
            .into_iter()
            .map(|(_, r)| rune_grammar::to_glyphs(&g, &r.unwrap()).unwrap())
            .collect();
        let glyph = glyph.join("\n");
        assert_ne!(glyph, reference, "{}: no glyph used", case["id"]);
        assert_eq!(
            rune_grammar::from_glyphs(&g, &glyph),
            reference,
            "{}",
            case["id"]
        );
    }
}

//! The committed grammar export must match the code. Regenerate with
//! `cargo run -p code-runes -- spec --json > spec/grammar.json`.

#[test]
fn committed_grammar_json_is_current() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/grammar.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        // Not present in a packaged crate; nothing to compare.
        return;
    };
    let committed: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(committed, rune_grammar::Grammar::core_and_code().to_json());
}

#[test]
fn opencode_instructions_match_the_skill() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (Ok(skill), Ok(oc)) = (
        std::fs::read_to_string(root.join("plugin/skills/code-runes/SKILL.md")),
        std::fs::read_to_string(root.join("opencode/code-runes.md")),
    ) else {
        return;
    };
    // The opencode copy is the skill body without its front matter.
    let body: String = skill.splitn(3, "---\n").nth(2).unwrap().to_string();
    assert_eq!(oc, body, "regenerate opencode/code-runes.md from the skill");
    assert!(
        skill.is_ascii() || !skill.contains('\u{FE0F}'),
        "skill must not ask for emoji"
    );
}

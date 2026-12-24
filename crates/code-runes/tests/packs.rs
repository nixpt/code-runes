//! Every domain pack in `packs/` loads, joins the core + code grammar, and
//! every example line in its `NAME.runes` file checks clean and explains.

use std::path::{Path, PathBuf};

use code_runes::packs::{build, read_pack};
use rune_grammar::{explain, lint, parse_line, Fsm};

fn packs_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs")
}

fn pack_files() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(packs_dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    v.sort();
    v
}

#[test]
fn every_pack_loads_and_its_examples_check_clean() {
    let files = pack_files();
    assert!(!files.is_empty(), "no packs found");
    for f in &files {
        let g = build(std::slice::from_ref(f)).unwrap_or_else(|e| panic!("{e}"));
        let examples = f.with_extension("runes");
        let text = std::fs::read_to_string(&examples).unwrap_or_else(|e| {
            panic!(
                "{}: every pack needs example lines: {e}",
                examples.display()
            )
        });
        let pack = read_pack(f).unwrap();
        let mut used = std::collections::HashSet::new();
        for line in text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            let op = parse_line(&g, line)
                .unwrap_or_else(|e| panic!("{}: {line}: {e}", examples.display()));
            assert!(
                Fsm::accepts(&g, line),
                "{line}: the FSM refuses a line the parser accepts"
            );
            let l = lint(&g, &op);
            assert!(l.is_empty(), "{}: {line}: {l:?}", examples.display());
            assert_eq!(
                op.to_compact(),
                line,
                "{}: not in canonical form",
                examples.display()
            );
            assert!(
                explain(&g, &op).is_some_and(|s| !s.is_empty()),
                "{line}: no explanation"
            );
            used.insert(op.intent.clone());
        }
        for it in pack.intents {
            assert!(
                used.contains(it.name),
                "{}: no example uses {}",
                examples.display(),
                it.name
            );
        }
    }
}

/// `code-runes packs check` reports every clash, offers free glyphs, and
/// passes the shipped packs.
#[test]
fn packs_check_command() {
    let bin = env!("CARGO_BIN_EXE_code-runes");
    let dir = std::env::temp_dir().join(format!("cr-packs-check-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let a = dir.join("a.json");
    let b = dir.join("b.json");
    std::fs::write(
        &a,
        r#"{"name": "a", "intents": [{"name": "TOTAL", "glyph": "🧮", "doc": "x"}]}"#,
    )
    .unwrap();
    std::fs::write(
        &b,
        r#"{"name": "b", "intents": [{"name": "STOCK", "glyph": "🧮", "doc": "x"}]}"#,
    )
    .unwrap();
    let out = std::process::Command::new(bin)
        .args(["packs", "check"])
        .arg(&a)
        .arg(&b)
        .env_remove("CODE_RUNES_PACKS")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(
        text.contains("glyph 🧮 is used by both TOTAL and STOCK; free for STOCK: "),
        "{text}"
    );
    let out = std::process::Command::new(bin)
        .args(["packs", "check"])
        .args(pack_files())
        .env_remove("CODE_RUNES_PACKS")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    assert!(text.starts_with("ok: "), "{text}");
    std::fs::remove_dir_all(&dir).ok();
}

/// The rule for shipped packs: every one loads together with core and code,
/// so no name is shared or is a prefix of another. The pack merged first
/// keeps a name.
#[test]
fn all_packs_load_together() {
    build(&pack_files()).unwrap_or_else(|e| panic!("packs clash: {e}"));
}

#[test]
fn values_file_fills_an_enum() {
    let dir = std::env::temp_dir().join(format!("cr-pack-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("menu.txt"),
        "# drinks\nmasala chai\n\nfirst flush darjeeling\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("cafe.json"),
        r#"{"name": "cafe", "intents": [{"name": "ORDER", "doc": "Order from the menu",
            "fields": [{"field": "one", "name": "item", "required": true,
                        "kind": {"kind": "enum", "values_file": "menu.txt"}}]}]}"#,
    )
    .unwrap();
    let g = build(&[dir.join("cafe.json")]).unwrap();
    assert!(parse_line(&g, "[ORDER:item=masala chai]").is_ok());
    assert!(parse_line(&g, "[ORDER:item=first flush darjeeling]").is_ok());
    assert!(parse_line(&g, "[ORDER:item=espresso]").is_err());
    std::fs::remove_dir_all(&dir).ok();
}

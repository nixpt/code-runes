//! Agreements: the same glyph means different runes under different
//! agreements, nothing without one, and never two runes inside one.

use std::path::{Path, PathBuf};
use std::process::Command;

use code_runes::packs::read_agreement;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn agreement(name: &str) -> String {
    root()
        .join("agreements")
        .join(format!("{name}.json"))
        .display()
        .to_string()
}

fn run(args: &[&str]) -> (bool, String) {
    run_env(args, &[])
}

fn run_env(args: &[&str], env: &[(&str, &str)]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_code-runes"))
        .args(args)
        .current_dir(root())
        .env_remove("CODE_RUNES_PACKS")
        .env_remove("CODE_RUNES_AGREEMENT")
        .env_remove("CODE_RUNES_ROTATION_KEY")
        .envs(env.iter().copied())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr),
    )
}

#[test]
fn every_shipped_agreement_loads() {
    let mut n = 0;
    for e in std::fs::read_dir(root().join("agreements")).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_some_and(|x| x == "json") {
            let a = read_agreement(&p).unwrap_or_else(|e| panic!("{e}"));
            let stem = p.file_stem().unwrap().to_str().unwrap();
            assert_eq!(a.name, stem, "{}: name and file name differ", p.display());
            code_runes::packs::build_with(Some(&p), &[]).unwrap_or_else(|e| panic!("{e}"));
            n += 1;
        }
    }
    assert!(n >= 2, "ship at least two agreements");
}

#[test]
fn one_glyph_two_agreements_two_meanings() {
    let (ok, out) = run(&[
        "unglyph",
        "--agreement",
        &agreement("sales-desk"),
        "[💰:start=2026-11-01:end=2026-11-30]",
    ]);
    assert!(ok, "{out}");
    assert_eq!(out.trim(), "[REVENUE:start=2026-11-01:end=2026-11-30]");
    let line = "[💰:date=2026-12-10:item=first flush darjeeling tea:qty=16:revenue=INR2880]";
    let (ok, out) = run(&[
        "unglyph",
        "--agreement",
        &agreement("darjeeling-cafe"),
        line,
    ]);
    assert!(ok, "{out}");
    assert!(out.starts_with("[SALESLINE:"), "{out}");
    // Without an agreement the glyph means nothing.
    let (ok, out) = run(&["check", "[💰:start=2026-11-01:end=2026-11-30]"]);
    assert!(!ok, "{out}");
    assert!(out.contains("unknown intent"), "{out}");
}

#[test]
fn packs_check_holds_an_agreement_to_one_meaning_per_glyph() {
    // The cafe agreement gives 💰 to SALESLINE; adding the sales pack,
    // whose REVENUE is 💰, would give 💰 two meanings.
    let (ok, out) = run(&[
        "packs",
        "check",
        "--agreement",
        &agreement("darjeeling-cafe"),
        "packs/sales.json",
    ]);
    assert!(!ok, "{out}");
    assert!(out.contains("glyph 💰 is used by both"), "{out}");
    assert!(out.contains("under agreement darjeeling-cafe"), "{out}");
    let (ok, out) = run(&[
        "packs",
        "check",
        "--agreement",
        &agreement("darjeeling-cafe"),
    ]);
    assert!(ok, "{out}");
}

#[test]
fn a_pattern_expands_to_its_stream() {
    let a = agreement("runes-glyphs");
    let (ok, out) = run(&["unglyph", "--agreement", &a, "👁✅"]);
    assert!(ok, "{out}");
    assert_eq!(
        out.trim(),
        "[REFLECT:subject=build:question=green]\n[VERIFY:claim=green:evidence0=tests]"
    );
    // U+FE0F is ignored when comparing: 👁✅ and 👁️✅️ are one pattern.
    let (ok, out2) = run(&["unglyph", "--agreement", &a, "👁️✅️"]);
    assert!(ok, "{out2}");
    assert_eq!(out, out2);
    // check reads it too, and without the agreement it means nothing.
    let (ok, out) = run(&["check", "--agreement", &a, "👁✅"]);
    assert!(ok, "{out}");
    let (ok, out) = run(&["check", "👁✅"]);
    assert!(!ok, "{out}");
    // A line that is not exactly a pattern passes through.
    let (ok, out) = run(&["unglyph", "--agreement", &a, "[ASK:question=q]"]);
    assert!(ok, "{out}");
    assert_eq!(out.trim(), "[ASK:question=q]");
}

#[test]
fn a_picture_must_exist_beside_the_agreement() {
    let dir = std::env::temp_dir().join(format!("cr-pics-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("a.json");
    let write = |body: &str| std::fs::write(&f, body).unwrap();
    write(r#"{"name":"pic","doc":"x","pictures":{"SEARCH":"nope.svg"}}"#);
    assert!(read_agreement(&f).unwrap_err().contains("not found"));
    write(r#"{"name":"pic","doc":"x","pictures":{"SEARCH":"yes.svg"}}"#);
    std::fs::write(dir.join("yes.svg"), "<svg/>").unwrap();
    assert!(read_agreement(&f).is_ok());
    write(r#"{"name":"pic","doc":"x","pictures":{"SEARCH":"yes.txt"}}"#);
    assert!(read_agreement(&f).unwrap_err().contains("want .svg"));
    write(r#"{"name":"pic","doc":"x","pictures":{"NOPE":"yes.svg"}}"#);
    assert!(read_agreement(&f).unwrap_err().contains("no loaded pack"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_bad_pattern_is_refused_when_the_agreement_loads() {
    let dir = std::env::temp_dir().join(format!("cr-pats-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("a.json");
    let cases = [
        (
            r#"{"name":"p","doc":"x","patterns":[{"glyphs":"👁✅","means":"x","stream":"[NOTARUNE:key=x]"}]}"#,
            "stream line",
        ),
        (
            r#"{"name":"p","doc":"x","patterns":[{"glyphs":"👁✅","means":"x","stream":"[ASK:question=q]"},{"glyphs":"👁✅","means":"y","stream":"[ASK:question=q]"}]}"#,
            "agreed twice",
        ),
        (
            r#"{"name":"p","doc":"x","patterns":[{"glyphs":"👁✅","means":"two\nlines","stream":"[ASK:question=q]"}]}"#,
            "one line",
        ),
        (
            r#"{"name":"p","doc":"x","patterns":[{"glyphs":"👁✅","means":"x","stream":"[REFLECT:subject=x]"}]}"#,
            "required",
        ),
        (
            r#"{"name":"p","doc":"x","patterns":[{"glyphs":"👁 ✅","means":"x","stream":"[ASK:question=q]"}]}"#,
            "short symbol",
        ),
    ];
    for (body, want) in cases {
        std::fs::write(&f, body).unwrap();
        let e = read_agreement(&f).unwrap_err();
        assert!(e.contains(want), "{body}: {e}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_rotation_round_trips_and_needs_its_key() {
    let a = agreement("rotating-sales");
    let ascii = "[SEARCH:target=coffee]\n[ASK:question=why]";
    let plain = "[🔍️:target=coffee]\n[❓:question=why]";
    let (ok, turned) = run(&[
        "glyphs",
        "--full",
        "--agreement",
        &a,
        "--rotation-key",
        "the key",
        ascii,
    ]);
    assert!(ok, "{turned}");
    assert_ne!(turned.trim(), plain, "no glyph turned");
    // The same key reads it back, exactly.
    let (ok, back) = run(&[
        "unglyph",
        "--agreement",
        &a,
        "--rotation-key",
        "the key",
        turned.trim(),
    ]);
    assert!(ok, "{back}");
    assert_eq!(back.trim(), ascii);
    // A wrong key reads differently.
    let (_, wrong) = run(&[
        "unglyph",
        "--agreement",
        &a,
        "--rotation-key",
        "another key",
        turned.trim(),
    ]);
    assert_ne!(wrong.trim(), ascii);
    // The env var is the key too.
    let (ok, back) = run_env(
        &["unglyph", "--agreement", &a, turned.trim()],
        &[("CODE_RUNES_ROTATION_KEY", "the key")],
    );
    assert!(ok, "{back}");
    assert_eq!(back.trim(), ascii);
    // No key under a rotating agreement is an error, not a silent read.
    let (ok, out) = run(&["check", "--agreement", &a, "[SEARCH:target=x]"]);
    assert!(!ok, "{out}");
    assert!(
        out.contains("rotation") && out.contains("--rotation-key"),
        "{out}"
    );
    // `packs check` is about packs, not glyphs: it needs no key.
    let (ok, out) = run(&["packs", "check", "--agreement", &a]);
    assert!(ok, "{out}");
    // An inline key in the file works on its own.
    let dir = std::env::temp_dir().join(format!("cr-rot-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("inline.json");
    std::fs::write(
        &f,
        r#"{"name":"inline-key","doc":"x","rotation":{"block":1,"key":"the key"}}"#,
    )
    .unwrap();
    let f = f.display().to_string();
    let (ok, one) = run(&["glyphs", "--full", "--agreement", &f, ascii]);
    assert!(ok, "{one}");
    let (ok, back) = run(&["unglyph", "--agreement", &f, one.trim()]);
    assert!(ok, "{back}");
    assert_eq!(back.trim(), ascii);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_envelope_is_read_under_its_own_agreement() {
    let env = r#"{"id":"m1","from":{"name":"till"},"runes":"[REVENUE:start=2026-11-01:end=2026-11-30]","confidence":0.9,"agreement":"sales-desk"}"#;
    let dir = std::env::temp_dir().join(format!("cr-agree-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("m.jsonl");
    std::fs::write(&f, env).unwrap();
    let f = f.display().to_string();
    let (ok, out) = run(&["envelope", "--agreement", &agreement("sales-desk"), &f]);
    assert!(ok, "{out}");
    let (ok, out) = run(&["envelope", "--agreement", &agreement("darjeeling-cafe"), &f]);
    assert!(!ok, "{out}");
    assert!(
        out.contains("written under agreement sales-desk, read under darjeeling-cafe"),
        "{out}"
    );
    let (ok, out) = run(&["envelope", &f]);
    assert!(!ok, "{out}");
    std::fs::remove_dir_all(&dir).ok();
}

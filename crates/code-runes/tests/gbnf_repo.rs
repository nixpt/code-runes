//! The exported grammar over the repository's own runes and packs.
//!
//! Every rune line in the repository (`.runes` and `.md` files, eval cases
//! and recorded model outputs) that parses under core + code or a shipped
//! pack is written back canonically by `encode`; the exported grammar must
//! match that, and whatever it matches must pass the FSM.
//! `export_repo_corpus` (ignored by default) writes the same lines, plus
//! samples and near-misses, for `scripts/gbnf-conformance.sh`.

use std::path::{Path, PathBuf};

use code_runes::packs::read_pack;
use rune_grammar::codec::decode_value;
use rune_grammar::gbnf::{rules, Rules};
use rune_grammar::{
    encode, parse_line, to_gbnf, to_lark, ExportOptions, Field, FieldValue, Fsm, Grammar,
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Core + code, alone and with each pack in `packs/`.
fn grammars() -> Vec<(String, Grammar)> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(root().join("packs"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    let mut out = vec![("repo-core-and-code".to_string(), Grammar::core_and_code())];
    for f in &files {
        let pack = read_pack(f).unwrap_or_else(|e| panic!("{e}"));
        let mut packs = Grammar::core_and_code().packs().to_vec();
        packs.push(pack);
        let g = Grammar::from_packs(packs).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        out.push((format!("pack-{}", pack.name), g));
    }
    out
}

/// Every rune line in the repository: lines of `.runes` and `.md` files that
/// start with `[` and a capital letter, and the `reference` and `runes`
/// fields of `.jsonl` files.
fn repo_lines() -> Vec<String> {
    fn walk(dir: &Path, out: &mut Vec<String>) {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        entries.sort();
        for p in entries {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            if p.is_dir() {
                if !name.starts_with('.') && name != "target" && name != "node_modules" {
                    walk(&p, out);
                }
                continue;
            }
            let ext = p.extension().map(|x| x.to_string_lossy().into_owned());
            let Ok(text) = std::fs::read_to_string(&p) else {
                continue;
            };
            let mut push = |l: &str| {
                let l = l.trim();
                let b = l.as_bytes();
                if b.len() > 2 && b[0] == b'[' && b[1].is_ascii_uppercase() {
                    out.push(l.to_string());
                }
            };
            match ext.as_deref() {
                Some("runes" | "md") => text.lines().for_each(&mut push),
                Some("jsonl") => {
                    for line in text.lines() {
                        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
                            continue;
                        };
                        for key in ["reference", "runes"] {
                            if let Some(s) = v.get(key).and_then(|x| x.as_str()) {
                                s.lines().for_each(&mut push);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&root(), &mut out);
    out.sort();
    out.dedup();
    out
}

/// `line` written back by `encode` from its decoded values, if it parses
/// under `g` and the FSM accepts the result.
fn canonical(g: &Grammar, line: &str) -> Option<String> {
    let op = parse_line(g, line).ok()?;
    let (pack, spec) = g.intent(&op.intent)?;
    let mut fields: Vec<(&str, FieldValue)> = Vec::new();
    for f in spec.fields {
        match *f {
            Field::One { name, .. } => {
                if let Some(v) = op.get(name) {
                    fields.push((name, FieldValue::One(decode_value(pack, v).ok()?)));
                }
            }
            Field::List { stem, plural, .. } => {
                let items = op
                    .list(stem)
                    .into_iter()
                    .map(|v| decode_value(pack, v))
                    .collect::<Result<Vec<String>, _>>()
                    .ok()?;
                if !items.is_empty() {
                    fields.push((plural, FieldValue::List(items)));
                }
            }
        }
    }
    let s = encode(g, &op.intent, &fields).ok()?.to_compact();
    Fsm::accepts(g, &s).then_some(s)
}

fn assert_sound(g: &Grammar, name: &str, s: &str) {
    for line in s.split('\n') {
        assert!(
            Fsm::accepts(g, line),
            "{name}: grammar matched, FSM refused: {line:?}"
        );
    }
}

#[test]
fn every_rune_in_the_repository_is_matched_in_canonical_form() {
    let gs = grammars();
    let rs: Vec<Rules> = gs
        .iter()
        .map(|(_, g)| rules(g, &ExportOptions::default()).unwrap())
        .collect();
    let lines = repo_lines();
    let (mut written, mut as_is) = (0, 0);
    for line in &lines {
        for ((name, g), r) in gs.iter().zip(&rs) {
            let Some(c) = canonical(g, line) else {
                continue;
            };
            assert!(
                r.matches(&c),
                "{name}: {line:?} written canonically is {c:?}, not matched"
            );
            if r.matches(line) {
                assert_sound(g, name, line);
                as_is += 1;
            }
            written += 1;
            break;
        }
    }
    assert!(
        written > 150,
        "only {written} of {} repository lines parsed",
        lines.len()
    );
    // Most lines are canonical as written; the rest show other field orders
    // or leave out required fields on purpose.
    assert!(
        as_is * 10 > written * 8,
        "{as_is} of {written} matched as written"
    );
}

/// Writes, per grammar, `NAME.gbnf`, `NAME.lark` and `NAME/` cases with
/// `expect.tsv`, as `export_conformance_corpus` in rune-grammar does.
#[test]
#[ignore = "writes files; run by scripts/gbnf-conformance.sh"]
fn export_repo_corpus() {
    let dir = PathBuf::from(std::env::var("RUNE_GBNF_CORPUS").expect("RUNE_GBNF_CORPUS=dir"));
    let per: usize = std::env::var("RUNE_GBNF_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(600);
    std::fs::create_dir_all(&dir).unwrap();
    let lines = repo_lines();
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut below = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for (name, g) in grammars() {
        let opts = ExportOptions::default();
        let r = rules(&g, &opts).unwrap();
        std::fs::write(
            dir.join(format!("{name}.gbnf")),
            to_gbnf(&g, &opts).unwrap(),
        )
        .unwrap();
        std::fs::write(
            dir.join(format!("{name}.lark")),
            to_lark(&g, &opts).unwrap(),
        )
        .unwrap();
        let mut cases: Vec<String> = Vec::new();
        for line in &lines {
            if let Some(c) = canonical(&g, line) {
                if c != *line {
                    cases.push(line.clone());
                }
                cases.push(c);
            }
        }
        let fixed = cases.len();
        // Samples of the grammar, and single-character edits of the
        // repository's lines and of samples.
        let alphabet = ['[', ']', ':', '=', ' ', 'a', 'A', '0', '_', '%', '-', '\n'];
        for i in 0..per {
            let s = r.sample(&mut below);
            if i % 2 == 0 {
                cases.push(s);
                continue;
            }
            let base = if fixed > 0 && below(2) == 0 {
                cases[below(fixed)].clone()
            } else {
                s
            };
            let mut chars: Vec<char> = base.chars().collect();
            let at = below(chars.len().max(1));
            match below(3) {
                0 if !chars.is_empty() => {
                    chars.remove(at);
                }
                1 => chars.insert(at.min(chars.len()), alphabet[below(alphabet.len())]),
                _ if !chars.is_empty() => chars[at] = alphabet[below(alphabet.len())],
                _ => {}
            }
            cases.push(chars.into_iter().collect());
        }
        let out = dir.join(&name);
        std::fs::create_dir_all(&out).unwrap();
        let mut tsv = String::new();
        for (n, s) in cases.iter().enumerate() {
            let verdict = r.matches(s);
            if verdict {
                assert_sound(&g, &name, s);
            }
            let file = format!("{n:05}.txt");
            std::fs::write(out.join(&file), s).unwrap();
            tsv.push_str(&format!("{file}\t{}\n", u8::from(verdict)));
        }
        std::fs::write(out.join("expect.tsv"), tsv).unwrap();
    }
}

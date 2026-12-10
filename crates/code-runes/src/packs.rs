//! The process grammar: core + code, plus any pack files named with
//! `--pack FILE` or in `CODE_RUNES_PACKS` (paths separated by `:`).
//!
//! A pack file is the JSON that [`rune_grammar::load_pack`] reads, with one
//! addition handled here: an `enum` kind may give `"values_file": "menu.txt"`
//! instead of `values`, a path relative to the pack file with one value per
//! line (blank lines and lines starting with `#` are skipped). That keeps a
//! whole menu, catalogue or airport list out of the pack itself.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use rune_grammar::{load_pack_value, Grammar, Pack};

static GRAMMAR: OnceLock<Grammar> = OnceLock::new();

/// Environment variable naming pack files, separated by `:`.
pub const PACKS_ENV: &str = "CODE_RUNES_PACKS";

/// The pack files named in [`PACKS_ENV`].
pub fn env_pack_files() -> Vec<PathBuf> {
    std::env::var_os(PACKS_ENV)
        .map(|v| {
            std::env::split_paths(&v)
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Read one pack file, resolving `values_file` references.
pub fn read_pack(path: &Path) -> Result<&'static Pack, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut v: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let dir = path.parent().unwrap_or(Path::new("."));
    resolve_values_files(&mut v, dir).map_err(|e| format!("{}: {e}", path.display()))?;
    load_pack_value(v).map_err(|e| format!("{}: {e}", path.display()))
}

fn resolve_values_files(v: &mut serde_json::Value, dir: &Path) -> Result<(), String> {
    match v {
        serde_json::Value::Object(m) => {
            if let Some(f) = m.remove("values_file") {
                let name = f.as_str().ok_or("values_file must be a string")?;
                let p = dir.join(name);
                let text =
                    std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
                let vals: Vec<serde_json::Value> = text
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty() && !l.starts_with('#'))
                    .map(|l| serde_json::Value::String(l.to_string()))
                    .collect();
                if m.contains_key("values") {
                    return Err("give values or values_file, not both".into());
                }
                m.insert("values".into(), serde_json::Value::Array(vals));
            }
            for x in m.values_mut() {
                resolve_values_files(x, dir)?;
            }
        }
        serde_json::Value::Array(a) => {
            for x in a {
                resolve_values_files(x, dir)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Core + code + the packs in `files`, then those in [`PACKS_ENV`].
pub fn build(files: &[PathBuf]) -> Result<Grammar, String> {
    let mut packs = Vec::new();
    for f in files.iter().cloned().chain(env_pack_files()) {
        packs.push(read_pack(&f)?);
    }
    Grammar::core_and_code()
        .with_packs(&packs)
        .map_err(|e| e.to_string())
}

/// Fix the process grammar from `--pack` files (and the env). Call once,
/// before [`grammar`]; a second call returns the grammar already fixed.
pub fn init(files: &[PathBuf]) -> Result<Grammar, String> {
    if let Some(g) = GRAMMAR.get() {
        return Ok(*g);
    }
    let g = build(files)?;
    Ok(*GRAMMAR.get_or_init(|| g))
}

/// The process grammar. Without [`init`], it is core + code + the packs in
/// [`PACKS_ENV`]; a pack that fails to load is reported on stderr and the
/// grammar falls back to core + code, so a bad pack never breaks a hook.
pub fn grammar() -> Grammar {
    *GRAMMAR.get_or_init(|| {
        build(&[]).unwrap_or_else(|e| {
            eprintln!("code-runes: {PACKS_ENV}: {e}; using core + code only");
            Grammar::core_and_code()
        })
    })
}

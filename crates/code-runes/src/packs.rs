//! The process grammar: core + code, plus any pack files named with
//! `--pack FILE` or in `CODE_RUNES_PACKS` (paths separated by `:`), under
//! an agreement if one is named with `--agreement FILE` or in
//! `CODE_RUNES_AGREEMENT`.
//!
//! An agreement is what two sides settle on before glyphs mean anything:
//! which packs are loaded, which glyph stands for which rune, which picture
//! draws a glyph, and which glyph pattern stands for a whole stream. Two
//! agreements may give one glyph different meanings; inside one agreement a
//! glyph or pattern has exactly one. The file:
//!
//! ```json
//! {"name": "darjeeling-cafe", "doc": "The cafe's till and pantry",
//!  "packs": ["../packs/cafe.json"],
//!  "glyphs": {"SALESLINE": "💰"},
//!  "pictures": {"SALESLINE": "pics/till.svg"},
//!  "patterns": [{"glyphs": "🧾🪙", "means": "a sale",
//!                "stream": "[SALESLINE:date=2026-12-10:item=tea]"}]}
//! ```
//!
//! `packs` are pack files, relative to the agreement file. `glyphs` gives
//! any intent (core and code included) the glyph it carries here.
//! `pictures` gives an intent's key a picture (`.svg`, `.png` or `.gif`,
//! relative to the agreement file); it is display only, the glyph text stays
//! the glyph. `patterns` are agreed glyph sequences: a line that is exactly
//! one expands to its rune stream. The shape and the checks live in
//! [`rune_grammar::agreement`], shared with the browser build.
//!
//! A pack file is the JSON that [`rune_grammar::load_pack`] reads, with one
//! addition handled here: an `enum` kind may give `"values_file": "menu.txt"`
//! instead of `values`, a path relative to the pack file with one value per
//! line (blank lines and lines starting with `#` are skipped). That keeps a
//! whole menu, catalogue or airport list out of the pack itself.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use rune_grammar::agreement::{Agreement as SharedAgreement, Pattern, RotationSpec};
use rune_grammar::rotation::Rotation;
use rune_grammar::{from_glyphs, load_pack_value, reglyph, Grammar, Pack};

/// The process grammar, and what the agreement in force adds to it.
struct Process {
    grammar: Grammar,
    agreement: Option<&'static str>,
    patterns: Vec<Pattern>,
    /// The keyed rotation, once a key is known.
    rotation: Option<Rotation>,
    /// The agreement asks for rotation but no key was given.
    wants_key: bool,
}

/// Environment variable holding the rotation key.
pub const ROTATION_KEY_ENV: &str = "CODE_RUNES_ROTATION_KEY";

static PROCESS: OnceLock<Process> = OnceLock::new();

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

/// Environment variable naming an agreement file.
pub const AGREEMENT_ENV: &str = "CODE_RUNES_AGREEMENT";

/// An agreement file, read.
#[derive(Debug, Clone)]
pub struct Agreement {
    /// Its name: lowercase letters, digits and `-`, as envelopes cite it.
    pub name: &'static str,
    /// One line on who agreed and for what.
    pub doc: String,
    /// Its packs, in file order.
    pub packs: Vec<&'static Pack>,
    /// Intent name and the glyph it carries under the agreement.
    pub glyphs: Vec<(String, String)>,
    /// Intent name and the picture that draws its key.
    pub pictures: Vec<(String, String)>,
    /// Agreed glyph sequences and the streams they stand for.
    pub patterns: Vec<Pattern>,
    /// Keyed rotation, if the agreement has one (the key may be here or not).
    pub rotation: Option<RotationSpec>,
}

/// Read an agreement file and the packs it names, checking it whole: the
/// file's shape, its glyphs against the packs in force, its pictures (intent,
/// file type, file exists next to the agreement), and its patterns (unique,
/// not an intent's glyph, streams that check clean).
pub fn read_agreement(path: &Path) -> Result<Agreement, String> {
    let at = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let text = std::fs::read_to_string(path).map_err(|e| at(&e))?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| at(&e))?;
    let a = SharedAgreement::from_json(&v).map_err(|e| at(&e))?;
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut packs = Vec::new();
    for p in &a.packs {
        match p {
            serde_json::Value::String(s) => packs.push(read_pack(&dir.join(s))?),
            inline => {
                packs.push(load_pack_value(inline.clone()).map_err(|e| at(&e))?);
            }
        }
    }
    // The grammar in force under this agreement, for its patterns.
    let mut all = Grammar::core_and_code().packs().to_vec();
    all.extend(packs.iter().copied());
    let reglyphed = reglyph(&all, &a.glyphs).map_err(|e| at(&e))?;
    let g =
        Grammar::from_packs(reglyphed).map_err(|e| at(&format!("agreement {}: {e}", a.name)))?;
    a.check(&g).map_err(|e| at(&e))?;
    for (intent, picture) in &a.pictures {
        let p = dir.join(picture);
        if !p.is_file() {
            return Err(at(&format!(
                "picture {picture:?} for {intent}: {} not found",
                p.display()
            )));
        }
    }
    Ok(Agreement {
        name: Box::leak(a.name.into_boxed_str()),
        doc: a.doc,
        packs,
        glyphs: a.glyphs,
        pictures: a.pictures,
        patterns: a.patterns,
        rotation: a.rotation,
    })
}

/// The agreement file named in [`AGREEMENT_ENV`].
pub fn env_agreement() -> Option<PathBuf> {
    std::env::var_os(AGREEMENT_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Core + code + the agreement's packs + `files` (then [`PACKS_ENV`]), with
/// the agreement's glyphs applied, unchecked. With the agreement, if any.
fn assemble(
    agreement: Option<&Path>,
    files: &[PathBuf],
) -> Result<(Vec<&'static Pack>, Option<Agreement>), String> {
    let mut packs: Vec<&'static Pack> = Grammar::core_and_code().packs().to_vec();
    let (mut read, mut at) = (None, None);
    if let Some(path) = agreement.map(Path::to_path_buf).or_else(env_agreement) {
        let a = read_agreement(&path)?;
        packs.extend(a.packs.iter().copied());
        read = Some(a);
        at = Some(path);
    }
    for f in files.iter().cloned().chain(env_pack_files()) {
        packs.push(read_pack(&f)?);
    }
    let glyphs: Vec<(String, String)> = read.as_ref().map(|a| a.glyphs.clone()).unwrap_or_default();
    let packs = reglyph(&packs, &glyphs).map_err(|e| match &at {
        Some(a) => format!("{}: {e}", a.display()),
        None => e.to_string(),
    })?;
    Ok((packs, read))
}

/// Core + code + the agreement's packs + `files` (then [`PACKS_ENV`]), with
/// the agreement's glyphs applied, unchecked. With the agreement's name.
pub fn gather(
    agreement: Option<&Path>,
    files: &[PathBuf],
) -> Result<(Vec<&'static Pack>, Option<&'static str>), String> {
    let (packs, read) = assemble(agreement, files)?;
    Ok((packs, read.map(|a| a.name)))
}

/// The process grammar, and what the agreement adds to it.
fn build_process(
    agreement: Option<&Path>,
    files: &[PathBuf],
    key: Option<&str>,
) -> Result<Process, String> {
    let (packs, read) = assemble(agreement, files)?;
    let name = read.as_ref().map(|a| a.name);
    let (patterns, spec) = read.map(|a| (a.patterns, a.rotation)).unwrap_or_default();
    let grammar = if name.is_none() && packs.len() == Grammar::core_and_code().packs().len() {
        Grammar::core_and_code()
    } else {
        Grammar::from_packs(packs).map_err(|e| match name {
            Some(n) => format!("agreement {n}: {e}"),
            None => e.to_string(),
        })?
    };
    // The key: --rotation-key, then the env, then the agreement's own.
    let env_key = std::env::var(ROTATION_KEY_ENV)
        .ok()
        .filter(|k| !k.is_empty());
    let rotation = spec.as_ref().and_then(|s| {
        key.or(env_key.as_deref())
            .or(s.key.as_deref())
            .map(|k| Rotation::new(&grammar, s.block, k))
    });
    Ok(Process {
        grammar,
        agreement: name,
        patterns,
        wants_key: spec.is_some() && rotation.is_none(),
        rotation,
    })
}

/// Core + code + the packs in `files`, then those in [`PACKS_ENV`], under
/// the agreement in [`AGREEMENT_ENV`] if one is set.
pub fn build(files: &[PathBuf]) -> Result<Grammar, String> {
    build_with(None, files).map(|(g, _)| g)
}

/// The checked grammar, and the agreement's name if any.
pub fn build_with(
    agreement: Option<&Path>,
    files: &[PathBuf],
) -> Result<(Grammar, Option<&'static str>), String> {
    let p = build_process(agreement, files, None)?;
    Ok((p.grammar, p.agreement))
}

/// Fix the process grammar from `--pack` files (and the env). Call once,
/// before [`grammar`]; a second call returns the grammar already fixed.
pub fn init(agreement: Option<&Path>, files: &[PathBuf]) -> Result<Grammar, String> {
    init_with(agreement, files, None)
}

/// [`init`], with `key` for an agreement that rotates (before
/// [`ROTATION_KEY_ENV`] and the agreement's own inline key).
pub fn init_with(
    agreement: Option<&Path>,
    files: &[PathBuf],
    key: Option<&str>,
) -> Result<Grammar, String> {
    if let Some(p) = PROCESS.get() {
        return Ok(p.grammar);
    }
    let p = build_process(agreement, files, key)?;
    if p.wants_key {
        return Err(format!(
            "agreement {} has a rotation: pass --rotation-key or set {ROTATION_KEY_ENV}",
            p.agreement.unwrap_or("(unnamed)")
        ));
    }
    Ok(PROCESS.get_or_init(|| p).grammar)
}

/// The agreement the process grammar was built under, if any.
pub fn agreement_name() -> Option<&'static str> {
    grammar();
    PROCESS.get().and_then(|p| p.agreement)
}

/// The patterns of the agreement in force, if any.
pub fn patterns() -> &'static [Pattern] {
    grammar();
    PROCESS.get().map(|p| p.patterns.as_slice()).unwrap_or(&[])
}

/// `text` with every line that is exactly an agreed pattern replaced by its
/// stream. Without an agreement, or one with no patterns, it is unchanged.
pub fn expand_patterns(text: &str) -> String {
    rune_grammar::agreement::expand(patterns(), text)
}

/// The keyed rotation of the agreement in force, if it has one and a key
/// was given.
pub fn rotation() -> Option<&'static Rotation> {
    grammar();
    PROCESS.get().and_then(|p| p.rotation.as_ref())
}

/// `text` read under the agreement in force: patterns expand, rotated glyphs
/// turn back, and the glyph form becomes ASCII. Without an agreement it is
/// the glyph form read as before.
pub fn decode_stream(text: &str) -> String {
    decode_stream_with(&grammar(), text)
}

/// [`decode_stream`] with an explicit grammar (the process rotation and
/// patterns still apply).
pub fn decode_stream_with(g: &Grammar, text: &str) -> String {
    let text = match rotation() {
        Some(r) => r.decode_stream(patterns(), text),
        None => expand_patterns(text),
    };
    from_glyphs(g, &text)
}

/// The process grammar. Without [`init`], it is core + code + the packs in
/// [`PACKS_ENV`]; a pack that fails to load is reported on stderr and the
/// grammar falls back to core + code, so a bad pack never breaks a hook.
pub fn grammar() -> Grammar {
    PROCESS
        .get_or_init(|| {
            build_process(None, &[], None).unwrap_or_else(|e| {
                eprintln!("code-runes: {e}; using core + code only");
                Process {
                    grammar: Grammar::core_and_code(),
                    agreement: None,
                    patterns: Vec::new(),
                    rotation: None,
                    wants_key: false,
                }
            })
        })
        .grammar
}

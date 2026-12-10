//! Packs from files: a domain writes its own intents as data, and every tool
//! that reads the spec table (validator, writer, FSM, lint, explain, glyphs,
//! JSON export) serves them with no code change.
//!
//! The file is JSON in the same shape as one entry of `packs` in
//! [`crate::Grammar::to_json`], so `code-runes spec --json` output loads back.
//! Two shorthands keep hand-written packs short: `kind` may be a bare name
//! (`"kind": "date"`), and `typed` (default `true`) and `values` (default
//! `{"class": "text"}`) may be left out. Unknown keys are errors, so a typo
//! is caught instead of silently ignored.
//!
//! ```
//! use rune_grammar::{load_pack, parse_line, Grammar};
//!
//! let travel = load_pack(r#"{
//!   "name": "travel",
//!   "intents": [{
//!     "name": "FLIGHTS", "glyph": "✈️", "doc": "Find flights between two airports",
//!     "fields": [
//!       {"field": "one", "name": "from", "required": true, "kind": {"kind": "code", "min": 3, "max": 3}},
//!       {"field": "one", "name": "to", "required": true, "kind": {"kind": "code", "min": 3, "max": 3}},
//!       {"field": "one", "name": "date", "kind": "date"}
//!     ]
//!   }]
//! }"#).unwrap();
//! let g = Grammar::core().with_packs(&[travel]).unwrap();
//! assert!(parse_line(&g, "[FLIGHTS:from=SAN:to=JFK:date=2027-01-15]").is_ok());
//! assert!(parse_line(&g, "[FLIGHTS:from=SAN:to=JFK:date=2027-02-30]").is_err());
//! ```
//!
//! Loaded packs live for the rest of the process (their strings are leaked
//! to `'static`, like the built-in tables). Load each file once.

use std::collections::HashSet;
use std::fmt;

use serde::Deserialize;

use crate::codec::check_value;
use crate::spec::{Field, IntentSpec, Kind, Pack, Role, ValueClass, MAX_PARAMS};

/// Most values one `enum` field may list (a whole menu, every airport code).
pub const MAX_ENUM_VALUES: usize = 20_000;
/// Most intents one pack may hold.
pub const MAX_PACK_INTENTS: usize = 64;

/// Why a pack file was refused. The message names the intent and field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackError(pub String);

impl fmt::Display for PackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PackError {}

fn err<T>(msg: impl Into<String>) -> Result<T, PackError> {
    Err(PackError(msg.into()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PackFile {
    name: String,
    #[serde(default = "yes")]
    typed: bool,
    #[serde(default)]
    values: ValuesFile,
    intents: Vec<IntentFile>,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize, Default)]
#[serde(tag = "class", rename_all = "snake_case", deny_unknown_fields)]
enum ValuesFile {
    #[default]
    Text,
    Token {
        max_len: u16,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IntentFile {
    name: String,
    #[serde(default)]
    glyph: Option<String>,
    #[serde(default)]
    role: RoleFile,
    doc: String,
    #[serde(default)]
    fields: Vec<FieldFile>,
    // Columns that `spec --json` adds; derived, so ignored on load.
    #[serde(default)]
    #[allow(dead_code)]
    fixed: Option<serde_json::Value>,
    #[serde(default)]
    #[allow(dead_code)]
    stems: Option<serde_json::Value>,
}

#[derive(Deserialize, Default, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum RoleFile {
    #[default]
    Cognitive,
    Read,
    Write,
    Shell,
    Message,
}

#[derive(Deserialize)]
#[serde(tag = "field", rename_all = "snake_case", deny_unknown_fields)]
enum FieldFile {
    One {
        name: String,
        #[serde(default)]
        required: bool,
        #[serde(default)]
        kind: KindFile,
    },
    List {
        stem: String,
        #[serde(default)]
        plural: Option<String>,
        #[serde(default)]
        min: u8,
        #[serde(default)]
        kind: KindFile,
    },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum KindFile {
    Name(String),
    Full(KindFull),
}

impl Default for KindFile {
    fn default() -> Self {
        KindFile::Name("any".into())
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum KindFull {
    Any,
    Bool,
    IntRange { min: u64, max: u64 },
    Path,
    Span,
    Enum { values: Vec<String> },
    Date,
    Time,
    Money,
    Code { min: u8, max: u8 },
}

/// A glyph is any short symbol: an emoji, a letter from any script, a
/// Private Use Area code point drawn by your own font.
pub(crate) fn check_glyph(at: &str, g: &str) -> Result<(), PackError> {
    if g.is_empty()
        || g.len() > 32
        || g.chars()
            .any(|c| c.is_whitespace() || c.is_control() || ":[]=".contains(c))
    {
        return err(format!(
            "{at}: glyph {g:?} must be a short symbol without spaces or : [ ] ="
        ));
    }
    Ok(())
}

/// `packs` with some glyphs changed, for an agreement: `glyphs` pairs an
/// intent name (in any of `packs`, core and code included) with the glyph
/// it carries under the agreement. The packs keep their names and order;
/// only the changed ones are copied. Check the result with
/// [`crate::Grammar::from_packs`], since a new glyph can clash.
pub fn reglyph(
    packs: &[&'static Pack],
    glyphs: &[(String, String)],
) -> Result<Vec<&'static Pack>, PackError> {
    let mut left: Vec<&(String, String)> = glyphs.iter().collect();
    let mut out = Vec::with_capacity(packs.len());
    for &p in packs {
        if !p
            .intents
            .iter()
            .any(|i| left.iter().any(|(n, _)| n == i.name))
        {
            out.push(p);
            continue;
        }
        let mut intents: Vec<IntentSpec> = p.intents.to_vec();
        for it in &mut intents {
            if let Some(pos) = left.iter().position(|(n, _)| n == it.name) {
                let (name, g) = left.remove(pos);
                check_glyph(name, g)?;
                it.glyph = Some(leak(g.clone()));
            }
        }
        out.push(Box::leak(Box::new(Pack {
            intents: Box::leak(intents.into_boxed_slice()),
            ..*p
        })));
    }
    if let Some((name, _)) = left.first() {
        return err(format!("glyph given for {name}, which no loaded pack has"));
    }
    Ok(out)
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn word(s: &str, ok: impl Fn(u8) -> bool, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.bytes().all(ok)
}

/// Load one pack from its JSON text, checked as described in the module docs.
pub fn load_pack(json: &str) -> Result<&'static Pack, PackError> {
    let file: PackFile =
        serde_json::from_str(json).map_err(|e| PackError(format!("pack file: {e}")))?;
    build(file)
}

/// [`load_pack`] from an already-parsed JSON value.
pub fn load_pack_value(v: serde_json::Value) -> Result<&'static Pack, PackError> {
    let file: PackFile =
        serde_json::from_value(v).map_err(|e| PackError(format!("pack file: {e}")))?;
    build(file)
}

fn build(file: PackFile) -> Result<&'static Pack, PackError> {
    if !word(
        &file.name,
        |b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_',
        32,
    ) || !file.name.as_bytes()[0].is_ascii_lowercase()
    {
        return err(format!(
            "pack name {:?}: want lowercase letters, digits or _, starting with a letter",
            file.name
        ));
    }
    let values = match file.values {
        ValuesFile::Text => ValueClass::Text,
        ValuesFile::Token { max_len } if (1..=255).contains(&max_len) => {
            ValueClass::Token { max_len }
        }
        ValuesFile::Token { max_len } => {
            return err(format!("values.max_len {max_len}: want 1..=255"))
        }
    };
    if file.intents.is_empty() || file.intents.len() > MAX_PACK_INTENTS {
        return err(format!(
            "pack {}: want 1 to {MAX_PACK_INTENTS} intents",
            file.name
        ));
    }
    let mut intents = Vec::with_capacity(file.intents.len());
    for it in file.intents {
        intents.push(build_intent(&file.name, values, it)?);
    }
    let pack = Pack {
        name: leak(file.name),
        values,
        typed: file.typed,
        intents: Box::leak(intents.into_boxed_slice()),
    };
    check_names(&[&pack])?;
    Ok(Box::leak(Box::new(pack)))
}

fn build_intent(pack: &str, values: ValueClass, it: IntentFile) -> Result<IntentSpec, PackError> {
    let at = format!("{pack}.{}", it.name);
    if !word(&it.name, |b| b.is_ascii_uppercase(), 32) {
        return err(format!(
            "{at}: an intent name is 1 to 32 capital letters A-Z"
        ));
    }
    if it.doc.trim().is_empty() || it.doc.len() > 200 || it.doc.contains(['\n', '\r']) {
        return err(format!("{at}: doc is one line of 1 to 200 bytes"));
    }
    if let Some(g) = &it.glyph {
        check_glyph(&at, g)?;
    }
    let mut keys = HashSet::new();
    let mut fixed = 0usize;
    let mut fields = Vec::with_capacity(it.fields.len());
    for f in it.fields {
        let (key, field) = match f {
            FieldFile::One {
                name,
                required,
                kind,
            } => {
                fixed += 1;
                let kind = build_kind(&at, &name, values, kind)?;
                (
                    name.clone(),
                    Field::One {
                        name: leak(name),
                        required,
                        kind,
                    },
                )
            }
            FieldFile::List {
                stem,
                plural,
                min,
                kind,
            } => {
                let kind = build_kind(&at, &stem, values, kind)?;
                let plural = plural.unwrap_or_else(|| format!("{stem}s"));
                if !word(&plural, |b| b.is_ascii_lowercase() || b == b'_', 40) {
                    return err(format!(
                        "{at}.{stem}: plural {plural:?} must be lowercase letters or _"
                    ));
                }
                if usize::from(min) > usize::from(MAX_PARAMS) {
                    return err(format!("{at}.{stem}: min {min} is more than the {MAX_PARAMS} params a rune may carry"));
                }
                (
                    stem.clone(),
                    Field::List {
                        stem: leak(stem),
                        plural: leak(plural),
                        min,
                        kind,
                    },
                )
            }
        };
        // Keys are lowercase letters and _ only: digits mark list indices.
        if !word(&key, |b| b.is_ascii_lowercase() || b == b'_', 32) {
            return err(format!(
                "{at}: key {key:?} must be 1 to 32 lowercase letters or _"
            ));
        }
        if !keys.insert(key.clone()) {
            return err(format!("{at}: key {key:?} appears twice"));
        }
        fields.push(field);
    }
    if fixed > usize::from(MAX_PARAMS) {
        return err(format!(
            "{at}: {fixed} fields, but a rune carries at most {MAX_PARAMS} params"
        ));
    }
    let role = match it.role {
        RoleFile::Cognitive => Role::Cognitive,
        RoleFile::Read => Role::Read,
        RoleFile::Write => Role::Write,
        RoleFile::Shell => Role::Shell,
        RoleFile::Message => Role::Message,
    };
    Ok(IntentSpec {
        name: leak(it.name),
        glyph: it.glyph.map(leak),
        role,
        doc: leak(it.doc),
        fields: Box::leak(fields.into_boxed_slice()),
    })
}

fn build_kind(at: &str, key: &str, values: ValueClass, k: KindFile) -> Result<Kind, PackError> {
    let full = match k {
        KindFile::Full(f) => f,
        KindFile::Name(n) => match n.as_str() {
            "any" => KindFull::Any,
            "bool" => KindFull::Bool,
            "path" => KindFull::Path,
            "span" => KindFull::Span,
            "date" => KindFull::Date,
            "time" => KindFull::Time,
            "money" => KindFull::Money,
            other => {
                return err(format!(
                    "{at}.{key}: kind {other:?} needs its parameters, or is unknown (any bool path span date time money; int_range code enum take an object)"
                ))
            }
        },
    };
    Ok(match full {
        KindFull::Any => Kind::Any,
        KindFull::Bool => Kind::Bool,
        KindFull::Path => Kind::Path,
        KindFull::Span => Kind::Span,
        KindFull::Date => Kind::Date,
        KindFull::Time => Kind::Time,
        KindFull::Money => Kind::Money,
        KindFull::IntRange { min, max } => {
            if min > max {
                return err(format!(
                    "{at}.{key}: int_range min {min} is above max {max}"
                ));
            }
            Kind::IntRange { min, max }
        }
        KindFull::Code { min, max } => {
            if min == 0 || min > max || max > 64 {
                return err(format!("{at}.{key}: code wants 1 <= min <= max <= 64"));
            }
            Kind::Code { min, max }
        }
        KindFull::Enum { values: vals } => {
            if vals.is_empty() || vals.len() > MAX_ENUM_VALUES {
                return err(format!(
                    "{at}.{key}: enum wants 1 to {MAX_ENUM_VALUES} values"
                ));
            }
            let mut seen = HashSet::new();
            for v in &vals {
                if v.is_empty() || check_value(values, v).is_err() {
                    return err(format!(
                        "{at}.{key}: enum value {v:?} is not a valid value in this pack"
                    ));
                }
                if !seen.insert(v.as_str()) {
                    return err(format!("{at}.{key}: enum value {v:?} appears twice"));
                }
            }
            let leaked: Vec<&'static str> = vals.into_iter().map(leak).collect();
            Kind::Enum {
                values: Box::leak(leaked.into_boxed_slice()),
            }
        }
    })
}

/// Intent names unique and prefix-free (the FSM ends a name at the first
/// exact match), glyphs unique, pack names unique, across `packs`.
pub(crate) fn check_names(packs: &[&Pack]) -> Result<(), PackError> {
    match pack_clashes(packs).into_iter().next() {
        Some(c) => Err(PackError(c.to_string())),
        None => Ok(()),
    }
}

/// One reason a set of packs can't be loaded together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Clash {
    /// Two packs share a name.
    PackName(&'static str),
    /// One intent name in two packs: `(name, pack, other pack)`.
    Name(&'static str, &'static str, &'static str),
    /// One name is a prefix of another: `(shorter, its pack, longer, its pack)`.
    Prefix(&'static str, &'static str, &'static str, &'static str),
    /// One glyph (`U+FE0F` ignored) on two intents: `(glyph, first, second)`.
    Glyph(&'static str, &'static str, &'static str),
}

impl std::fmt::Display for Clash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Clash::PackName(n) => write!(f, "two packs are named {n:?}"),
            Clash::Name(n, a, b) => write!(f, "intent {n} is in both {a} and {b}"),
            Clash::Prefix(a, pa, b, pb) => write!(
                f,
                "intent names {a} ({pa}) and {b} ({pb}): one is a prefix of the other, which the grammar can't tell apart"
            ),
            Clash::Glyph(g, a, b) => write!(f, "glyph {g} is used by both {a} and {b}"),
        }
    }
}

/// Every clash among `packs`, in load order: what stops them loading
/// together. Empty means [`crate::Grammar::with_packs`] accepts them.
pub fn pack_clashes(packs: &[&Pack]) -> Vec<Clash> {
    let mut out = Vec::new();
    let mut pack_names = HashSet::new();
    for p in packs {
        if !pack_names.insert(p.name) {
            out.push(Clash::PackName(p.name));
        }
    }
    let all: Vec<(&'static str, &'static IntentSpec)> = packs
        .iter()
        .flat_map(|p| p.intents.iter().map(move |i| (p.name, i)))
        .collect();
    let mut glyphs: Vec<(&'static str, &'static str)> = Vec::new();
    for (i, (pa, a)) in all.iter().enumerate() {
        for (pb, b) in &all[i + 1..] {
            if a.name == b.name {
                out.push(Clash::Name(a.name, pa, pb));
            } else if b.name.starts_with(a.name) {
                out.push(Clash::Prefix(a.name, pa, b.name, pb));
            } else if a.name.starts_with(b.name) {
                out.push(Clash::Prefix(b.name, pb, a.name, pa));
            }
        }
        if let Some(g) = a.glyph {
            let bare = g.trim_end_matches('\u{FE0F}');
            if let Some((other, _)) = glyphs.iter().find(|(_, x)| *x == bare) {
                out.push(Clash::Glyph(g, other, a.name));
            }
            glyphs.push((a.name, bare));
        }
    }
    out
}

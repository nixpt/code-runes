//! The spec: every intent, its fields in canonical order, and the value rules.
//!
//! This table is the single source of truth. The parser, the writer, the
//! validator, the FSM, the glyph line and the JSON export all read it; none
//! of them keeps its own copy of a key set.

use serde::Serialize;

/// Hard cap on `key=value` pairs in one op. Shared by every pack.
///
/// It bounds decode length for grammar-confined generation: without it a
/// model can loop `step0=a:step1=b:...` forever while staying valid.
pub const MAX_PARAMS: u8 = 12;

/// What bytes a value may hold. The grammar (validator and FSM) enforces this.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "class", rename_all = "snake_case")]
pub enum ValueClass {
    /// Core rule: any byte `>= 0x20` except `:`, `[` and `]`. May be empty.
    /// Spaces and `=` are allowed; non-ASCII UTF-8 passes through.
    Text,
    /// Token rule: 1..=`max_len` bytes of printable ASCII `0x21..=0x7E`
    /// except `:`, `=`, `[` and `]`. No spaces, so a value cannot be a
    /// sentence. Write a literal space or delimiter as a percent escape
    /// (`%20`, `%3A`, `%3D`, `%5B`, `%5D`, `%25`).
    Token {
        /// Longest value allowed, in bytes.
        max_len: u16,
    },
}

/// What a single value means.
///
/// In a pack with `typed: true` the grammar itself (validator and FSM)
/// enforces [`Kind::Bool`], [`Kind::Enum`] and [`Kind::IntRange`] through
/// [`Kind::value_ok`] and [`Kind::value_prefix_ok`]. Everywhere else kinds
/// are checked by [`crate::lint`] only, above the grammar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kind {
    /// Free value (within the pack's [`ValueClass`]).
    Any,
    /// `true` or `false`.
    Bool,
    /// Unsigned decimal integer in `min..=max`, no leading zeros.
    IntRange {
        /// Smallest allowed value.
        min: u64,
        /// Largest allowed value.
        max: u64,
    },
    /// A file path relative to the working root (no `..`, not absolute).
    Path,
    /// `path` or `path#START-END` (1-based, inclusive lines).
    Span,
    /// One of a closed set of words.
    Enum {
        /// The allowed words.
        values: &'static [&'static str],
    },
    /// A calendar date, `YYYY-MM-DD` (a real day: no February 30).
    Date,
    /// A 24-hour clock time, `HHMM` (`0930`, `2359`). Four digits, because
    /// `:` is the field separator.
    Time,
    /// An amount with its ISO 4217 currency, `USD129.50`: three capital
    /// letters, a whole number without leading zeros, and up to two decimals.
    Money,
    /// A code of capital letters and digits, `min..=max` long: an airport
    /// (`SAN`), a SKU (`AB12C`), a bin (`A07`).
    Code {
        /// Shortest allowed code.
        min: u8,
        /// Longest allowed code.
        max: u8,
    },
}

/// Days in `month` (1-12) of `year`, Gregorian.
fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Can `p` grow into a `YYYY-MM-DD` date?
fn date_prefix_ok(p: &str) -> bool {
    let b = p.as_bytes();
    if b.len() > 10 {
        return false;
    }
    for (i, &c) in b.iter().enumerate() {
        let ok = if i == 4 || i == 7 {
            c == b'-'
        } else {
            c.is_ascii_digit()
        };
        if !ok {
            return false;
        }
    }
    let d = |i: usize| u32::from(b[i] - b'0');
    // Month: 01..=12.
    if b.len() > 5 && d(5) > 1 {
        return false;
    }
    let month = if b.len() > 6 {
        let m = d(5) * 10 + d(6);
        if !(1..=12).contains(&m) {
            return false;
        }
        Some(m)
    } else {
        None
    };
    // Day: 01..=days in the month (the year decides February). A month
    // is only known once the whole year is, so b[0..4] exists here.
    let dim = month
        .map(|m| days_in_month(d(0) * 1000 + d(1) * 100 + d(2) * 10 + d(3), m))
        .unwrap_or(31);
    if b.len() > 8 && d(8) * 10 > dim {
        return false;
    }
    if b.len() > 9 {
        let day = d(8) * 10 + d(9);
        if day == 0 || day > dim {
            return false;
        }
    }
    true
}

/// Can `p` grow into an `HHMM` time?
fn time_prefix_ok(p: &str) -> bool {
    let b = p.as_bytes();
    b.len() <= 4
        && b.iter().all(u8::is_ascii_digit)
        && b.first().map_or(true, |&h| h <= b'2')
        && (b.len() < 2 || b[0] < b'2' || b[1] <= b'3')
        && b.get(2).map_or(true, |&m| m <= b'5')
}

/// Can `p` grow into a money value (`USD129.50`)?
fn money_prefix_ok(p: &str) -> bool {
    let b = p.as_bytes();
    let cur = &b[..b.len().min(3)];
    if !cur.iter().all(u8::is_ascii_uppercase) {
        return false;
    }
    let amount = &b[cur.len()..];
    let (whole, frac) = match amount.iter().position(|&c| c == b'.') {
        Some(i) => (&amount[..i], Some(&amount[i + 1..])),
        None => (amount, None),
    };
    if !whole.iter().all(u8::is_ascii_digit) || whole.len() > 12 {
        return false;
    }
    if whole.len() > 1 && whole[0] == b'0' {
        return false;
    }
    match frac {
        None => true,
        Some(f) => !whole.is_empty() && f.len() <= 2 && f.iter().all(u8::is_ascii_digit),
    }
}

impl Kind {
    /// Is this kind enforced by the grammar in a typed pack?
    pub fn grammar_checked(&self) -> bool {
        matches!(
            self,
            Kind::Bool
                | Kind::IntRange { .. }
                | Kind::Enum { .. }
                | Kind::Date
                | Kind::Time
                | Kind::Money
                | Kind::Code { .. }
        )
    }

    /// Is `v` a complete value of this kind? Kinds that are not
    /// [`Self::grammar_checked`] accept anything here.
    pub fn value_ok(&self, v: &str) -> bool {
        match self {
            Kind::Bool => v == "true" || v == "false",
            Kind::Enum { values } => values.contains(&v),
            Kind::Date => v.len() == 10 && date_prefix_ok(v),
            Kind::Time => v.len() == 4 && time_prefix_ok(v),
            Kind::Money => money_prefix_ok(v) && v.len() > 3 && !v.ends_with('.'),
            Kind::Code { min, max } => {
                (usize::from(*min)..=usize::from(*max)).contains(&v.len())
                    && v.bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            }
            Kind::IntRange { min, max } => {
                !v.is_empty()
                    && v.bytes().all(|b| b.is_ascii_digit())
                    && (v == "0" || !v.starts_with('0'))
                    && v.parse::<u64>().is_ok_and(|n| n >= *min && n <= *max)
            }
            _ => true,
        }
    }

    /// Can `p` still grow into a value of this kind? Every prefix of a value
    /// that passes [`Self::value_ok`] passes this, which is what lets the
    /// FSM admit exactly what the validator accepts; and nothing else does
    /// for the checked kinds, so a confined decoder never writes a value
    /// it cannot finish (`max=0` when the range starts at 1).
    pub fn value_prefix_ok(&self, p: &str) -> bool {
        match self {
            Kind::Bool => "true".starts_with(p) || "false".starts_with(p),
            Kind::Enum { values } => values.iter().any(|v| v.starts_with(p)),
            Kind::Date => date_prefix_ok(p),
            Kind::Time => time_prefix_ok(p),
            Kind::Money => money_prefix_ok(p),
            Kind::Code { min, max } => {
                min <= max
                    && *max > 0
                    && p.len() <= usize::from(*max)
                    && p.bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            }
            Kind::IntRange { min, max } => {
                if p.is_empty() {
                    return min <= max;
                }
                if !p.bytes().all(|b| b.is_ascii_digit()) {
                    return false;
                }
                if p.starts_with('0') {
                    // `0` cannot grow (no leading zeros), so it must be a value.
                    return p == "0" && *min == 0;
                }
                // Some value in min..=max starts with these digits: one of
                // the ranges p*10^k ..= p*10^k + 10^k - 1 meets min..=max.
                let Ok(mut lo) = p.parse::<u64>() else {
                    return false;
                };
                let mut width: u64 = 1;
                while lo <= *max {
                    if lo.saturating_add(width - 1) >= *min {
                        return true;
                    }
                    match (lo.checked_mul(10), width.checked_mul(10)) {
                        (Some(l), Some(w)) => (lo, width) = (l, w),
                        _ => break,
                    }
                }
                false
            }
            _ => true,
        }
    }
}

/// One field of an intent, in canonical order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "field", rename_all = "snake_case")]
pub enum Field {
    /// A single `name=value` pair.
    One {
        /// The wire key.
        name: &'static str,
        /// Whether [`crate::lint`] reports the field when it is absent.
        required: bool,
        /// What the value means.
        kind: Kind,
    },
    /// A list written as `stem0=..:stem1=..`, indices from 0 and contiguous.
    /// `plural` is the name used in structured records (`steps`, `criteria`).
    List {
        /// The key stem; the wire key is the stem plus an index (`step0`).
        stem: &'static str,
        /// The name in structured records (`steps`).
        plural: &'static str,
        /// Fewest items [`crate::lint`] accepts.
        min: u8,
        /// What each item means.
        kind: Kind,
    },
}

impl Field {
    /// The wire key (fixed name) or stem.
    pub fn key(&self) -> &'static str {
        match self {
            Field::One { name, .. } => name,
            Field::List { stem, .. } => stem,
        }
    }

    /// The structured-record name (`target`, `steps`).
    pub fn record_name(&self) -> &'static str {
        match self {
            Field::One { name, .. } => name,
            Field::List { plural, .. } => plural,
        }
    }

    /// What the value (or each list item) means.
    pub fn kind(&self) -> Kind {
        match self {
            Field::One { kind, .. } | Field::List { kind, .. } => *kind,
        }
    }
}

/// What carrying out an intent does. Lets a runtime decide what it may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// A reasoning step (the 11 core intents). Nothing to execute.
    Cognitive,
    /// Reads files only. Safe to batch-execute.
    Read,
    /// Changes files. Must go through the agent's own audited edit tool.
    Write,
    /// Runs a process. Must go through the agent's own audited shell tool.
    Shell,
    /// A pointer-only message between agents (orders, reports).
    Message,
}

/// One intent: its wire name, glyph, role and fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct IntentSpec {
    /// Uppercase wire name (`SEARCH`, `READ`).
    pub name: &'static str,
    /// Optional glyph for the human-facing glyph line.
    pub glyph: Option<&'static str>,
    /// What carrying the intent out does.
    pub role: Role,
    /// One-line description, shown by `spec` listings.
    pub doc: &'static str,
    /// Fields in canonical order.
    pub fields: &'static [Field],
}

impl IntentSpec {
    /// Fixed key names, in canonical order (the `fixed` column decoders vendor).
    pub fn fixed_keys(&self) -> Vec<&'static str> {
        self.fields
            .iter()
            .filter_map(|f| match f {
                Field::One { name, .. } => Some(*name),
                Field::List { .. } => None,
            })
            .collect()
    }

    /// Numbered-list stems, in canonical order (the `stems` column decoders vendor).
    pub fn stems(&self) -> Vec<&'static str> {
        self.fields
            .iter()
            .filter_map(|f| match f {
                Field::List { stem, .. } => Some(*stem),
                Field::One { .. } => None,
            })
            .collect()
    }

    /// Which field a wire key belongs to, and its list index if any.
    pub fn field_for_key(&self, key: &str) -> Option<(usize, Option<usize>)> {
        for (i, f) in self.fields.iter().enumerate() {
            match f {
                Field::One { name, .. } if *name == key => return Some((i, None)),
                Field::List { stem, .. } => {
                    if let Some(digits) = key.strip_prefix(stem) {
                        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                            // Grammar admits any digit run; the index is
                            // saturated so `step99999999999` still maps.
                            let idx = digits.parse::<usize>().unwrap_or(usize::MAX);
                            return Some((i, Some(idx)));
                        }
                    }
                }
                _ => {}
            }
        }
        None
    }
}

/// A pack: a named set of intents sharing one value class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Pack {
    /// Pack name (`core`, `code`).
    pub name: &'static str,
    /// What bytes a value may hold in this pack.
    pub values: ValueClass,
    /// When true the grammar enforces [`Kind::grammar_checked`] kinds.
    pub typed: bool,
    /// The intents, in listing order.
    pub intents: &'static [IntentSpec],
}

use Field::{List, One};
use Kind::*;

const fn one(name: &'static str, required: bool, kind: Kind) -> Field {
    One {
        name,
        required,
        kind,
    }
}

const fn list(stem: &'static str, plural: &'static str, min: u8, kind: Kind) -> Field {
    List {
        stem,
        plural,
        min,
        kind,
    }
}

/// The 11 core intents. Field order is the canonical wire order and must not
/// change: it is byte-compatible with the existing rune streams and with the
/// key sets vendored by grammar-confined decoders.
pub static CORE: Pack = Pack {
    name: "core",
    values: ValueClass::Text,
    // Untyped: the core wire accepts any text value for every key, so
    // existing decoders and streams keep their exact language.
    typed: false,
    intents: &[
        IntentSpec {
            name: "SEARCH",
            glyph: Some("\u{1F50D}\u{FE0F}"),
            role: Role::Cognitive,
            doc: "Retrieve information",
            fields: &[one("target", true, Any), one("constraint", false, Any)],
        },
        IntentSpec {
            name: "PLAN",
            glyph: Some("\u{1F4CB}\u{FE0F}"),
            role: Role::Cognitive,
            doc: "Create a strategy",
            fields: &[one("goal", true, Any), list("step", "steps", 0, Any)],
        },
        IntentSpec {
            name: "REASON",
            glyph: Some("\u{1F9E0}\u{FE0F}"),
            role: Role::Cognitive,
            doc: "Apply logic to reach a conclusion",
            fields: &[one("method", true, Any), list("premise", "premise", 0, Any)],
        },
        IntentSpec {
            name: "COMPARE",
            glyph: Some("\u{2696}\u{FE0F}"),
            role: Role::Cognitive,
            doc: "Evaluate alternatives against criteria",
            fields: &[
                list("subject", "subjects", 0, Any),
                list("criterion", "criteria", 0, Any),
            ],
        },
        IntentSpec {
            name: "VERIFY",
            glyph: Some("\u{2705}\u{FE0F}"),
            role: Role::Cognitive,
            doc: "Check correctness against evidence",
            fields: &[
                one("claim", true, Any),
                list("evidence", "evidence", 0, Any),
            ],
        },
        IntentSpec {
            name: "REFLECT",
            glyph: Some("\u{1F441}\u{FE0F}"),
            role: Role::Cognitive,
            doc: "Introspect or evaluate an outcome",
            fields: &[one("subject", true, Any), one("question", true, Any)],
        },
        IntentSpec {
            name: "RECALL",
            glyph: Some("\u{1F4BE}\u{FE0F}"),
            role: Role::Cognitive,
            doc: "Access stored knowledge by key",
            fields: &[one("key", true, Any), one("context", false, Any)],
        },
        IntentSpec {
            name: "CREATE",
            glyph: Some("\u{1F4A1}\u{FE0F}"),
            role: Role::Cognitive,
            doc: "Generate new content",
            fields: &[
                one("pattern", true, Any),
                list("constraint", "constraints", 0, Any),
            ],
        },
        IntentSpec {
            name: "EXECUTE",
            glyph: Some("\u{26A1}\u{FE0F}"),
            role: Role::Cognitive,
            doc: "Perform an action",
            fields: &[one("task", true, Any), one("async", true, Bool)],
        },
        IntentSpec {
            name: "ASK",
            glyph: Some("\u{2753}"),
            role: Role::Cognitive,
            doc: "Ask a direct question",
            fields: &[one("question", true, Any), one("scope", false, Any)],
        },
        IntentSpec {
            name: "SUMMARIZE",
            glyph: Some("\u{1F5DC}\u{FE0F}"),
            role: Role::Cognitive,
            doc: "Condense many inputs into one",
            fields: &[list("input", "inputs", 0, Any), one("focus", false, Any)],
        },
    ],
};

/// Max bytes in one code-pack token value.
pub const CODE_TOKEN_MAX: u16 = 96;

const DEF_KINDS: &[&str] = &[
    "fn",
    "struct",
    "enum",
    "trait",
    "type",
    "const",
    "static",
    "mod",
    "macro",
    "class",
    "def",
    "function",
    "interface",
];

/// The coding domain pack. Additive: none of these names is a core intent,
/// and none is a prefix of another name in either pack. Values are tokens,
/// one fact per field.
pub static CODE: Pack = Pack {
    name: "code",
    values: ValueClass::Token {
        max_len: CODE_TOKEN_MAX,
    },
    typed: true,
    intents: &[
        IntentSpec {
            name: "READ",
            glyph: Some("\u{1F4D6}\u{FE0F}"),
            role: Role::Read,
            doc: "Read up to 12 files or line spans in one op",
            fields: &[list("span", "spans", 1, Span)],
        },
        IntentSpec {
            name: "GREP",
            glyph: Some("\u{1F526}\u{FE0F}"),
            role: Role::Read,
            doc: "Find lines matching a regex, optionally limited by glob and scope",
            fields: &[
                one("pattern", true, Any),
                one("glob", false, Any),
                one("scope", false, Path),
                one("max", false, IntRange { min: 1, max: 1000 }),
            ],
        },
        IntentSpec {
            name: "DEF",
            glyph: Some("\u{1F4CD}\u{FE0F}"),
            role: Role::Read,
            doc: "Find where a symbol is defined",
            fields: &[
                one("symbol", true, Any),
                one("kind", false, Enum { values: DEF_KINDS }),
                one("scope", false, Path),
            ],
        },
        IntentSpec {
            name: "REFS",
            glyph: Some("\u{1F517}\u{FE0F}"),
            role: Role::Read,
            doc: "Find whole-word uses of a symbol",
            fields: &[
                one("symbol", true, Any),
                one("scope", false, Path),
                one("max", false, IntRange { min: 1, max: 1000 }),
            ],
        },
        IntentSpec {
            name: "LIST",
            glyph: Some("\u{1F5C2}\u{FE0F}"),
            role: Role::Read,
            doc: "List files under a directory, optionally filtered by glob",
            fields: &[
                one("scope", false, Path),
                one("glob", false, Any),
                one("depth", false, IntRange { min: 1, max: 64 }),
                one("max", false, IntRange { min: 1, max: 1000 }),
            ],
        },
        IntentSpec {
            name: "OUTLINE",
            glyph: Some("\u{1F5FA}\u{FE0F}"),
            role: Role::Read,
            doc: "List the definitions in each file, with line numbers",
            fields: &[list("path", "paths", 1, Path)],
        },
        IntentSpec {
            name: "EDIT",
            glyph: Some("\u{270F}\u{FE0F}"),
            role: Role::Write,
            doc: "Name an edit site; the agent's own edit tool performs it",
            fields: &[
                one("span", true, Span),
                one(
                    "action",
                    true,
                    Enum {
                        values: &["replace", "insert", "delete"],
                    },
                ),
            ],
        },
        IntentSpec {
            name: "TEST",
            glyph: Some("\u{1F9EA}\u{FE0F}"),
            role: Role::Shell,
            doc: "Name tests to run; the agent's own shell tool runs them",
            fields: &[
                one(
                    "runner",
                    true,
                    Enum {
                        values: &["cargo", "pytest", "npm", "go", "make"],
                    },
                ),
                list("target", "targets", 0, Any),
            ],
        },
        IntentSpec {
            name: "WORK",
            glyph: Some("\u{1F4DD}\u{FE0F}"),
            role: Role::Message,
            doc: "A work order that points: ticket, repo, files, done condition",
            fields: &[
                one("ticket", true, Any),
                one("repo", false, Path),
                one("done_when", false, Any),
                list("file", "files", 0, Path),
            ],
        },
        IntentSpec {
            name: "REPORT",
            glyph: Some("\u{1F4E8}\u{FE0F}"),
            role: Role::Message,
            doc: "A work report, one fact per field",
            fields: &[
                one("ticket", false, Any),
                one("commit", false, Any),
                one("branch", false, Any),
                one("tests", false, Any),
                one(
                    "gate",
                    false,
                    Enum {
                        values: &["green", "red", "skipped"],
                    },
                ),
                list("file", "files", 0, Path),
            ],
        },
    ],
};

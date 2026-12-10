//! Parser (validator), writer, canonical lint and glyph line.

use std::fmt;

use crate::spec::{Field, Kind, Pack, ValueClass, MAX_PARAMS};
use crate::Grammar;

/// One rune operation as it appears on the wire: intent plus ordered params.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Op {
    /// Uppercase intent name.
    pub intent: String,
    /// `(key, value)` pairs in wire order.
    pub params: Vec<(String, String)>,
}

impl Op {
    /// The compact wire form `[INTENT:k=v:k=v]` (or `[INTENT]`).
    pub fn to_compact(&self) -> String {
        let mut s = String::with_capacity(2 + self.intent.len() + self.params.len() * 16);
        s.push('[');
        s.push_str(&self.intent);
        for (k, v) in &self.params {
            s.push(':');
            s.push_str(k);
            s.push('=');
            s.push_str(v);
        }
        s.push(']');
        s
    }

    /// First value for a fixed key, as written on the wire.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Values of a numbered list (`stem0`, `stem1`, ...) in index order.
    pub fn list(&self, stem: &str) -> Vec<&str> {
        let mut items: Vec<(usize, &str)> = self
            .params
            .iter()
            .filter_map(|(k, v)| {
                let digits = k.strip_prefix(stem)?;
                if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                Some((digits.parse().unwrap_or(usize::MAX), v.as_str()))
            })
            .collect();
        items.sort_by_key(|(i, _)| *i);
        items.into_iter().map(|(_, v)| v).collect()
    }
}

/// Render a stream of ops, one per line.
pub fn to_compact_stream(ops: &[Op]) -> String {
    ops.iter()
        .map(Op::to_compact)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Why a line is not a rune in this grammar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// The line is empty or only whitespace.
    Empty,
    /// The line is not `[...]` (after optional leading spaces or tabs).
    NotBracketed,
    /// The intent name is not in the grammar.
    UnknownIntent(String),
    /// A param is not `key=value`.
    MalformedParam(String),
    /// The key is not a field (or list stem plus index) of the intent.
    UnknownKey {
        /// The intent.
        intent: String,
        /// The offending key.
        key: String,
    },
    /// A fixed key appears a second time.
    DuplicateKey {
        /// The intent.
        intent: String,
        /// The repeated key.
        key: String,
    },
    /// A list key is not the next index of its list. List keys count from
    /// 0 in the order they appear, without gaps, repeats or leading zeros.
    ListIndex {
        /// The offending key.
        key: String,
        /// The key the list needed here.
        expected: String,
    },
    /// More than [`crate::MAX_PARAMS`] params.
    TooManyParams(usize),
    /// The value breaks the pack's value class or a grammar-checked kind.
    BadValue {
        /// The key whose value is bad.
        key: String,
        /// Why.
        reason: &'static str,
    },
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::Empty => write!(f, "empty line"),
            ParseError::NotBracketed => {
                write!(f, "not a single [INTENT:key=value] op (brackets)")
            }
            ParseError::UnknownIntent(n) => write!(f, "unknown intent {n:?}"),
            ParseError::MalformedParam(p) => write!(f, "malformed param {p:?} (want key=value)"),
            ParseError::UnknownKey { intent, key } => {
                write!(f, "{intent} has no key {key:?}")
            }
            ParseError::DuplicateKey { intent, key } => {
                write!(f, "{intent} repeats key {key:?}; each key appears once")
            }
            ParseError::ListIndex { key, expected } => {
                write!(f, "list key {key:?} out of sequence; want {expected:?}")
            }
            ParseError::TooManyParams(n) => {
                write!(f, "{n} params; at most {MAX_PARAMS} allowed")
            }
            ParseError::BadValue { key, reason } => write!(f, "value of {key}: {reason}"),
        }
    }
}

impl std::error::Error for ParseError {}

/// Check one value against a pack's value class (the grammar rule).
pub(crate) fn check_value(class: ValueClass, v: &str) -> Result<(), &'static str> {
    match class {
        ValueClass::Text => {
            if v.bytes()
                .all(|b| b >= 0x20 && b != b':' && b != b'[' && b != b']')
            {
                Ok(())
            } else {
                Err("control byte or one of : [ ]")
            }
        }
        ValueClass::Token { max_len } => {
            if v.is_empty() {
                Err("empty token")
            } else if v.len() > max_len as usize {
                Err("token too long")
            } else if v.bytes().all(is_token_byte) {
                Ok(())
            } else {
                Err("tokens are printable ASCII without spaces or : = [ ] (percent-escape them)")
            }
        }
    }
}

/// Bytes allowed inside a token value.
pub(crate) fn is_token_byte(b: u8) -> bool {
    (0x21..=0x7E).contains(&b) && b != b':' && b != b'=' && b != b'[' && b != b']'
}

/// Parse and validate one line. This is the validator: a line is a rune in
/// grammar `g` if and only if this returns `Ok`, and [`crate::Fsm`] admits
/// exactly the same set of strings.
///
/// Rules: optional leading spaces/tabs, then `[`, an intent name, then
/// `:key=value` pairs (at most [`MAX_PARAMS`]), then `]` and nothing after.
/// A fixed key appears at most once. List keys count from 0 in the order
/// they appear (`step0`, then `step1`, ...): no gaps, repeats or leading
/// zeros. Keys of different fields may come in any order ([`lint`] checks
/// the canonical order). In a typed pack, bool, enum and int-range fields must also hold a value
/// of their type (compared on the wire form, before percent-decoding).
pub fn parse_line(g: &Grammar, line: &str) -> Result<Op, ParseError> {
    let line = line.trim_start_matches([' ', '\t']);
    if line.is_empty() {
        return Err(ParseError::Empty);
    }
    let inner = line
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or(ParseError::NotBracketed)?;
    if inner.contains('[') || inner.contains(']') {
        return Err(ParseError::NotBracketed);
    }
    let mut segs = inner.split(':');
    let name = segs.next().unwrap_or("");
    let (pack, intent) = g
        .intent(name)
        .ok_or_else(|| ParseError::UnknownIntent(name.to_string()))?;

    let mut params = Vec::new();
    let mut used = vec![0usize; intent.fields.len()];
    for seg in segs {
        let (k, v) = seg
            .split_once('=')
            .ok_or_else(|| ParseError::MalformedParam(seg.to_string()))?;
        let Some((fi, idx)) = intent.field_for_key(k) else {
            return Err(ParseError::UnknownKey {
                intent: name.to_string(),
                key: k.to_string(),
            });
        };
        match idx {
            None if used[fi] > 0 => {
                return Err(ParseError::DuplicateKey {
                    intent: name.to_string(),
                    key: k.to_string(),
                })
            }
            None => {}
            Some(_) => {
                // Compare the spelling, not the number: `step00` and
                // `step01` are not `step0` and `step1`.
                let expected = format!("{}{}", intent.fields[fi].key(), used[fi]);
                if k != expected {
                    return Err(ParseError::ListIndex {
                        key: k.to_string(),
                        expected,
                    });
                }
            }
        }
        used[fi] += 1;
        check_value(pack.values, v).map_err(|reason| ParseError::BadValue {
            key: k.to_string(),
            reason,
        })?;
        let kind = intent.fields[fi].kind();
        if pack.typed && !kind.value_ok(v) {
            return Err(ParseError::BadValue {
                key: k.to_string(),
                reason: kind_hint(kind),
            });
        }
        params.push((k.to_string(), v.to_string()));
        if params.len() > MAX_PARAMS as usize {
            return Err(ParseError::TooManyParams(params.len()));
        }
    }
    Ok(Op {
        intent: name.to_string(),
        params,
    })
}

/// Parse a stream: one rune per line. Trailing whitespace (including `\r`)
/// is trimmed and blank lines are skipped. Returns `(line_number, result)`
/// with 1-based line numbers.
pub fn parse_stream(g: &Grammar, text: &str) -> Vec<(usize, Result<Op, ParseError>)> {
    text.lines()
        .enumerate()
        .filter_map(|(i, l)| {
            let l = l.trim_end();
            if l.trim_start().is_empty() {
                None
            } else {
                Some((i + 1, parse_line(g, l)))
            }
        })
        .collect()
}

/// A value for [`encode`]: one scalar or one list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldValue {
    /// A single value, for a [`crate::Field::One`].
    One(String),
    /// Items for a [`crate::Field::List`], written `stem0`, `stem1`, ...
    List(Vec<String>),
}

impl FieldValue {
    /// A single value.
    pub fn one(s: impl Into<String>) -> Self {
        FieldValue::One(s.into())
    }
    /// A list of values.
    pub fn list<I: IntoIterator<Item = S>, S: Into<String>>(items: I) -> Self {
        FieldValue::List(items.into_iter().map(Into::into).collect())
    }
}

/// Why [`encode`] refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncodeError {
    /// The intent name is not in the grammar.
    UnknownIntent(String),
    /// The intent has no field by that record name.
    UnknownField {
        /// The intent.
        intent: String,
        /// The unknown field name.
        field: String,
    },
    /// A list was given for a single field, or the other way round.
    WrongShape {
        /// The field.
        field: String,
    },
    /// A required field was not given.
    Missing {
        /// The field.
        field: String,
    },
    /// The op would need more than [`crate::MAX_PARAMS`] params.
    TooManyParams(usize),
    /// A value breaks the pack's value class or the field's kind.
    BadValue {
        /// The field.
        field: String,
        /// Why.
        reason: &'static str,
    },
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EncodeError::UnknownIntent(n) => write!(f, "unknown intent {n:?}"),
            EncodeError::UnknownField { intent, field } => {
                write!(f, "{intent} has no field {field:?}")
            }
            EncodeError::WrongShape { field } => {
                write!(f, "{field}: list given for a single field, or the reverse")
            }
            EncodeError::Missing { field } => write!(f, "required field {field} missing"),
            EncodeError::TooManyParams(n) => {
                write!(f, "{n} params; at most {MAX_PARAMS} allowed")
            }
            EncodeError::BadValue { field, reason } => write!(f, "{field}: {reason}"),
        }
    }
}

impl std::error::Error for EncodeError {}

/// Percent-escape a raw value into a token: bytes outside the token class and
/// `%` itself become `%XX`. Used by [`encode`] for token packs.
pub fn escape_token(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if is_token_byte(b) && b != b'%' {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Decode `%XX` escapes in a token value. Errors on a malformed escape or a
/// result that is not UTF-8.
pub fn unescape_token(tok: &str) -> Result<String, &'static str> {
    let bytes = tok.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3).ok_or("truncated % escape")?;
            let s = std::str::from_utf8(hex).map_err(|_| "bad % escape")?;
            out.push(u8::from_str_radix(s, 16).map_err(|_| "bad % escape")?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "escape decodes to invalid UTF-8")
}

/// The value as the user meant it: unescaped for token packs, as-is for text.
pub fn decode_value(pack: &Pack, v: &str) -> Result<String, &'static str> {
    match pack.values {
        ValueClass::Text => Ok(v.to_string()),
        ValueClass::Token { .. } => unescape_token(v),
    }
}

/// Build an op in canonical field order from named fields.
///
/// Fields may be named by record name (`steps`, `criteria`) or wire key /
/// stem (`step`, `criterion`). For token packs raw values are percent-escaped;
/// for the core pack values go on the wire unchanged and must already be
/// legal. Absent optional fields are omitted.
pub fn encode(g: &Grammar, intent: &str, fields: &[(&str, FieldValue)]) -> Result<Op, EncodeError> {
    let (pack, spec) = g
        .intent(intent)
        .ok_or_else(|| EncodeError::UnknownIntent(intent.to_string()))?;
    for (name, _) in fields {
        if !spec
            .fields
            .iter()
            .any(|f| f.record_name() == *name || f.key() == *name)
        {
            return Err(EncodeError::UnknownField {
                intent: intent.to_string(),
                field: name.to_string(),
            });
        }
    }
    let mut params = Vec::new();
    let mut push = |key: String, raw: &str, field: &str| -> Result<(), EncodeError> {
        let wire = match pack.values {
            ValueClass::Text => raw.to_string(),
            ValueClass::Token { .. } => escape_token(raw),
        };
        crate::codec::check_value(pack.values, &wire).map_err(|reason| EncodeError::BadValue {
            field: field.to_string(),
            reason,
        })?;
        params.push((key, wire));
        Ok(())
    };
    for f in spec.fields {
        let given = fields
            .iter()
            .find(|(n, _)| *n == f.record_name() || *n == f.key())
            .map(|(_, v)| v);
        match (f, given) {
            (Field::One { name, .. }, Some(FieldValue::One(v))) => push(name.to_string(), v, name)?,
            (Field::List { plural, min, .. }, Some(FieldValue::List(vs)))
                if vs.len() < *min as usize =>
            {
                return Err(EncodeError::Missing {
                    field: plural.to_string(),
                })
            }
            (Field::List { stem, plural, .. }, Some(FieldValue::List(vs))) => {
                for (i, v) in vs.iter().enumerate() {
                    push(format!("{stem}{i}"), v, plural)?;
                }
            }
            (Field::One { name: n, .. }, Some(FieldValue::List(_)))
            | (Field::List { plural: n, .. }, Some(FieldValue::One(_))) => {
                return Err(EncodeError::WrongShape {
                    field: n.to_string(),
                })
            }
            (
                Field::One {
                    name,
                    required: true,
                    ..
                },
                None,
            ) => {
                return Err(EncodeError::Missing {
                    field: name.to_string(),
                })
            }
            (Field::List { plural, min, .. }, None) if *min > 0 => {
                return Err(EncodeError::Missing {
                    field: plural.to_string(),
                })
            }
            _ => {}
        }
    }
    if params.len() > MAX_PARAMS as usize {
        return Err(EncodeError::TooManyParams(params.len()));
    }
    Ok(Op {
        intent: intent.to_string(),
        params,
    })
}

/// A canonical-form finding. The op is still grammatical; it is just not in
/// the form [`encode`] would write, or a value does not fit its kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lint {
    /// The key the finding is about, if any.
    pub key: Option<String>,
    /// What is wrong, in plain words.
    pub message: String,
}

/// What a typed field wants, for a parse error.
fn kind_hint(kind: Kind) -> &'static str {
    match kind {
        Kind::Bool => "want true or false",
        Kind::IntRange { .. } => "want an integer in the field's range",
        Kind::Enum { .. } => "want one of the field's listed values",
        Kind::Date => "want a real date, YYYY-MM-DD",
        Kind::Time => "want a 24-hour time, HHMM",
        Kind::Money => "want a currency and amount, like USD129.50",
        Kind::Code { .. } => "want a code of capital letters and digits, of the field's length",
        _ => "not a value of this field's type",
    }
}

fn lint_at(key: &str, message: impl Into<String>) -> Lint {
    Lint {
        key: Some(key.to_string()),
        message: message.into(),
    }
}

fn check_kind(kind: Kind, v: &str) -> Result<(), String> {
    match kind {
        Kind::Any => Ok(()),
        Kind::Path => check_path(v),
        Kind::Span => {
            let (path, range) = match v.split_once('#') {
                Some((p, r)) => (p, Some(r)),
                None => (v, None),
            };
            check_path(path)?;
            if let Some(r) = range {
                let (a, b) = r.split_once('-').unwrap_or((r, r));
                let a: usize = a.parse().map_err(|_| "span start is not a number")?;
                let b: usize = b.parse().map_err(|_| "span end is not a number")?;
                if a == 0 || b < a {
                    return Err("span must be #START-END with 1 <= START <= END".into());
                }
            }
            Ok(())
        }
        k if k.value_ok(v) => Ok(()),
        Kind::Bool => Err("want true or false".into()),
        Kind::IntRange { min, max } => Err(format!("want an integer in {min}..={max}")),
        Kind::Enum { values } => Err(format!("want one of {}", values.join("|"))),
        Kind::Date => Err("want a date, YYYY-MM-DD".into()),
        Kind::Time => Err("want a 24-hour time, HHMM".into()),
        Kind::Money => Err("want an amount with its currency, like USD129.50".into()),
        Kind::Code { min, max } => Err(format!(
            "want a code of {min} to {max} capital letters or digits"
        )),
    }
}

fn check_path(p: &str) -> Result<(), String> {
    if p.is_empty() {
        return Err("empty path".into());
    }
    if p.starts_with('/') || p.starts_with('\\') || p.contains("\\") {
        return Err("path must be relative to the working root, with / separators".into());
    }
    if p.split('/').any(|c| c == "..") {
        return Err("path must not contain ..".into());
    }
    Ok(())
}

/// Canonical-form checks for a parsed op: field order, duplicate keys,
/// list indices contiguous from 0, required fields, list minimums, and
/// value kinds (bool, int, path, span, closed sets). Empty means canonical.
///
/// [`parse_line`] already refuses duplicate keys and list indices out of
/// sequence; those two checks matter only for an [`Op`] built by hand.
pub fn lint(g: &Grammar, op: &Op) -> Vec<Lint> {
    let Some((pack, spec)) = g.intent(&op.intent) else {
        return vec![Lint {
            key: None,
            message: format!("unknown intent {}", op.intent),
        }];
    };
    let mut out = Vec::new();
    let mut last_field = 0usize;
    let mut next_index = vec![0usize; spec.fields.len()];
    let mut seen_one = vec![false; spec.fields.len()];
    for (k, v) in &op.params {
        let Some((fi, idx)) = spec.field_for_key(k) else {
            out.push(lint_at(k, "unknown key"));
            continue;
        };
        if fi < last_field {
            out.push(lint_at(
                k,
                format!(
                    "out of canonical order (want {})",
                    spec.fields
                        .iter()
                        .map(|f| f.key())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ));
        }
        last_field = last_field.max(fi);
        match idx {
            None => {
                if seen_one[fi] {
                    out.push(lint_at(k, "duplicate key"));
                }
                seen_one[fi] = true;
            }
            Some(i) => {
                if i != next_index[fi] {
                    out.push(lint_at(
                        k,
                        format!("list index {i}, expected {}", next_index[fi]),
                    ));
                }
                next_index[fi] = next_index[fi].max(i.saturating_add(1));
            }
        }
        let decoded = match decode_value(pack, v) {
            Ok(d) => d,
            Err(e) => {
                out.push(lint_at(k, e));
                continue;
            }
        };
        if let Err(e) = check_kind(spec.fields[fi].kind(), &decoded) {
            out.push(lint_at(k, e));
        }
    }
    for (fi, f) in spec.fields.iter().enumerate() {
        match f {
            Field::One {
                name,
                required: true,
                ..
            } if !seen_one[fi] => out.push(lint_at(name, "required field missing")),
            Field::List { plural, min, .. } if next_index[fi] < *min as usize => {
                out.push(lint_at(plural, format!("needs at least {min} item(s)")))
            }
            _ => {}
        }
    }
    out
}

/// The glyph line: each op's glyph (or its name when it has none), joined
/// with ` → `. Unknown intents render as their name.
pub fn glyph_line(g: &Grammar, ops: &[Op]) -> String {
    ops.iter()
        .map(|op| {
            g.intent(&op.intent)
                .and_then(|(_, i)| i.glyph)
                .unwrap_or(op.intent.as_str())
                .to_string()
        })
        .collect::<Vec<_>>()
        .join(" \u{2192} ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn core() -> Grammar {
        Grammar::core()
    }

    #[test]
    fn writes_canonical_core_forms() {
        let g = core();
        type Case = (&'static str, Vec<(&'static str, FieldValue)>, &'static str);
        let cases: Vec<Case> = vec![
            (
                "SEARCH",
                vec![
                    ("target", FieldValue::one("coffee")),
                    ("constraint", FieldValue::one("near")),
                ],
                "[SEARCH:target=coffee:constraint=near]",
            ),
            (
                "SEARCH",
                vec![("target", FieldValue::one("coffee"))],
                "[SEARCH:target=coffee]",
            ),
            (
                "PLAN",
                vec![
                    ("goal", FieldValue::one("build")),
                    ("steps", FieldValue::list(["design", "implement"])),
                ],
                "[PLAN:goal=build:step0=design:step1=implement]",
            ),
            (
                "REASON",
                vec![
                    ("premise", FieldValue::list(["a", "b"])),
                    ("method", FieldValue::one("deduction")),
                ],
                "[REASON:method=deduction:premise0=a:premise1=b]",
            ),
            (
                "COMPARE",
                vec![
                    ("criteria", FieldValue::list(["safety"])),
                    ("subjects", FieldValue::list(["rust", "go"])),
                ],
                "[COMPARE:subject0=rust:subject1=go:criterion0=safety]",
            ),
            (
                "VERIFY",
                vec![
                    ("claim", FieldValue::one("true")),
                    ("evidence", FieldValue::list(["e1", "e2"])),
                ],
                "[VERIFY:claim=true:evidence0=e1:evidence1=e2]",
            ),
            (
                "REFLECT",
                vec![
                    ("subject", FieldValue::one("self")),
                    ("question", FieldValue::one("what did I learn?")),
                ],
                "[REFLECT:subject=self:question=what did I learn?]",
            ),
            (
                "RECALL",
                vec![
                    ("key", FieldValue::one("password")),
                    ("context", FieldValue::one("user1")),
                ],
                "[RECALL:key=password:context=user1]",
            ),
            (
                "CREATE",
                vec![
                    ("pattern", FieldValue::one("factory")),
                    ("constraints", FieldValue::list(["type"])),
                ],
                "[CREATE:pattern=factory:constraint0=type]",
            ),
            (
                "EXECUTE",
                vec![
                    ("task", FieldValue::one("build")),
                    ("async", FieldValue::one("false")),
                ],
                "[EXECUTE:task=build:async=false]",
            ),
            (
                "ASK",
                vec![
                    ("question", FieldValue::one("why?")),
                    ("scope", FieldValue::one("physics")),
                ],
                "[ASK:question=why?:scope=physics]",
            ),
            (
                "SUMMARIZE",
                vec![
                    ("focus", FieldValue::one("TL;DR")),
                    ("inputs", FieldValue::list(["a"])),
                ],
                "[SUMMARIZE:input0=a:focus=TL;DR]",
            ),
        ];
        for (intent, fields, want) in cases {
            let op = encode(&g, intent, &fields).unwrap();
            assert_eq!(op.to_compact(), want);
            assert_eq!(parse_line(&g, want).unwrap(), op, "{want}");
            assert!(lint(&g, &op).is_empty(), "{want}: {:?}", lint(&g, &op));
        }
    }

    #[test]
    fn rejects_what_the_grammar_rejects() {
        let g = core();
        for bad in [
            "",
            "SEARCH:target=x",
            "[SEARCH:target=x] ",
            "[SEARCH:target=x]\n",
            "[SEARCH:]",
            "[SEARCH:target=x:]",
            "[SEARCH:target]",
            "[SEARCH:goal=x]",
            "[FIND:target=x]",
            "[search:target=x]",
            "[PLAN:goal=x:step=y]",
            "[SEARCH:target=a[b]",
            "[SEARCH:target=tab\there]",
            "[SUMMARISE:input0=x]",
            // Repeated keys and list keys out of sequence.
            "[SEARCH:target=x:target=y]",
            "[SEARCH:target=x:constraint=a:constraint=b]",
            "[PLAN:goal=x:step0=a:step0=b]",
            "[PLAN:goal=x:step1=a]",
            "[PLAN:goal=x:step0=a:step2=b]",
            "[PLAN:goal=x:step1=b:step0=a]",
            "[PLAN:goal=x:step007=y]",
            "[PLAN:goal=x:step00=y]",
        ] {
            assert!(parse_line(&g, bad).is_err(), "accepted {bad:?}");
        }
        let many: String = (0..13).map(|i| format!(":step{i}=s")).collect();
        assert_eq!(
            parse_line(&g, &format!("[PLAN{many}]")),
            Err(ParseError::TooManyParams(13))
        );
        let twelve: String = (0..12).map(|i| format!(":step{i}=s")).collect();
        assert!(parse_line(&g, &format!("[PLAN{twelve}]")).is_ok());
    }

    #[test]
    fn accepts_grammar_edge_cases() {
        let g = core();
        for ok in [
            "[SEARCH]",
            "  \t[SEARCH:target=x]",
            "[SEARCH:target=]",
            "[SEARCH:target=a=b]",
            "[SEARCH:target=caf\u{e9} \u{5496}\u{5561}]",
            "[PLAN:step0=a:goal=x:step1=b]",
            "[COMPARE:criterion0=c:subject0=a:criterion1=d:subject1=b]",
        ] {
            assert!(parse_line(&g, ok).is_ok(), "rejected {ok:?}");
        }
    }

    #[test]
    fn lint_flags_non_canonical_but_grammatical() {
        let g = core();
        let op = parse_line(&g, "[PLAN:step0=a:goal=x:step1=b]").unwrap();
        let l = lint(&g, &op);
        assert!(l.iter().any(|l| l.message.contains("canonical order")));
        // Duplicates and index gaps cannot be parsed; lint still reports
        // them on an op built by hand.
        let op = Op {
            intent: "PLAN".into(),
            params: vec![
                ("goal".into(), "x".into()),
                ("goal".into(), "y".into()),
                ("step1".into(), "b".into()),
            ],
        };
        let l = lint(&g, &op);
        assert!(l.iter().any(|l| l.message.contains("duplicate key")));
        assert!(l.iter().any(|l| l.message.contains("list index 1")));
        let op = parse_line(&g, "[EXECUTE:task=x:async=maybe]").unwrap();
        assert!(lint(&g, &op)
            .iter()
            .any(|l| l.message.contains("true or false")));
        let op = parse_line(&g, "[REFLECT:subject=x]").unwrap();
        assert!(lint(&g, &op).iter().any(|l| l.message.contains("required")));
    }

    #[test]
    fn repeated_keys_are_refused_in_every_pack() {
        let g = Grammar::core_and_code();
        assert!(matches!(
            parse_line(&g, "[DEF:symbol=a:symbol=b]"),
            Err(ParseError::DuplicateKey { .. })
        ));
        assert!(matches!(
            parse_line(&g, "[READ:span0=a:span0=b]"),
            Err(ParseError::ListIndex { .. })
        ));
        assert!(matches!(
            parse_line(&g, "[RECALL:key=a:context=b:key=c]"),
            Err(ParseError::DuplicateKey { .. })
        ));
        let twelve: String = (0..12).map(|i| format!(":span{i}=a.rs")).collect();
        assert!(parse_line(&g, &format!("[READ{twelve}]")).is_ok());
        assert_eq!(
            parse_line(&g, "[READ:span0=a:span2=b]")
                .unwrap_err()
                .to_string(),
            "list key \"span2\" out of sequence; want \"span1\""
        );
    }

    #[test]
    fn code_values_are_tokens_not_sentences() {
        let g = Grammar::code();
        assert!(parse_line(&g, "[READ:span0=src/lib.rs#1-40:span1=Cargo.toml]").is_ok());
        assert!(parse_line(&g, "[REPORT:commit=abc123:gate=green:tests=41_passed]").is_ok());
        // A sentence where a token is expected.
        assert!(parse_line(&g, "[REPORT:tests=all the tests passed after the fix]").is_err());
        assert!(parse_line(&g, "[GREP:pattern=a=b]").is_err());
        assert!(parse_line(&g, "[READ:span0=]").is_err());
        let long = "x".repeat(97);
        assert!(parse_line(&g, &format!("[DEF:symbol={long}]")).is_err());
        // The core pack is not active in the code grammar.
        assert!(parse_line(&g, "[SEARCH:target=x]").is_err());
    }

    #[test]
    fn token_escaping_round_trips() {
        let g = Grammar::code();
        let op = encode(
            &g,
            "GREP",
            &[("pattern", FieldValue::one("fn parse(x: u8) = [1]"))],
        )
        .unwrap();
        let wire = op.to_compact();
        assert_eq!(wire, "[GREP:pattern=fn%20parse(x%3A%20u8)%20%3D%20%5B1%5D]");
        let back = parse_line(&g, &wire).unwrap();
        assert_eq!(
            unescape_token(back.get("pattern").unwrap()).unwrap(),
            "fn parse(x: u8) = [1]"
        );
        assert!(lint(&g, &back).is_empty());
    }

    #[test]
    fn code_lint_checks_kinds() {
        let g = Grammar::code();
        let op = parse_line(&g, "[READ:span0=../etc/passwd:span1=/abs:span2=a.rs#9-3]").unwrap();
        assert_eq!(lint(&g, &op).len(), 3);
        // Typed pack: enum and int-range fields are enforced by the grammar.
        assert!(parse_line(&g, "[EDIT:span=a.rs#3-4:action=rewrite]").is_err());
        assert!(parse_line(&g, "[GREP:pattern=x:max=0]").is_err());
        assert!(parse_line(&g, "[GREP:pattern=x:max=1001]").is_err());
        assert!(parse_line(&g, "[GREP:pattern=x:max=1000]").is_ok());
        assert!(parse_line(&g, "[REPORT:gate=mostly]").is_err());
        assert!(encode(&g, "READ", &[]).is_err());
    }

    #[test]
    fn glyph_line_uses_glyphs_then_names() {
        let g = Grammar::core_and_code();
        let mut ops: Vec<Op> = ["[RECALL:key=k]", "[READ:span0=a.rs]", "[ASK:question=q]"]
            .iter()
            .map(|l| parse_line(&g, l).unwrap())
            .collect();
        // An intent the grammar does not know renders as its name.
        ops.push(Op {
            intent: "LATER".into(),
            params: vec![],
        });
        assert_eq!(
            glyph_line(&g, &ops),
            "\u{1F4BE}\u{FE0F} \u{2192} \u{1F4D6}\u{FE0F} \u{2192} \u{2753} \u{2192} LATER"
        );
    }

    #[test]
    fn stream_parsing_skips_blank_lines_and_numbers_lines() {
        let g = core();
        let s = "[RECALL:key=a]\r\n\n  \n[NOPE]\n[ASK:question=b]  ";
        let r = parse_stream(&g, s);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].0, 1);
        assert!(r[1].1.is_err());
        assert_eq!(r[2].0, 5);
        assert!(r[2].1.is_ok());
    }
}

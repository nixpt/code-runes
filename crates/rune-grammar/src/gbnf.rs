//! Export the canonical rune form as a GBNF grammar (llama.cpp) or a Lark
//! grammar (llguidance), for decoding confined by a grammar engine instead of
//! by [`crate::Fsm`].
//!
//! # What the exported grammar accepts
//!
//! Streams of canonical runes, one per line, joined by `\n`, no leading
//! whitespace and no blank lines. A rune is canonical here when:
//!
//! - its fields are in the intent's declared order, each list's items together
//!   and numbered from 0 (`step0`, `step1`, ...);
//! - every required field is present and every list has at least its minimum
//!   number of items;
//! - it has at most [`MAX_PARAMS`] params;
//! - every value passes the same rules [`crate::Fsm`] applies: the pack's
//!   value class, and in a typed pack the grammar-checked kinds (bool, enum,
//!   int range, date, time, money, code);
//! - in a token pack, every `%` starts an escape `%XX` with two uppercase hex
//!   digits, as [`crate::codec::escape_token`] writes it (the length limit
//!   still counts wire bytes).
//!
//! So every string it accepts is accepted by [`crate::Fsm`] and
//! [`crate::parse_line`] (soundness), and every rune [`crate::encode`] writes
//! that the parser accepts is accepted by it (completeness for canonical
//! runes). `tests/gbnf.rs` checks both against the FSM; `scripts/gbnf-conformance.sh`
//! checks the rendered GBNF with llama.cpp's own grammar parser.
//!
//! Only the canonical order is exported. The full grammar accepts the fields
//! in any order, which GBNF could only express by listing permutations; a
//! model only has to write runes, and canonical runes are what the writer
//! produces.
//!
//! Kinds the grammar does not check ([`Kind::Path`], [`Kind::Span`], and every
//! kind in an untyped pack) are plain values of the pack's class here too, as
//! in the FSM; [`crate::lint`] still checks them.

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::spec::{Field, IntentSpec, Kind, Pack, ValueClass, MAX_PARAMS};
use crate::Grammar;

/// Options for [`to_gbnf`] and [`to_lark`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExportOptions {
    /// At most this many runes in the stream (a bounded repeat). `None`: any
    /// number, at least one.
    pub max_runes: Option<usize>,
}

/// Why a grammar could not be exported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportError {
    /// No intent of the grammar can be written: every one needs a field no
    /// value can fill (for example a code of 5 letters in a 3-byte token pack).
    Empty,
    /// `max_runes` was 0.
    ZeroRunes,
}

impl std::fmt::Display for ExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExportError::Empty => write!(f, "no intent in these packs can be written"),
            ExportError::ZeroRunes => write!(f, "max_runes must be at least 1"),
        }
    }
}

impl std::error::Error for ExportError {}

/// The GBNF grammar (llama.cpp `grammar` field) of canonical streams over `g`.
pub fn to_gbnf(g: &Grammar, opts: &ExportOptions) -> Result<String, ExportError> {
    Ok(build(g, opts)?.render(Syntax::Gbnf))
}

/// The Lark grammar (llguidance; llama.cpp takes it as a `grammar` that
/// starts with `%llguidance {}`) of canonical streams over `g`. Same language
/// as [`to_gbnf`].
pub fn to_lark(g: &Grammar, opts: &ExportOptions) -> Result<String, ExportError> {
    Ok(build(g, opts)?.render(Syntax::Lark))
}

/// The grammar as rules, before rendering. Public for tests and tools that
/// want to check or walk the language without a grammar engine.
pub fn rules(g: &Grammar, opts: &ExportOptions) -> Result<Rules, ExportError> {
    build(g, opts)
}

// ── the rule set ─────────────────────────────────────────────────────────────

/// A grammar expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    /// A literal string.
    Lit(String),
    /// One character from these inclusive code point ranges.
    Class(Vec<(u32, u32)>),
    /// Another rule, by index into [`Rules::rules`].
    Ref(usize),
    /// Each in turn.
    Seq(Vec<Expr>),
    /// Any one of these. Never empty.
    Alt(Vec<Expr>),
    /// `min..=max` copies (`max` `None`: unbounded).
    Rep(Box<Expr>, u32, Option<u32>),
}

/// Named rules; rule 0 is the start rule.
#[derive(Debug, Clone)]
pub struct Rules {
    /// `(name, body)` in definition order. Names use lowercase letters,
    /// digits and `-`.
    pub rules: Vec<(String, Expr)>,
    /// Lark only: value rules written as one regex terminal (llguidance
    /// lexes a terminal in one step; spelling a value out a character at a
    /// time overflows its parser). Rule index -> (terminal, may be empty).
    terminals: HashMap<usize, (String, bool)>,
    /// Lark only: rules no terminal needs any more (the token length
    /// counters).
    gbnf_only: Vec<usize>,
}

impl Rules {
    fn add(&mut self, name: String, body: Expr) -> usize {
        self.rules.push((name, body));
        self.rules.len() - 1
    }

    /// Does the start rule match all of `s`? A plain backtracking matcher,
    /// for tests: the grammar has no left recursion.
    pub fn matches(&self, s: &str) -> bool {
        let chars: Vec<char> = s.chars().collect();
        let mut memo = HashMap::new();
        self.ends(&Expr::Ref(0), &chars, 0, &mut memo)
            .contains(&chars.len())
    }

    fn ends(
        &self,
        e: &Expr,
        s: &[char],
        at: usize,
        memo: &mut HashMap<(usize, usize), Vec<usize>>,
    ) -> Vec<usize> {
        match e {
            Expr::Lit(l) => {
                let l: Vec<char> = l.chars().collect();
                if s.len() >= at + l.len() && s[at..at + l.len()] == l[..] {
                    vec![at + l.len()]
                } else {
                    vec![]
                }
            }
            Expr::Class(r) => match s.get(at) {
                Some(&c) if r.iter().any(|&(a, b)| (a..=b).contains(&(c as u32))) => vec![at + 1],
                _ => vec![],
            },
            Expr::Ref(i) => {
                if let Some(v) = memo.get(&(*i, at)) {
                    return v.clone();
                }
                let v = self.ends(&self.rules[*i].1, s, at, memo);
                memo.insert((*i, at), v.clone());
                v
            }
            Expr::Seq(xs) => {
                let mut cur = vec![at];
                for x in xs {
                    let mut next = Vec::new();
                    for p in cur {
                        for q in self.ends(x, s, p, memo) {
                            if !next.contains(&q) {
                                next.push(q);
                            }
                        }
                    }
                    cur = next;
                    if cur.is_empty() {
                        break;
                    }
                }
                cur
            }
            Expr::Alt(xs) => {
                let mut out = Vec::new();
                for x in xs {
                    for q in self.ends(x, s, at, memo) {
                        if !out.contains(&q) {
                            out.push(q);
                        }
                    }
                }
                out
            }
            Expr::Rep(x, min, max) => {
                let mut out = Vec::new();
                let mut cur = vec![at];
                let mut n = 0u32;
                loop {
                    if n >= *min {
                        for &p in &cur {
                            if !out.contains(&p) {
                                out.push(p);
                            }
                        }
                    }
                    if max.is_some_and(|m| n >= m) || cur.is_empty() {
                        break;
                    }
                    let mut next = Vec::new();
                    for p in cur {
                        for q in self.ends(x, s, p, memo) {
                            // Every repeated expression here consumes input.
                            if q > p && !next.contains(&q) {
                                next.push(q);
                            }
                        }
                    }
                    cur = next;
                    n += 1;
                }
                out
            }
        }
    }

    /// A random string of the language, for tests. `pick(n)` returns a
    /// number below `n`. Unbounded repeats stop after a few copies.
    pub fn sample(&self, pick: &mut dyn FnMut(usize) -> usize) -> String {
        let mut out = String::new();
        self.sample_into(&Expr::Ref(0), pick, &mut out);
        out
    }

    fn sample_into(&self, e: &Expr, pick: &mut dyn FnMut(usize) -> usize, out: &mut String) {
        match e {
            Expr::Lit(l) => out.push_str(l),
            Expr::Class(r) => {
                let (a, b) = r[pick(r.len())];
                let span = (b - a + 1) as usize;
                // Skip surrogates and non-characters a range may cover.
                let mut c = None;
                for _ in 0..8 {
                    c = char::from_u32(a + pick(span) as u32);
                    if c.is_some() {
                        break;
                    }
                }
                out.push(c.unwrap_or(char::from_u32(a).unwrap_or('a')));
            }
            Expr::Ref(i) => self.sample_into(&self.rules[*i].1, pick, out),
            Expr::Seq(xs) => xs.iter().for_each(|x| self.sample_into(x, pick, out)),
            Expr::Alt(xs) => self.sample_into(&xs[pick(xs.len())], pick, out),
            Expr::Rep(x, min, max) => {
                let hi = max.unwrap_or(min + 4).min(min + 16);
                let n = *min + pick((hi - min + 1) as usize) as u32;
                for _ in 0..n {
                    self.sample_into(x, pick, out);
                }
            }
        }
    }
}

// ── building ─────────────────────────────────────────────────────────────────

fn build(g: &Grammar, opts: &ExportOptions) -> Result<Rules, ExportError> {
    if opts.max_runes == Some(0) {
        return Err(ExportError::ZeroRunes);
    }
    let mut b = Builder {
        rules: Rules {
            rules: Vec::new(),
            terminals: HashMap::new(),
            gbnf_only: Vec::new(),
        },
        values: HashMap::new(),
        tokens: HashMap::new(),
    };
    // Rule 0 is the start rule; its body is filled in last.
    b.rules.add("root".into(), Expr::Lit(String::new()));
    let rune_ix = b.rules.add("rune".into(), Expr::Lit(String::new()));
    let mut alts = Vec::new();
    for (pack, intent) in g.intents() {
        if let Some(r) = b.intent(pack, intent) {
            alts.push(Expr::Ref(r));
        }
    }
    if alts.is_empty() {
        return Err(ExportError::Empty);
    }
    b.rules.rules[rune_ix].1 = alt(alts);
    let rest = Expr::Seq(vec![Expr::Lit("\n".into()), Expr::Ref(rune_ix)]);
    let root = Expr::Seq(vec![
        Expr::Ref(rune_ix),
        Expr::Rep(
            Box::new(rest),
            0,
            opts.max_runes
                .map(|n| (n - 1).min(u32::MAX as usize) as u32),
        ),
    ]);
    b.rules.rules[0].1 = root;
    for r in &mut b.rules.rules {
        r.1 = simplify(std::mem::replace(&mut r.1, Expr::Seq(vec![])));
    }
    Ok(b.rules)
}

/// Drop empty sequences: `a "" b` is `a b`, and `a | ""` is `a?`, so neither
/// syntax ever needs an empty literal.
fn simplify(e: Expr) -> Expr {
    let empty = |e: &Expr| {
        matches!(e, Expr::Seq(v) if v.is_empty()) || matches!(e, Expr::Lit(l) if l.is_empty())
    };
    match e {
        Expr::Seq(xs) => {
            let mut v: Vec<Expr> = xs.into_iter().map(simplify).filter(|x| !empty(x)).collect();
            if v.len() == 1 {
                v.pop().unwrap()
            } else {
                Expr::Seq(v)
            }
        }
        Expr::Alt(xs) => {
            let n = xs.len();
            let v: Vec<Expr> = xs.into_iter().map(simplify).filter(|x| !empty(x)).collect();
            if v.is_empty() {
                Expr::Seq(vec![])
            } else if v.len() < n {
                Expr::Rep(Box::new(alt(v)), 0, Some(1))
            } else {
                alt(v)
            }
        }
        Expr::Rep(x, min, max) => Expr::Rep(Box::new(simplify(*x)), min, max),
        e => e,
    }
}

struct Builder {
    rules: Rules,
    /// Value rule per (pack class, typed kind), `None` when no value fits.
    values: HashMap<String, Option<usize>>,
    /// Escape-aware token rule per remaining length: `tok-rest-N` matches
    /// 0..=N wire bytes.
    tokens: HashMap<u16, usize>,
}

fn alt(mut xs: Vec<Expr>) -> Expr {
    if xs.len() == 1 {
        xs.pop().unwrap()
    } else {
        Expr::Alt(xs)
    }
}

fn lit(s: &str) -> Expr {
    Expr::Lit(s.to_string())
}

fn class(ranges: &[(char, char)]) -> Expr {
    Expr::Class(ranges.iter().map(|&(a, b)| (a as u32, b as u32)).collect())
}

fn digit() -> Expr {
    class(&[('0', '9')])
}

fn rep(e: Expr, min: u32, max: u32) -> Expr {
    if min == 1 && max == 1 {
        e
    } else {
        Expr::Rep(Box::new(e), min, Some(max))
    }
}

/// Bytes a token value may hold, `%` excluded (it only starts an escape):
/// printable ASCII except `%`, `:`, `=`, `[`, `]`.
fn token_char() -> Expr {
    class(&[
        ('!', '$'),
        ('&', '9'),
        (';', '<'),
        ('>', 'Z'),
        ('\\', '\\'),
        ('^', '~'),
    ])
}

fn hex() -> Expr {
    class(&[('0', '9'), ('A', 'F')])
}

/// A text-class value: any code point `>= 0x20` except `:`, `[`, `]`.
fn text_char() -> Expr {
    class(&[('\u{20}', '9'), (';', 'Z'), ('\\', '\\'), ('^', char::MAX)])
}

/// Is `w` a legal value of this class (bytes, length)?
fn class_ok(values: ValueClass, w: &str) -> bool {
    match values {
        ValueClass::Text => w
            .bytes()
            .all(|b| b >= 0x20 && !matches!(b, b':' | b'[' | b']')),
        ValueClass::Token { max_len } => {
            !w.is_empty()
                && w.len() <= usize::from(max_len)
                && w.bytes().all(crate::codec::is_token_byte)
        }
    }
}

impl Builder {
    /// `[NAME` fields `]`, or `None` if a required field can never be filled.
    fn intent(&mut self, pack: &Pack, intent: &IntentSpec) -> Option<usize> {
        let name = format!("i-{}", slug(intent.name));
        let mut memo = HashMap::new();
        let fields = self.fields(pack, intent, &name, 0, 0, &mut memo)?;
        let body = Expr::Seq(vec![lit(&format!("[{}", intent.name)), fields, lit("]")]);
        Some(self.rules.add(name, body))
    }

    /// Fields `k..` with `used` params so far, as an expression. `None` when
    /// no completion fits (a required field with no value, or the cap).
    fn fields(
        &mut self,
        pack: &Pack,
        intent: &IntentSpec,
        base: &str,
        k: usize,
        used: u8,
        memo: &mut HashMap<(usize, u8, u8), Option<Expr>>,
    ) -> Option<Expr> {
        let Some(f) = intent.fields.get(k) else {
            return Some(Expr::Seq(vec![]));
        };
        match *f {
            Field::One {
                name,
                required,
                kind,
                ..
            } => {
                let key = (k, used, u8::MAX);
                if let Some(e) = memo.get(&key) {
                    return e.clone();
                }
                let mut alts = Vec::new();
                if used < MAX_PARAMS {
                    if let (Some(v), Some(rest)) = (
                        self.value(pack, kind),
                        self.fields(pack, intent, base, k + 1, used + 1, memo),
                    ) {
                        alts.push(Expr::Seq(vec![
                            lit(&format!(":{name}=")),
                            Expr::Ref(v),
                            rest,
                        ]));
                    }
                }
                if !required {
                    if let Some(rest) = self.fields(pack, intent, base, k + 1, used, memo) {
                        alts.push(rest);
                    }
                }
                let e = self.named(base, k, used, None, alts);
                memo.insert(key, e.clone());
                e
            }
            Field::List { .. } => self.list(pack, intent, base, k, 0, used, memo),
        }
    }

    /// Items `j..` of the list at field `k`, then the fields after it.
    #[allow(clippy::too_many_arguments)]
    fn list(
        &mut self,
        pack: &Pack,
        intent: &IntentSpec,
        base: &str,
        k: usize,
        j: u8,
        used: u8,
        memo: &mut HashMap<(usize, u8, u8), Option<Expr>>,
    ) -> Option<Expr> {
        let key = (k, used, j);
        if let Some(e) = memo.get(&key) {
            return e.clone();
        }
        let Field::List {
            stem, min, kind, ..
        } = intent.fields[k]
        else {
            unreachable!("list() on a fixed field")
        };
        let mut alts = Vec::new();
        if used < MAX_PARAMS {
            if let (Some(v), Some(rest)) = (
                self.value(pack, kind),
                self.list(pack, intent, base, k, j + 1, used + 1, memo),
            ) {
                alts.push(Expr::Seq(vec![
                    lit(&format!(":{stem}{j}=")),
                    Expr::Ref(v),
                    rest,
                ]));
            }
        }
        if j >= min {
            if let Some(rest) = self.fields(pack, intent, base, k + 1, used, memo) {
                alts.push(rest);
            }
        }
        let e = self.named(base, k, used, Some(j), alts);
        memo.insert(key, e.clone());
        e
    }

    /// Give a non-trivial alternative its own rule, so shared tails stay
    /// shared in the output. `None` for no alternatives.
    fn named(
        &mut self,
        base: &str,
        k: usize,
        used: u8,
        j: Option<u8>,
        alts: Vec<Expr>,
    ) -> Option<Expr> {
        if alts.is_empty() {
            return None;
        }
        let e = alt(alts);
        if matches!(&e, Expr::Seq(xs) if xs.is_empty()) {
            return Some(e);
        }
        let name = match j {
            None => format!("{base}-f{k}-u{used}"),
            Some(j) => format!("{base}-f{k}-i{j}-u{used}"),
        };
        Some(Expr::Ref(self.rules.add(name, e)))
    }

    /// The value rule for `kind` in `pack`, or `None` if no value fits.
    fn value(&mut self, pack: &Pack, kind: Kind) -> Option<usize> {
        let checked = pack.typed && kind.grammar_checked();
        let kind = if checked { kind } else { Kind::Any };
        let key = format!("{:?}|{:?}", pack.values, kind);
        if let Some(v) = self.values.get(&key) {
            return *v;
        }
        let body = self.value_expr(pack.values, kind);
        let v = body.map(|e| {
            let n = self.values.len();
            let term = match (kind, pack.values) {
                (Kind::Any, ValueClass::Token { max_len }) => (
                    // Escape-aware bytes, intersected with the wire length.
                    format!(
                        "/(?:{}|%{}{})+/ & /[\\x{{21}}-\\x{{7E}}]{{1,{max_len}}}/",
                        regex(&token_char()),
                        regex(&hex()),
                        regex(&hex())
                    ),
                    false,
                ),
                _ => {
                    let (ne, optional) = nonempty(e.clone());
                    (format!("/{}/", regex(&ne)), optional)
                }
            };
            let r = self.rules.add(format!("v{n}-{}", kind_slug(&kind)), e);
            self.rules.terminals.insert(r, term);
            r
        });
        self.values.insert(key, v);
        v
    }

    fn value_expr(&mut self, values: ValueClass, kind: Kind) -> Option<Expr> {
        // Longest value the class allows (text is unbounded).
        let cap = match values {
            ValueClass::Text => usize::MAX,
            ValueClass::Token { max_len } => usize::from(max_len),
        };
        // Shortest: a token is at least one byte.
        let floor = match values {
            ValueClass::Text => 0,
            ValueClass::Token { .. } => 1,
        };
        let words = |ws: &[&str]| -> Option<Expr> {
            let alts: Vec<Expr> = ws
                .iter()
                .filter(|w| class_ok(values, w))
                .map(|w| lit(w))
                .collect();
            (!alts.is_empty()).then(|| alt(alts))
        };
        match kind {
            Kind::Any | Kind::Path | Kind::Span => Some(match values {
                ValueClass::Text => Expr::Rep(Box::new(text_char()), 0, None),
                ValueClass::Token { max_len } => {
                    // One byte, then 0..max_len-1 more; an escape is 3 bytes.
                    let mut alts =
                        vec![Expr::Seq(vec![token_char(), self.token_rest(max_len - 1)])];
                    if max_len >= 3 {
                        alts.push(Expr::Seq(vec![
                            lit("%"),
                            hex(),
                            hex(),
                            self.token_rest(max_len - 3),
                        ]));
                    }
                    alt(alts)
                }
            }),
            Kind::Bool => words(&["true", "false"]),
            Kind::Enum { values: ws } => {
                let ws: Vec<&str> = ws.iter().copied().filter(|w| w.len() >= floor).collect();
                words(&ws)
            }
            Kind::IntRange { min, max } => {
                let alts: Vec<Expr> = int_range(min, max)
                    .into_iter()
                    .filter(|seq| seq.len() <= cap)
                    .map(|seq| {
                        Expr::Seq(
                            seq.into_iter()
                                .map(|(a, b)| class(&[(a as char, b as char)]))
                                .collect(),
                        )
                    })
                    .collect();
                (!alts.is_empty()).then(|| alt(alts))
            }
            Kind::Date => (cap >= 10).then(date),
            Kind::Time => (cap >= 4).then(|| {
                Expr::Seq(vec![
                    alt(vec![
                        Expr::Seq(vec![class(&[('0', '1')]), digit()]),
                        Expr::Seq(vec![lit("2"), class(&[('0', '3')])]),
                    ]),
                    class(&[('0', '5')]),
                    digit(),
                ])
            }),
            Kind::Money => money(cap),
            Kind::Code { min, max } => {
                let lo = usize::from(min).max(floor);
                let hi = usize::from(max).min(cap);
                // The FSM refuses a code field whose max is 0 outright.
                (max > 0 && lo <= hi)
                    .then(|| rep(class(&[('A', 'Z'), ('0', '9')]), lo as u32, hi as u32))
            }
        }
    }

    /// `tok-rest-N`: 0..=N more wire bytes of a token value, `%XX` counted as 3.
    fn token_rest(&mut self, n: u16) -> Expr {
        if n == 0 {
            return Expr::Seq(vec![]);
        }
        if let Some(&r) = self.tokens.get(&n) {
            return Expr::Ref(r);
        }
        // Reserve the name first: the body refers to shorter rests only.
        let one = self.token_rest(n - 1);
        let mut alts = vec![Expr::Seq(vec![token_char(), one])];
        if n >= 3 {
            let three = self.token_rest(n - 3);
            alts.push(Expr::Seq(vec![lit("%"), hex(), hex(), three]));
        }
        let body = Expr::Rep(Box::new(alt(alts)), 0, Some(1));
        let r = self.rules.add(format!("tok-rest-{n}"), body);
        self.rules.gbnf_only.push(r);
        self.tokens.insert(n, r);
        Expr::Ref(r)
    }
}

/// A real `YYYY-MM-DD` date, as [`Kind::Date`] accepts: February 29 only in a
/// Gregorian leap year (year 0000 included, as divisible by 400).
fn date() -> Expr {
    let d = digit;
    let c = |a: char, b: char| class(&[(a, b)]);
    let day_to_28 = alt(vec![
        Expr::Seq(vec![lit("0"), c('1', '9')]),
        Expr::Seq(vec![c('1', '1'), d()]),
        Expr::Seq(vec![lit("2"), c('0', '8')]),
    ]);
    let month_31 = alt(vec![
        Expr::Seq(vec![
            lit("0"),
            class(&[('1', '1'), ('3', '3'), ('5', '5'), ('7', '8')]),
        ]),
        Expr::Seq(vec![lit("1"), class(&[('0', '0'), ('2', '2')])]),
    ]);
    let month_30 = alt(vec![
        Expr::Seq(vec![lit("0"), class(&[('4', '4'), ('6', '6'), ('9', '9')])]),
        lit("11"),
    ]);
    let not_feb = alt(vec![month_31.clone(), month_30.clone()]);
    // Days 01-28 in any month, 29-30 in any month but February, 31 in the
    // 31-day months.
    let common = alt(vec![
        Expr::Seq(vec![
            alt(vec![month_31.clone(), month_30, lit("02")]),
            lit("-"),
            day_to_28,
        ]),
        Expr::Seq(vec![not_feb, lit("-"), alt(vec![lit("29"), lit("30")])]),
        Expr::Seq(vec![month_31, lit("-31")]),
    ]);
    let leap = alt(vec![
        Expr::Seq(vec![
            d(),
            d(),
            alt(vec![
                Expr::Seq(vec![lit("0"), class(&[('4', '4'), ('8', '8')])]),
                Expr::Seq(vec![
                    class(&[('2', '2'), ('4', '4'), ('6', '6'), ('8', '8')]),
                    class(&[('0', '0'), ('4', '4'), ('8', '8')]),
                ]),
                Expr::Seq(vec![
                    class(&[('1', '1'), ('3', '3'), ('5', '5'), ('7', '7'), ('9', '9')]),
                    class(&[('2', '2'), ('6', '6')]),
                ]),
            ]),
        ]),
        Expr::Seq(vec![
            alt(vec![
                Expr::Seq(vec![
                    class(&[('0', '0'), ('2', '2'), ('4', '4'), ('6', '6'), ('8', '8')]),
                    class(&[('0', '0'), ('4', '4'), ('8', '8')]),
                ]),
                Expr::Seq(vec![
                    class(&[('1', '1'), ('3', '3'), ('5', '5'), ('7', '7'), ('9', '9')]),
                    class(&[('2', '2'), ('6', '6')]),
                ]),
            ]),
            lit("00"),
        ]),
    ]);
    alt(vec![
        Expr::Seq(vec![rep(d(), 4, 4), lit("-"), common]),
        Expr::Seq(vec![leap, lit("-02-29")]),
    ])
}

/// `USD129.50`: three capital letters, a whole number without leading zeros
/// (1-12 digits), up to two decimals, at most `cap` bytes in all.
fn money(cap: usize) -> Option<Expr> {
    let mut alts = Vec::new();
    for frac in 0..=2usize {
        let frac_len = if frac == 0 { 0 } else { frac + 1 };
        let Some(room) = cap.checked_sub(3 + frac_len) else {
            continue;
        };
        let w = room.min(12);
        if w == 0 {
            continue;
        }
        let mut whole = vec![lit("0")];
        whole.push(Expr::Seq(vec![
            class(&[('1', '9')]),
            Expr::Rep(Box::new(digit()), 0, Some(w as u32 - 1)),
        ]));
        let mut seq = vec![rep(class(&[('A', 'Z')]), 3, 3), alt(whole)];
        if frac > 0 {
            seq.push(lit("."));
            seq.push(rep(digit(), frac as u32, frac as u32));
        }
        alts.push(Expr::Seq(seq));
    }
    (!alts.is_empty()).then(|| alt(alts))
}

/// Digit-class sequences matching exactly the decimal integers in
/// `min..=max` with no leading zeros (`0` itself allowed).
fn int_range(min: u64, max: u64) -> Vec<Vec<(u8, u8)>> {
    let mut out = Vec::new();
    if min > max {
        return out;
    }
    let width = |n: u64| n.to_string().len();
    for w in width(min)..=width(max) {
        let lo_w = if w == 1 { 0 } else { 10u64.pow(w as u32 - 1) };
        let hi_w = if w >= 20 {
            u64::MAX
        } else {
            10u64.pow(w as u32) - 1
        };
        let (a, b) = (min.max(lo_w), max.min(hi_w));
        if a > b {
            continue;
        }
        split(
            a.to_string().as_bytes(),
            b.to_string().as_bytes(),
            &mut Vec::new(),
            &mut out,
        );
    }
    out
}

/// Same-width `a..=b` (digit strings) as digit-class sequences.
fn split(a: &[u8], b: &[u8], prefix: &mut Vec<(u8, u8)>, out: &mut Vec<Vec<(u8, u8)>>) {
    if a.is_empty() {
        out.push(prefix.clone());
        return;
    }
    let (x, y) = (a[0], b[0]);
    let rest_lo = a[1..].iter().all(|&c| c == b'0');
    let rest_hi = b[1..].iter().all(|&c| c == b'9');
    let full =
        |prefix: &mut Vec<(u8, u8)>, lo: u8, hi: u8, n: usize, out: &mut Vec<Vec<(u8, u8)>>| {
            let mut s = prefix.clone();
            s.push((lo, hi));
            s.extend(std::iter::repeat((b'0', b'9')).take(n));
            out.push(s);
        };
    if x == y {
        prefix.push((x, x));
        split(&a[1..], &b[1..], prefix, out);
        prefix.pop();
        return;
    }
    if rest_lo && rest_hi {
        full(prefix, x, y, a.len() - 1, out);
        return;
    }
    // Low edge: x followed by a[1..]..=99..9, unless the whole x block is
    // in range (then it joins the middle block).
    let lo_first = if rest_lo {
        x
    } else {
        prefix.push((x, x));
        let nines = vec![b'9'; a.len() - 1];
        split(&a[1..], &nines, prefix, out);
        prefix.pop();
        x + 1
    };
    // High edge: y followed by 00..0..=b[1..].
    let hi_last = if rest_hi { y } else { y - 1 };
    if lo_first <= hi_last {
        full(prefix, lo_first, hi_last, a.len() - 1, out);
    }
    if !rest_hi {
        prefix.push((y, y));
        let zeros = vec![b'0'; b.len() - 1];
        split(&zeros, &b[1..], prefix, out);
        prefix.pop();
    }
}

fn slug(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}

fn kind_slug(k: &Kind) -> &'static str {
    match k {
        Kind::Any | Kind::Path | Kind::Span => "any",
        Kind::Bool => "bool",
        Kind::IntRange { .. } => "int",
        Kind::Enum { .. } => "enum",
        Kind::Date => "date",
        Kind::Time => "time",
        Kind::Money => "money",
        Kind::Code { .. } => "code",
    }
}

// ── rendering ────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum Syntax {
    Gbnf,
    Lark,
}

impl Rules {
    fn render(&self, syn: Syntax) -> String {
        let mut out = String::new();
        match syn {
            Syntax::Gbnf => {
                out.push_str("# Canonical rune streams. Generated by rune-grammar; do not edit.\n");
            }
            Syntax::Lark => {
                out.push_str("%llguidance {}\n");
                out.push_str(
                    "// Canonical rune streams. Generated by rune-grammar; do not edit.\n",
                );
            }
        }
        for (i, (_, body)) in self.rules.iter().enumerate() {
            let n = self.name(i, syn);
            if syn == Syntax::Lark {
                if self.gbnf_only.contains(&i) {
                    continue;
                }
                if let Some((term, optional)) = self.terminals.get(&i) {
                    let t = n.to_ascii_uppercase();
                    let q = if *optional { "?" } else { "" };
                    let _ = writeln!(out, "{n}: {t}{q}");
                    let _ = writeln!(out, "{t}: {term}");
                    continue;
                }
            }
            let sep = match syn {
                Syntax::Gbnf => " ::= ",
                Syntax::Lark => ": ",
            };
            let _ = writeln!(out, "{n}{sep}{}", self.expr(body, syn, true));
        }
        out
    }

    fn name(&self, i: usize, syn: Syntax) -> String {
        let n = &self.rules[i].0;
        match syn {
            Syntax::Gbnf => n.clone(),
            Syntax::Lark if i == 0 => "start".into(),
            Syntax::Lark => n.replace('-', "_"),
        }
    }

    fn expr(&self, e: &Expr, syn: Syntax, top: bool) -> String {
        match e {
            Expr::Lit(s) => quote(s),
            Expr::Class(r) => class_text(r, syn),
            Expr::Ref(i) => self.name(*i, syn),
            Expr::Seq(xs) if xs.is_empty() => "\"\"".into(),
            Expr::Seq(xs) => {
                let s = xs
                    .iter()
                    .map(|x| self.expr(x, syn, false))
                    .collect::<Vec<_>>()
                    .join(" ");
                if top || xs.len() == 1 {
                    s
                } else {
                    format!("({s})")
                }
            }
            Expr::Alt(xs) => {
                let s = xs
                    .iter()
                    .map(|x| self.expr(x, syn, true))
                    .collect::<Vec<_>>()
                    .join(" | ");
                if top {
                    s
                } else {
                    format!("({s})")
                }
            }
            Expr::Rep(x, min, max) => {
                let mut inner = self.expr(x, syn, false);
                if matches!(**x, Expr::Rep(..)) {
                    inner = format!("({inner})");
                }
                let q = match (min, max) {
                    (0, None) => "*".to_string(),
                    (1, None) => "+".to_string(),
                    (0, Some(1)) => "?".to_string(),
                    (m, None) => format!("{{{m},}}"),
                    (m, Some(n)) if m == n => format!("{{{m}}}"),
                    (m, Some(n)) => format!("{{{m},{n}}}"),
                };
                format!("{inner}{q}")
            }
        }
    }
}

/// `e` without its empty string, and whether it had one (then the Lark rule
/// is `TERMINAL?`, since a terminal cannot be empty). `e` has no rule refs.
fn nonempty(e: Expr) -> (Expr, bool) {
    match e {
        Expr::Rep(x, 0, max) => (Expr::Rep(x, 1, max), true),
        Expr::Alt(xs) => {
            let n = xs.len();
            let v: Vec<Expr> = xs
                .into_iter()
                .filter(|x| !matches!(x, Expr::Lit(l) if l.is_empty()))
                .collect();
            let had_empty = v.len() < n;
            (alt(v), had_empty)
        }
        e => (e, false),
    }
}

/// `e` as a Rust-syntax regex (llguidance terminals). Every character that
/// is not a letter or digit is written `\x{..}`, so nothing is special.
fn regex(e: &Expr) -> String {
    let ch = |c: u32| -> String {
        match char::from_u32(c) {
            Some(ch) if ch.is_ascii_alphanumeric() => ch.to_string(),
            _ => format!("\\x{{{c:X}}}"),
        }
    };
    match e {
        Expr::Lit(l) => l.chars().map(|c| ch(c as u32)).collect(),
        Expr::Class(r) => {
            let mut s = String::from("[");
            for &(a, b) in r {
                s.push_str(&ch(a));
                if a != b {
                    s.push('-');
                    s.push_str(&ch(b));
                }
            }
            s.push(']');
            s
        }
        Expr::Ref(_) => unreachable!("value expressions have no refs"),
        Expr::Seq(xs) => xs.iter().map(regex).collect(),
        Expr::Alt(xs) => format!("(?:{})", xs.iter().map(regex).collect::<Vec<_>>().join("|")),
        Expr::Rep(x, min, max) => {
            let inner = regex(x);
            let atom = match **x {
                Expr::Class(_) => inner,
                Expr::Lit(ref l) if l.chars().count() == 1 => inner,
                Expr::Alt(_) => inner,
                _ => format!("(?:{inner})"),
            };
            let q = match (min, max) {
                (0, None) => "*".to_string(),
                (1, None) => "+".to_string(),
                (0, Some(1)) => "?".to_string(),
                (m, None) => format!("{{{m},}}"),
                (m, Some(n)) if m == n => format!("{{{m}}}"),
                (m, Some(n)) => format!("{{{m},{n}}}"),
            };
            format!("{atom}{q}")
        }
    }
}

/// A double-quoted literal with GBNF / Lark escapes.
fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                let _ = write!(out, "\\x{:02X}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A character class; every member is written as an escape so no character
/// is special.
fn class_text(r: &[(u32, u32)], syn: Syntax) -> String {
    let esc = |c: u32| -> String {
        if syn == Syntax::Lark {
            // An inline regex (Rust regex syntax).
            format!("\\x{{{c:X}}}")
        } else if c <= 0xFF {
            format!("\\x{c:02X}")
        } else if c <= 0xFFFF {
            format!("\\u{c:04X}")
        } else {
            format!("\\U{c:08X}")
        }
    };
    let mut out = String::from(if syn == Syntax::Lark { "/[" } else { "[" });
    for &(a, b) in r {
        if a == b {
            out.push_str(&esc(a));
        } else {
            let _ = write!(out, "{}-{}", esc(a), esc(b));
        }
    }
    out.push(']');
    if syn == Syntax::Lark {
        out.push('/');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn int_range_is_exact() {
        for (lo, hi) in [
            (0, 0),
            (1, 1000),
            (1, 64),
            (0, 9),
            (7, 13),
            (95, 1234),
            (10, 19),
            (100, 999),
            (5, 5000),
            (123, 4567),
        ] {
            let seqs = int_range(lo, hi);
            let hit = |n: u64| {
                let s = n.to_string();
                seqs.iter().any(|q| {
                    q.len() == s.len()
                        && q.iter()
                            .zip(s.bytes())
                            .all(|(&(a, b), c)| (a..=b).contains(&c))
                })
            };
            for n in 0..=hi + 50 {
                assert_eq!(hit(n), (lo..=hi).contains(&n), "{lo}..={hi}: {n}");
            }
            // No pattern allows a leading zero except a lone 0.
            for q in &seqs {
                assert!(q.len() == 1 || q[0].0 >= b'1', "{lo}..={hi}: {q:?}");
            }
        }
    }
}

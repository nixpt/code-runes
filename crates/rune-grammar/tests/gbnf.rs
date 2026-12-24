//! The exported grammar against the automaton.
//!
//! - Soundness: every string the exported grammar matches is accepted by
//!   [`Fsm`] and [`parse_line`] (strings are sampled from the grammar's own
//!   rules, plus mutated near-misses).
//! - Completeness: every rune [`encode`] writes that the FSM accepts is
//!   matched, alone and in streams.
//!
//! "Matches" here is [`rune_grammar::gbnf::Rules::matches`], a reference
//! matcher over the same rules the GBNF and Lark text are rendered from.
//! `scripts/gbnf-conformance.sh` closes the loop: it exports the corpus
//! below (`export_conformance_corpus`, ignored by default) and checks that
//! llama.cpp's own grammar engine gives the same verdict on every case.

use rune_grammar::gbnf::{rules, Rules};
use rune_grammar::{
    encode, parse_line, to_gbnf, to_lark, ExportError, ExportOptions, Field, FieldValue, Fsm,
    Grammar, IntentSpec, Kind, Pack, Role, ValueClass,
};

/// Every grammar-checked kind, in a text pack.
static TYPED_TEXT: Pack = Pack {
    name: "ttext",
    values: ValueClass::Text,
    typed: true,
    intents: &[
        IntentSpec {
            name: "BOOK",
            glyph: None,
            role: Role::Message,
            doc: "test",
            fields: &[
                Field::One {
                    name: "from",
                    required: true,
                    kind: Kind::Code { min: 3, max: 3 },
                },
                Field::One {
                    name: "date",
                    required: true,
                    kind: Kind::Date,
                },
                Field::One {
                    name: "at",
                    required: false,
                    kind: Kind::Time,
                },
                Field::One {
                    name: "fare",
                    required: false,
                    kind: Kind::Money,
                },
                Field::One {
                    name: "seats",
                    required: false,
                    kind: Kind::IntRange { min: 1, max: 120 },
                },
                Field::One {
                    name: "class",
                    required: false,
                    kind: Kind::Enum {
                        values: &["eco", "biz", "first class", "café", "咖啡"],
                    },
                },
                Field::One {
                    name: "hold",
                    required: false,
                    kind: Kind::Bool,
                },
                Field::List {
                    stem: "note",
                    plural: "notes",
                    min: 0,
                    kind: Kind::Any,
                },
            ],
        },
        IntentSpec {
            name: "PING",
            glyph: None,
            role: Role::Message,
            doc: "test",
            fields: &[],
        },
    ],
};

/// The same kinds in a short token pack, so lengths, escapes and the
/// money/date caps meet.
static TYPED_TOKEN: Pack = Pack {
    name: "ttok",
    values: ValueClass::Token { max_len: 12 },
    typed: true,
    intents: &[
        IntentSpec {
            name: "FLY",
            glyph: None,
            role: Role::Message,
            doc: "test",
            fields: &[
                Field::List {
                    stem: "leg",
                    plural: "legs",
                    min: 1,
                    kind: Kind::Code { min: 3, max: 3 },
                },
                Field::One {
                    name: "on",
                    required: false,
                    kind: Kind::Date,
                },
                Field::One {
                    name: "at",
                    required: false,
                    kind: Kind::Time,
                },
                Field::One {
                    name: "max",
                    required: false,
                    kind: Kind::Money,
                },
                Field::One {
                    name: "pax",
                    required: false,
                    kind: Kind::IntRange { min: 0, max: 9999 },
                },
                Field::One {
                    name: "cabin",
                    required: false,
                    kind: Kind::Enum {
                        values: &["y", "j", "much-too-long-word"],
                    },
                },
                Field::One {
                    name: "who",
                    required: false,
                    kind: Kind::Any,
                },
                Field::One {
                    name: "path",
                    required: false,
                    kind: Kind::Path,
                },
            ],
        },
        IntentSpec {
            name: "TAG",
            glyph: None,
            role: Role::Message,
            doc: "test",
            fields: &[Field::List {
                stem: "t",
                plural: "ts",
                min: 0,
                kind: Kind::Any,
            }],
        },
    ],
};

/// The kinds again, untyped: the grammar must not enforce them.
static UNTYPED_TOKEN: Pack = Pack {
    name: "utok",
    values: ValueClass::Token { max_len: 4 },
    typed: false,
    intents: &[IntentSpec {
        name: "LOOSE",
        glyph: None,
        role: Role::Message,
        doc: "test",
        fields: &[
            Field::One {
                name: "d",
                required: true,
                kind: Kind::Date,
            },
            Field::One {
                name: "b",
                required: false,
                kind: Kind::Bool,
            },
        ],
    }],
};

static TEXT_ONLY: [&Pack; 1] = [&TYPED_TEXT];
static TOKEN_ONLY: [&Pack; 1] = [&TYPED_TOKEN];
static ALL_TEST: [&Pack; 4] = [
    &rune_grammar::CORE,
    &TYPED_TEXT,
    &TYPED_TOKEN,
    &UNTYPED_TOKEN,
];

fn grammars() -> Vec<(&'static str, Grammar)> {
    vec![
        ("core-and-code", Grammar::core_and_code()),
        ("typed-text", Grammar::new(&TEXT_ONLY)),
        ("typed-token", Grammar::new(&TOKEN_ONLY)),
        ("mixed", Grammar::new(&ALL_TEST)),
    ]
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick_str(&mut self, xs: &[&'static str]) -> &'static str {
        xs[self.below(xs.len())]
    }
}

const FREE: &[&str] = &[
    "x",
    "coffee shop",
    "src/lib.rs",
    "a.rs#1-40",
    "100%",
    "a=b",
    "café",
    "\u{5496}\u{5561}",
    "41_passed",
    "fn main",
    "-",
    "~/x?y&z",
    "\"quoted\"",
    "back\\slash",
    "",
    "true",
    "12",
    "007",
    "USD5.5",
    "2024-02-29",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
];

/// A raw (decoded) value, usually one the kind accepts.
fn gen_value(rng: &mut Rng, kind: Kind) -> String {
    if rng.below(6) == 0 {
        return rng.pick_str(FREE).to_string();
    }
    match kind {
        Kind::Bool => rng.pick_str(&["true", "false"]).into(),
        Kind::Enum { values } => values[rng.below(values.len())].into(),
        Kind::IntRange { min, max } => {
            let span = max - min + 1;
            (min + rng.next() % span).to_string()
        }
        Kind::Date => {
            let y = match rng.below(4) {
                0 => *[0u32, 1900, 2000, 2024, 2100, 2400, 1996]
                    .get(rng.below(7))
                    .unwrap(),
                _ => rng.below(10_000) as u32,
            };
            format!("{:04}-{:02}-{:02}", y, 1 + rng.below(12), 1 + rng.below(31))
        }
        Kind::Time => format!("{:02}{:02}", rng.below(25), rng.below(61)),
        Kind::Money => {
            let cur = rng.pick_str(&["USD", "EUR", "NPR", "usd"]);
            let whole = match rng.below(3) {
                0 => "0".to_string(),
                1 => rng.below(1000).to_string(),
                _ => (rng.next() % 1_000_000_000_000).to_string(),
            };
            match rng.below(3) {
                0 => format!("{cur}{whole}"),
                1 => format!("{cur}{whole}.{}", rng.below(10)),
                _ => format!("{cur}{whole}.{:02}", rng.below(100)),
            }
        }
        Kind::Code { min, max } => {
            let n = usize::from(min) + rng.below(usize::from(max - min) + 2);
            (0..n)
                .map(|_| b"ABCXYZ0189"[rng.below(10)] as char)
                .collect()
        }
        Kind::Any | Kind::Path | Kind::Span => {
            let mut s = String::new();
            for _ in 0..1 + rng.below(3) {
                s.push_str(rng.pick_str(FREE));
            }
            s
        }
    }
}

/// A canonical rune written by [`encode`] that the FSM accepts, if the
/// random fields make one.
fn gen_canonical(rng: &mut Rng, g: &Grammar) -> Option<String> {
    let intents: Vec<&IntentSpec> = g.intents().map(|(_, i)| i).collect();
    let intent = intents[rng.below(intents.len())];
    let mut fields: Vec<(&str, FieldValue)> = Vec::new();
    for f in intent.fields {
        match *f {
            Field::One {
                name,
                required,
                kind,
            } => {
                if required || rng.below(2) == 0 {
                    fields.push((name, FieldValue::One(gen_value(rng, kind))));
                }
            }
            Field::List {
                plural, min, kind, ..
            } => {
                let spread = if rng.below(8) == 0 { 14 } else { 4 };
                let n = usize::from(min) + rng.below(spread);
                if n > 0 {
                    let items = (0..n).map(|_| gen_value(rng, kind)).collect();
                    fields.push((plural, FieldValue::List(items)));
                }
            }
        }
    }
    let op = encode(g, intent.name, &fields).ok()?;
    let s = op.to_compact();
    Fsm::accepts(g, &s).then_some(s)
}

/// A near-miss: a canonical rune or a sampled one, then a few edits or a
/// field swap.
fn gen_near_miss(rng: &mut Rng, g: &Grammar, r: &Rules) -> String {
    let base = match rng.below(2) {
        0 => gen_canonical(rng, g).unwrap_or_else(|| "[PING]".into()),
        _ => r.sample(&mut |n| rng.below(n)),
    };
    let mut chars: Vec<char> = base.chars().collect();
    if rng.below(4) == 0 {
        // Swap two params: the order is no longer canonical.
        let s: String = chars.iter().collect();
        if let Some(inner) = s.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
            let mut parts: Vec<&str> = inner.split(':').collect();
            if parts.len() > 2 {
                let (a, b) = (
                    1 + rng.below(parts.len() - 1),
                    1 + rng.below(parts.len() - 1),
                );
                parts.swap(a, b);
                return format!("[{}]", parts.join(":"));
            }
        }
    }
    let alphabet = [
        '[', ']', ':', '=', ' ', 'a', 'A', '0', '9', '_', 'é', '%', 'F', 'f', '-', '.', '\n', '2',
    ];
    for _ in 0..1 + rng.below(3) {
        let at = if chars.is_empty() {
            0
        } else {
            rng.below(chars.len())
        };
        match rng.below(3) {
            0 if !chars.is_empty() => {
                chars.remove(at);
            }
            1 => chars.insert(at, alphabet[rng.below(alphabet.len())]),
            _ if !chars.is_empty() => chars[at] = alphabet[rng.below(alphabet.len())],
            _ => {}
        }
    }
    chars.into_iter().collect()
}

/// Each line of a stream the grammar matched is a rune the FSM and the
/// parser accept.
fn assert_sound(g: &Grammar, name: &str, s: &str) {
    for line in s.split('\n') {
        assert!(
            Fsm::accepts(g, line),
            "{name}: grammar matched, FSM refused: {line:?}"
        );
        assert!(
            parse_line(g, line).is_ok(),
            "{name}: grammar matched, parser refused: {line:?}"
        );
    }
}

#[test]
fn sampled_strings_are_accepted_by_the_fsm() {
    for (seed, (name, g)) in grammars().into_iter().enumerate() {
        let r = rules(&g, &ExportOptions::default()).unwrap();
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ (seed as u64 + 1));
        for _ in 0..4_000 {
            let s = r.sample(&mut |n| rng.below(n));
            assert!(
                r.matches(&s),
                "{name}: the matcher refused its own sample {s:?}"
            );
            assert_sound(&g, name, &s);
        }
    }
}

#[test]
fn near_misses_the_grammar_matches_are_accepted_by_the_fsm() {
    for (seed, (name, g)) in grammars().into_iter().enumerate() {
        let r = rules(&g, &ExportOptions::default()).unwrap();
        let mut rng = Rng(0xD1B5_4A32_D192_ED03 ^ (seed as u64 + 1));
        let (mut hit, mut miss) = (0, 0);
        for _ in 0..6_000 {
            let s = gen_near_miss(&mut rng, &g, &r);
            if r.matches(&s) {
                assert_sound(&g, name, &s);
                hit += 1;
            } else {
                miss += 1;
            }
        }
        assert!(
            hit > 100 && miss > 1_000,
            "{name}: weak corpus ({hit} matched, {miss} not)"
        );
    }
}

#[test]
fn every_rune_encode_writes_is_matched() {
    for (seed, (name, g)) in grammars().into_iter().enumerate() {
        let r = rules(&g, &ExportOptions::default()).unwrap();
        let mut rng = Rng(0x94D0_49BB_1331_11EB ^ (seed as u64 + 1));
        let mut seen = 0;
        for _ in 0..8_000 {
            if let Some(s) = gen_canonical(&mut rng, &g) {
                assert!(
                    r.matches(&s),
                    "{name}: encode wrote {s:?}, the FSM accepts it, the grammar refused it"
                );
                seen += 1;
            }
        }
        assert!(
            seen > 1_500,
            "{name}: only {seen} canonical runes generated"
        );
    }
}

#[test]
fn streams_and_the_rune_cap() {
    let g = Grammar::core_and_code();
    let free = rules(&g, &ExportOptions::default()).unwrap();
    let three = rules(&g, &ExportOptions { max_runes: Some(3) }).unwrap();
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    let mut lines = Vec::new();
    while lines.len() < 5 {
        if let Some(s) = gen_canonical(&mut rng, &g) {
            lines.push(s);
        }
    }
    for n in 1..=5 {
        let s = lines[..n].join("\n");
        assert!(free.matches(&s), "{s:?}");
        assert_eq!(three.matches(&s), n <= 3, "{n} runes");
    }
    // No blank lines, no trailing newline, no leading whitespace.
    for bad in [
        format!("{}\n", lines[0]),
        format!("{}\n\n{}", lines[0], lines[1]),
        format!(" {}", lines[0]),
        String::new(),
    ] {
        assert!(!free.matches(&bad), "{bad:?}");
    }
}

#[test]
fn canonical_order_required_fields_and_lists() {
    let g = Grammar::core_and_code();
    let r = rules(&g, &ExportOptions::default()).unwrap();
    for (s, want) in [
        ("[SEARCH:target=coffee shop]", true),
        ("[SEARCH:target=x:constraint=open now]", true),
        ("[SEARCH:constraint=open now:target=x]", false),
        ("[SEARCH]", false),
        ("[PLAN:goal=g:step0=a:step1=b]", true),
        ("[PLAN:goal=g:step1=b]", false),
        ("[PLAN:goal=g:step0=a:step0=b]", false),
        ("[ASK:question=what is the status?]", true),
        ("[ASK:question=a:b]", false),
    ] {
        assert_eq!(r.matches(s), want, "{s}");
        if want {
            assert!(Fsm::accepts(&g, s), "{s}");
        }
    }
}

#[test]
fn typed_kinds_are_exact() {
    let g = Grammar::new(&TEXT_ONLY);
    let r = rules(&g, &ExportOptions::default()).unwrap();
    let book = |extra: &str| format!("[BOOK:from=KTM:date=2024-02-29{extra}]");
    for (s, want) in [
        (book(""), true),
        ("[BOOK:from=KTM:date=2023-02-29]".into(), false),
        ("[BOOK:from=KTM:date=2000-02-29]".into(), true),
        ("[BOOK:from=KTM:date=1900-02-29]".into(), false),
        ("[BOOK:from=KTM:date=0000-02-29]".into(), true),
        ("[BOOK:from=KTM:date=2024-04-31]".into(), false),
        ("[BOOK:from=KTM:date=2024-12-31]".into(), true),
        ("[BOOK:from=KT:date=2024-01-01]".into(), false),
        (book(":at=2359"), true),
        (book(":at=2400"), false),
        (book(":fare=USD0.50"), true),
        (book(":fare=USD00"), false),
        (book(":fare=USD5."), false),
        (book(":fare=USD999999999999.99"), true),
        (book(":fare=USD1000000000000"), false),
        (book(":seats=120"), true),
        (book(":seats=121"), false),
        (book(":seats=07"), false),
        (book(":class=first class"), true),
        (book(":class=first"), false),
        (book(":hold=true"), true),
        (book(":hold=yes"), false),
        (book(":note0=anything: no"), false),
        (book(":note0=anything = fine"), true),
    ] {
        assert_eq!(r.matches(&s), want, "{s}");
        assert!(!want || Fsm::accepts(&g, &s), "{s}");
    }
}

#[test]
fn token_values_count_wire_bytes() {
    let g = Grammar::new(&TOKEN_ONLY);
    let r = rules(&g, &ExportOptions::default()).unwrap();
    for (s, want) in [
        ("[FLY:leg0=KTM]", true),
        ("[FLY]", false),
        ("[FLY:leg0=KTM:who=abcdefghijkl]", true),
        ("[FLY:leg0=KTM:who=abcdefghijklm]", false),
        // 1 + 3 + 1 + 3 + 4 = 12 wire bytes, then 13.
        ("[FLY:leg0=KTM:who=a%20b%3Axyzw]", true),
        ("[FLY:leg0=KTM:who=a%20b%3Axyzwq]", false),
        ("[FLY:leg0=KTM:who=a%20b%3A%5Dx]", true),
        ("[FLY:leg0=KTM:who=a%20b%3A%5Dxy]", false),
        ("[FLY:leg0=KTM:who=a%2]", false),
        ("[FLY:leg0=KTM:who=a%2f]", false),
        ("[FLY:leg0=KTM:who=%]", false),
        ("[FLY:leg0=KTM:max=USD999999.99]", true),
        ("[FLY:leg0=KTM:max=USD9999999.9]", true),
        ("[FLY:leg0=KTM:max=USD9999999.99]", false),
        ("[FLY:leg0=KTM:cabin=j]", true),
        ("[FLY:leg0=KTM:cabin=much-too-long-word]", false),
        ("[FLY:leg0=KTM:pax=0]", true),
        ("[FLY:leg0=KTM:path=a%2Fb]", true),
        ("[TAG]", true),
    ] {
        assert_eq!(r.matches(s), want, "{s}");
        assert!(!want || Fsm::accepts(&g, s), "{s}");
    }
}

#[test]
fn untyped_packs_do_not_check_kinds() {
    static ONLY: [&Pack; 1] = [&UNTYPED_TOKEN];
    let g = Grammar::new(&ONLY);
    let r = rules(&g, &ExportOptions::default()).unwrap();
    assert!(r.matches("[LOOSE:d=soon:b=meh]"));
    assert!(Fsm::accepts(&g, "[LOOSE:d=soon:b=meh]"));
}

#[test]
fn unwritable_grammars_and_zero_runes_are_errors() {
    static NOPE: Pack = Pack {
        name: "nope",
        values: ValueClass::Token { max_len: 2 },
        typed: true,
        intents: &[IntentSpec {
            name: "NOPE",
            glyph: None,
            role: Role::Message,
            doc: "test",
            fields: &[Field::One {
                name: "d",
                required: true,
                kind: Kind::Date,
            }],
        }],
    };
    static ONLY: [&Pack; 1] = [&NOPE];
    let g = Grammar::new(&ONLY);
    assert_eq!(
        to_gbnf(&g, &ExportOptions::default()),
        Err(ExportError::Empty)
    );
    assert_eq!(
        to_gbnf(&Grammar::core(), &ExportOptions { max_runes: Some(0) }),
        Err(ExportError::ZeroRunes)
    );
}

#[test]
fn renders_are_stable_and_lark_has_its_header() {
    let g = Grammar::core_and_code();
    let a = to_gbnf(&g, &ExportOptions::default()).unwrap();
    assert_eq!(a, to_gbnf(&g, &ExportOptions::default()).unwrap());
    assert!(
        a.contains("root ::= rune (\"\\n\" rune)*\n"),
        "{}",
        &a[..200]
    );
    let l = to_lark(&g, &ExportOptions { max_runes: Some(4) }).unwrap();
    assert!(l.starts_with("%llguidance {}\n"));
    assert!(
        l.contains("start: rune (\"\\n\" rune){0,3}\n"),
        "{}",
        &l[..300]
    );
}

/// Write the conformance corpus for `scripts/gbnf-conformance.sh`: per
/// grammar, `NAME.gbnf`, `NAME.lark`, and `NAME/NNNNN.txt` cases with
/// `NAME/expect.tsv` (`file<TAB>1|0`, the reference matcher's verdict).
#[test]
#[ignore = "writes files; run by scripts/gbnf-conformance.sh"]
fn export_conformance_corpus() {
    let dir =
        std::path::PathBuf::from(std::env::var("RUNE_GBNF_CORPUS").expect("RUNE_GBNF_CORPUS=dir"));
    let per: usize = std::env::var("RUNE_GBNF_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(600);
    std::fs::create_dir_all(&dir).unwrap();
    for (seed, (name, g)) in grammars().into_iter().enumerate() {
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
        let cases = dir.join(name);
        std::fs::create_dir_all(&cases).unwrap();
        let mut rng = Rng(0x5851_F42D_4C95_7F2D ^ (seed as u64 + 1));
        let mut tsv = String::new();
        let mut n = 0;
        while n < per {
            let s = match n % 4 {
                0 => match gen_canonical(&mut rng, &g) {
                    Some(s) => s,
                    None => continue,
                },
                1 => r.sample(&mut |k| rng.below(k)),
                2 => {
                    let a = gen_canonical(&mut rng, &g)
                        .unwrap_or_else(|| r.sample(&mut |k| rng.below(k)));
                    let b = r.sample(&mut |k| rng.below(k));
                    format!("{a}\n{b}")
                }
                _ => gen_near_miss(&mut rng, &g, &r),
            };
            let verdict = r.matches(&s);
            if verdict {
                assert_sound(&g, name, &s);
            }
            let file = format!("{n:05}.txt");
            std::fs::write(cases.join(&file), &s).unwrap();
            tsv.push_str(&format!("{file}\t{}\n", u8::from(verdict)));
            n += 1;
        }
        std::fs::write(cases.join("expect.tsv"), tsv).unwrap();
    }
}

//! Property test: the FSM admits exactly what the validator accepts.
//!
//! Strings are generated near the grammar (real intent names and keys,
//! values with delimiters, list stems with digits) and then mutated, so both
//! sides see many accepted and many rejected inputs. A small xorshift PRNG
//! keeps the test deterministic and dependency-free.

use rune_grammar::{parse_line, Field, Fsm, Grammar, IntentSpec, Kind, Pack, Role, ValueClass};

/// A vocabulary defined only in this test: typed text values, enums,
/// int ranges, bools and lists. It plugs into the same engine unchanged.
static DEMO: Pack = Pack {
    name: "demo",
    values: ValueClass::Text,
    typed: true,
    intents: &[
        IntentSpec {
            name: "MOVE",
            glyph: None,
            role: Role::Message,
            doc: "demo",
            fields: &[
                Field::One {
                    name: "speed",
                    required: true,
                    kind: Kind::IntRange { min: 1, max: 64 },
                },
                Field::One {
                    name: "gear",
                    required: false,
                    kind: Kind::Enum {
                        values: &["low", "hi"],
                    },
                },
                Field::One {
                    name: "fast",
                    required: false,
                    kind: Kind::Bool,
                },
                Field::List {
                    stem: "tag",
                    plural: "tags",
                    min: 0,
                    kind: Kind::Any,
                },
            ],
        },
        IntentSpec {
            name: "STOP",
            glyph: None,
            role: Role::Message,
            doc: "demo",
            fields: &[Field::One {
                name: "why",
                required: false,
                kind: Kind::Any,
            }],
        },
    ],
};
static DEMO_ONLY: [&Pack; 1] = [&DEMO];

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
    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len())]
    }
    // Separate from `pick` so the element type stays `&str` on older
    // compilers (1.75 infers `T = str` from `push_str` and fails).
    fn pick_str(&mut self, xs: &[&'static str]) -> &'static str {
        xs[self.below(xs.len())]
    }
}

const VALUE_ATOMS: &[&str] = &[
    "x",
    "coffee shop",
    "src/lib.rs",
    "a.rs#1-40",
    "%3A",
    "=",
    ":",
    "[",
    "]",
    " ",
    "\t",
    "\u{e9}",
    "\u{5496}\u{5561}",
    "",
    "41_passed",
    "\u{7f}",
    "\u{1}",
    "fn",
    "-",
    "#",
    "%",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    "true",
    "fals",
    "replace",
    "green",
    "red",
    "12",
    "0",
    "1001",
    "64",
    "fn",
    "struct",
    "low",
    "hi",
];

fn gen_line(rng: &mut Rng, g: &Grammar) -> String {
    let intents: Vec<_> = g.intents().map(|(_, i)| i).collect();
    let intent = *rng.pick(&intents);
    let mut s = String::new();
    if rng.below(8) == 0 {
        s.push_str(rng.pick_str(&[" ", "\t", "  ", "x"]));
    }
    s.push('[');
    s.push_str(match rng.below(12) {
        0 => rng.pick_str(&["SEARCHX", "search", "SUMMARISE", "REF", "", "FIND", "READS"]),
        _ => intent.name,
    });
    let n = rng.below(15);
    for _ in 0..n {
        s.push(':');
        let f = rng.pick(intent.fields);
        let key = match (rng.below(10), f) {
            (0, _) => rng
                .pick_str(&["", "bogus", "step", "target", "x1", "Key", "span"])
                .to_string(),
            (_, rune_grammar::Field::One { name, .. }) => name.to_string(),
            (_, rune_grammar::Field::List { stem, .. }) => {
                format!("{stem}{}", rng.pick_str(&["0", "1", "12", "007", ""]))
            }
        };
        s.push_str(&key);
        if rng.below(20) != 0 {
            s.push('=');
        }
        for _ in 0..rng.below(4) {
            s.push_str(rng.pick_str(VALUE_ATOMS));
        }
    }
    if rng.below(15) != 0 {
        s.push(']');
    }
    if rng.below(15) == 0 {
        s.push_str(rng.pick_str(&[" ", "\n", "]", "[ASK]"]));
    }
    mutate(rng, s)
}

fn mutate(rng: &mut Rng, s: String) -> String {
    if rng.below(3) != 0 {
        return s;
    }
    let mut chars: Vec<char> = s.chars().collect();
    for _ in 0..1 + rng.below(3) {
        let alphabet = ['[', ']', ':', '=', ' ', 'a', 'A', '0', '_', '\u{e9}', '%'];
        let at = if chars.is_empty() {
            0
        } else {
            rng.below(chars.len())
        };
        match rng.below(3) {
            0 if !chars.is_empty() => {
                chars.remove(at);
            }
            1 => chars.insert(at, *rng.pick(&alphabet)),
            _ if !chars.is_empty() => chars[at] = *rng.pick(&alphabet),
            _ => {}
        }
    }
    chars.into_iter().collect()
}

fn check(g: Grammar, seed: u64, cases: usize) -> (usize, usize) {
    let mut rng = Rng(seed);
    let (mut acc, mut rej) = (0, 0);
    for _ in 0..cases {
        let s = gen_line(&mut rng, &g);
        let v = parse_line(&g, &s).is_ok();
        let f = Fsm::accepts(&g, &s);
        assert_eq!(v, f, "validator={v} fsm={f} on {s:?}");
        if v {
            acc += 1
        } else {
            rej += 1
        }
    }
    (acc, rej)
}

#[test]
fn fsm_equals_validator_core() {
    let (acc, rej) = check(Grammar::core(), 0x9E37_79B9_7F4A_7C15, 60_000);
    assert!(acc > 2_000 && rej > 5_000, "coverage acc={acc} rej={rej}");
}

#[test]
fn fsm_equals_validator_code() {
    let (acc, rej) = check(Grammar::code(), 0xD1B5_4A32_D192_ED03, 60_000);
    assert!(acc > 2_000 && rej > 5_000, "coverage acc={acc} rej={rej}");
}

#[test]
fn fsm_equals_validator_core_and_code() {
    let (acc, rej) = check(Grammar::core_and_code(), 0x94D0_49BB_1331_11EB, 60_000);
    assert!(acc > 2_000 && rej > 5_000, "coverage acc={acc} rej={rej}");
}

#[test]
fn fsm_equals_validator_for_a_plugged_in_typed_vocabulary() {
    let (acc, rej) = check(Grammar::new(&DEMO_ONLY), 0x2545_F491_4F6C_DD1D, 60_000);
    assert!(acc > 2_000 && rej > 5_000, "coverage acc={acc} rej={rej}");
    let g = Grammar::new(&DEMO_ONLY);
    assert!(Fsm::accepts(
        &g,
        "[MOVE:speed=64:gear=hi:fast=true:tag0=a b]"
    ));
    assert!(!Fsm::accepts(&g, "[MOVE:speed=65]"));
    assert!(!Fsm::accepts(&g, "[MOVE:speed=0]"));
    assert!(!Fsm::accepts(&g, "[MOVE:speed=8:gear=mid]"));
}

#[test]
fn fsm_equals_validator_on_every_short_string_over_a_tiny_alphabet() {
    // Exhaustive over all strings up to length 6 on an alphabet that can
    // spell `[ASK]`, `[ASK:scope=]` prefixes and their defects.
    let g = Grammar::core();
    let alphabet = ['[', ']', 'A', 'S', 'K', ':', '=', ' '];
    let mut frontier = vec![String::new()];
    for _ in 0..6 {
        let mut next = Vec::new();
        for s in &frontier {
            for c in alphabet {
                let mut t = s.clone();
                t.push(c);
                assert_eq!(parse_line(&g, &t).is_ok(), Fsm::accepts(&g, &t), "{t:?}");
                next.push(t);
            }
        }
        frontier = next;
    }
}

//! A byte-level automaton for one rune line.
//!
//! [`Fsm`] admits exactly the strings [`crate::parse_line`] accepts, for the
//! same [`Grammar`]. Use it to confine a decoder: at each step offer only
//! [`Fsm::allowed_bytes`]; once [`Fsm::is_done`] is true, force end of
//! sequence. For [`Grammar::core`] it keeps the core key sets, the 12-param
//! cap and the value bytes; like the validator it refuses a repeated fixed
//! key and list keys out of sequence, so a decoder cannot loop on one key.
//!
//! The automaton is generic: any [`crate::Pack`] table plugs in. In a typed
//! pack, bool, enum and int-range fields are confined byte by byte through
//! [`crate::Kind::value_prefix_ok`] and closed through
//! [`crate::Kind::value_ok`]. An enum word may be non-ASCII in a text-class
//! pack; it is matched as UTF-8 bytes, so a state may sit inside a character.
//!
//! The state set is finite: names and keys come from the spec, the param
//! count is capped at [`MAX_PARAMS`] (so are the per-field use counts that
//! say which keys are still open), token length at the pack's `max_len`,
//! and typed prefixes by their enum words or range. A list key's digits must
//! spell the next index, so they are matched against that number.
//!
//! A `:` is offered only when another key can follow, so every state the
//! automaton offers a byte into can still reach a complete rune through its
//! keys.

use crate::codec::is_token_byte;
use crate::spec::{Field, IntentSpec, ValueClass, MAX_PARAMS};
use crate::{Grammar, Kind};

/// Index of an intent in the grammar: (pack, intent).
type Ix = (u8, u8);

/// How often each field of the intent has been used so far, in the
/// intent's field order: 0 or 1 for a fixed key, the item count for a list
/// (which is also the next list index). The sum is the param count.
pub type Used = Vec<u8>;

/// Where the automaton is inside a rune line.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum State {
    /// Nothing read yet (optional leading spaces or tabs allowed).
    Init,
    /// Uppercase prefix of at least one intent name.
    Name(String),
    /// A complete intent name.
    AfterName(Ix),
    /// Key characters so far (letters and `_`), and the fields used so far.
    KeyPrefix(Ix, String, Used),
    /// An exact list stem (field index), fields used so far, and how many
    /// digits of the next index (`used[fi]` in decimal) have been read.
    KeyDigits(Ix, u8, Used, u8),
    /// Inside a value of field `fi`: fields used including this param,
    /// token length so far (always 0 for the text class, whose length is
    /// unbounded), and the value so far when the field's kind is checked
    /// by the grammar (empty otherwise, so the state set stays small).
    Value {
        /// The intent.
        ix: Ix,
        /// Fields used, including this param.
        used: Used,
        /// Field index in the intent.
        fi: u8,
        /// Token length so far.
        len: u16,
        /// Value bytes so far, for grammar-checked kinds. They may end
        /// inside a UTF-8 character of an enum word.
        prefix: Vec<u8>,
    },
    /// A complete rune; only end of sequence may follow.
    Done,
    /// A byte was rejected; nothing may follow.
    Error,
}

/// The automaton plus its current state.
#[derive(Debug, Clone)]
pub struct Fsm {
    grammar: Grammar,
    state: State,
}

impl Fsm {
    /// A fresh automaton at the start of a line.
    pub fn new(grammar: Grammar) -> Self {
        Fsm {
            grammar,
            state: State::Init,
        }
    }

    /// The current state.
    pub fn state(&self) -> &State {
        &self.state
    }

    /// Go back to the start of a line.
    pub fn reset(&mut self) {
        self.state = State::Init;
    }

    /// A complete rune has been read; only end-of-sequence may follow.
    pub fn is_done(&self) -> bool {
        self.state == State::Done
    }

    /// A byte was rejected; the line can no longer be a rune.
    pub fn is_error(&self) -> bool {
        self.state == State::Error
    }

    /// Feed one byte. Returns false (and enters the error state) if the
    /// byte is not allowed here.
    pub fn step(&mut self, b: u8) -> bool {
        self.state = transition(&self.grammar, &self.state, b);
        self.state != State::Error
    }

    /// Feed a string. Returns false at the first rejected byte.
    pub fn feed(&mut self, s: &str) -> bool {
        s.bytes().all(|b| self.step(b))
    }

    /// Every byte allowed next. Empty in `Done` and `Error`.
    pub fn allowed_bytes(&self) -> Vec<u8> {
        (0u8..=255)
            .filter(|&b| transition(&self.grammar, &self.state, b) != State::Error)
            .collect()
    }

    /// Does the grammar admit `s` as one complete rune?
    pub fn accepts(grammar: &Grammar, s: &str) -> bool {
        let mut f = Fsm::new(*grammar);
        f.feed(s) && f.is_done()
    }

    /// Successor of `state` on byte `b`, without touching an `Fsm`.
    pub fn transition(grammar: &Grammar, state: &State, b: u8) -> State {
        transition(grammar, state, b)
    }
}

fn spec(g: &Grammar, ix: Ix) -> (ValueClass, bool, &'static IntentSpec) {
    let p = g.packs()[ix.0 as usize];
    (p.values, p.typed, &p.intents[ix.1 as usize])
}

fn value_start(ix: Ix, mut used: Used, fi: u8) -> State {
    used[fi as usize] += 1;
    State::Value {
        ix,
        used,
        fi,
        len: 0,
        prefix: Vec::new(),
    }
}

/// Can these value bytes still grow into a value of `kind`? Enum words are
/// compared as bytes; every other checked kind is ASCII.
fn prefix_ok(kind: Kind, p: &[u8]) -> bool {
    match kind {
        Kind::Enum { values } => values.iter().any(|v| v.as_bytes().starts_with(p)),
        _ => std::str::from_utf8(p).is_ok_and(|p| kind.value_prefix_ok(p)),
    }
}

/// Can field `f` take another param, given how often it was used?
/// A fixed key once; a list as often as the param cap allows.
fn open(f: &Field, used: u8) -> bool {
    match f {
        Field::One { .. } => used == 0,
        Field::List { .. } => true,
    }
}

/// May a `:` and another `key=value` follow?
fn can_add(intent: &IntentSpec, used: &[u8]) -> bool {
    let n: u32 = used.iter().map(|&u| u32::from(u)).sum();
    n < u32::from(MAX_PARAMS) && intent.fields.iter().zip(used).any(|(f, &u)| open(f, u))
}

/// The decimal digits of the next index of list field `fi`.
fn next_index(used: &[u8], fi: u8) -> String {
    used[fi as usize].to_string()
}

fn find_name(g: &Grammar, name: &str) -> Option<Ix> {
    for (pi, p) in g.packs().iter().enumerate() {
        for (ii, i) in p.intents.iter().enumerate() {
            if i.name == name {
                return Some((pi as u8, ii as u8));
            }
        }
    }
    None
}

fn transition(g: &Grammar, state: &State, b: u8) -> State {
    use State::*;
    match state {
        Init => match b {
            b'[' => Name(String::new()),
            b' ' | b'\t' => Init,
            _ => Error,
        },
        Name(prefix) => {
            if !b.is_ascii_uppercase() {
                return Error;
            }
            let mut cand = prefix.clone();
            cand.push(b as char);
            if let Some(ix) = find_name(g, &cand) {
                // Names are prefix-free, so an exact match is final.
                AfterName(ix)
            } else if g.intents().any(|(_, i)| i.name.starts_with(&cand)) {
                Name(cand)
            } else {
                Error
            }
        }
        AfterName(ix) => {
            let (_, _, intent) = spec(g, *ix);
            let used = vec![0u8; intent.fields.len()];
            match b {
                b':' if can_add(intent, &used) => KeyPrefix(*ix, String::new(), used),
                b']' => Done,
                _ => Error,
            }
        }
        KeyPrefix(ix, so_far, used) => {
            let (_, _, intent) = spec(g, *ix);
            if b == b'=' {
                let fixed = intent.fields.iter().enumerate().position(|(fi, f)| {
                    matches!(f, Field::One { name, .. } if *name == so_far) && open(f, used[fi])
                });
                match fixed {
                    Some(fi) => value_start(*ix, used.clone(), fi as u8),
                    None => Error,
                }
            } else if b.is_ascii_lowercase() || b == b'_' {
                let mut cand = so_far.clone();
                cand.push(b as char);
                let live = intent
                    .fields
                    .iter()
                    .zip(used)
                    .any(|(f, &u)| open(f, u) && f.key().starts_with(&cand));
                if live {
                    KeyPrefix(*ix, cand, used.clone())
                } else {
                    Error
                }
            } else if b.is_ascii_digit() {
                let stem = intent
                    .fields
                    .iter()
                    .position(|f| matches!(f, Field::List { stem, .. } if *stem == so_far));
                match stem {
                    Some(fi) if next_index(used, fi as u8).as_bytes()[0] == b => {
                        KeyDigits(*ix, fi as u8, used.clone(), 1)
                    }
                    _ => Error,
                }
            } else {
                Error
            }
        }
        KeyDigits(ix, fi, used, pos) => {
            let want = next_index(used, *fi);
            let want = want.as_bytes();
            let pos = *pos as usize;
            if pos < want.len() && b == want[pos] {
                KeyDigits(*ix, *fi, used.clone(), pos as u8 + 1)
            } else if pos == want.len() && b == b'=' {
                value_start(*ix, used.clone(), *fi)
            } else {
                Error
            }
        }
        Value {
            ix,
            used,
            fi,
            len,
            prefix,
        } => {
            let (class, typed, intent) = spec(g, *ix);
            let kind = intent.fields[*fi as usize].kind();
            let checked = typed && kind.grammar_checked();
            let class_end = match class {
                ValueClass::Text => true,
                ValueClass::Token { .. } => *len >= 1,
            };
            let can_end = class_end
                && (!checked || std::str::from_utf8(prefix).is_ok_and(|v| kind.value_ok(v)));
            match b {
                b':' if can_end && can_add(intent, used) => {
                    KeyPrefix(*ix, String::new(), used.clone())
                }
                b']' if can_end => Done,
                _ => {
                    let len2 = match class {
                        ValueClass::Text if b >= 0x20 && b != b':' && b != b'[' && b != b']' => 0,
                        ValueClass::Token { max_len } if is_token_byte(b) && *len < max_len => {
                            len + 1
                        }
                        _ => return Error,
                    };
                    let mut p = prefix.clone();
                    if checked {
                        p.push(b);
                        if !prefix_ok(kind, &p) {
                            return Error;
                        }
                    }
                    Value {
                        ix: *ix,
                        used: used.clone(),
                        fi: *fi,
                        len: len2,
                        prefix: p,
                    }
                }
            }
        }
        Done | Error => Error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashSet, VecDeque};

    /// Every state reachable from `Init`, with its successors.
    fn graph(g: Grammar) -> Vec<(State, Vec<State>)> {
        let mut seen = HashSet::new();
        let mut work = VecDeque::from([State::Init]);
        seen.insert(State::Init);
        let mut out = Vec::new();
        while let Some(s) = work.pop_front() {
            let mut next = Vec::new();
            for b in 0u8..=255 {
                let t = transition(&g, &s, b);
                if t != State::Error {
                    if seen.insert(t.clone()) {
                        work.push_back(t.clone());
                    }
                    next.push(t);
                }
            }
            out.push((s, next));
        }
        out
    }

    /// States from which `Done` cannot be reached.
    fn dead_states(graph: &[(State, Vec<State>)]) -> Vec<State> {
        let mut live: HashSet<&State> = HashSet::from([&State::Done]);
        loop {
            let before = live.len();
            for (s, next) in graph {
                if !live.contains(s) && next.iter().any(|t| live.contains(t)) {
                    live.insert(s);
                }
            }
            if live.len() == before {
                break;
            }
        }
        graph
            .iter()
            .filter(|(s, _)| !live.contains(s))
            .map(|(s, _)| s.clone())
            .collect()
    }

    #[test]
    fn state_set_is_finite_and_every_state_can_finish() {
        let core = graph(Grammar::core());
        let code = graph(Grammar::code());
        eprintln!("reachable states: core {}, code {}", core.len(), code.len());
        assert!(core.len() < 20_000, "{}", core.len());
        // Int-range prefixes times the sets of keys still open dominate.
        assert!(code.len() < 400_000, "{}", code.len());
        // A confined decoder can never be led into a state it cannot
        // finish: every offered byte keeps a complete rune reachable.
        assert_eq!(dead_states(&core), Vec::<State>::new());
        assert_eq!(dead_states(&code), Vec::<State>::new());
    }

    #[test]
    fn non_ascii_enum_words_are_walked_byte_by_byte() {
        // `é` and `è` share their first byte, so the walk forks mid-character.
        let pack = crate::load_pack(
            r#"{"name":"cafe","intents":[{"name":"ORDER","role":"read","doc":"x","fields":[
                {"field":"one","name":"drink","kind":{"kind":"enum",
                 "values":["café","cafè","tea","咖啡"]}}]}]}"#,
        )
        .unwrap();
        let g = Grammar::new(Box::leak(Box::new([pack])));
        assert_eq!(dead_states(&graph(g)), Vec::<State>::new());

        let mut f = Fsm::new(g);
        assert!(f.feed("[ORDER:drink=caf"));
        assert_eq!(f.allowed_bytes(), vec![0xC3]);
        assert!(f.step(0xC3));
        // Inside the character: only its second bytes, no early close.
        assert_eq!(f.allowed_bytes(), vec![0xA8, 0xA9]);
        assert!(f.step(0xA9));
        assert_eq!(f.allowed_bytes(), vec![b']']);

        for ok in ["café", "cafè", "tea", "咖啡"] {
            let line = format!("[ORDER:drink={ok}]");
            assert!(crate::parse_line(&g, &line).is_ok(), "{line}");
            assert!(Fsm::accepts(&g, &line), "{line}");
        }
        for bad in ["caf", "cafe", "cafê", "咖", "téa"] {
            let line = format!("[ORDER:drink={bad}]");
            assert!(crate::parse_line(&g, &line).is_err(), "{line}");
            assert!(!Fsm::accepts(&g, &line), "{line}");
        }
    }

    #[test]
    fn repeated_keys_are_not_offered() {
        let g = Grammar::code();
        let mut f = Fsm::new(g);
        assert!(f.feed("[DEF:symbol=a:"));
        // `symbol` is used; `scope` and `kind` are still open.
        assert!(!f.allowed_bytes().contains(&b'y'));
        assert!(f.allowed_bytes().contains(&b's'));
        assert!(f.feed("s"));
        assert!(!f.allowed_bytes().contains(&b'y'));
        assert!(!Fsm::accepts(&g, "[DEF:symbol=a:symbol=b]"));
        // Lists: only the next index is offered.
        let mut f = Fsm::new(g);
        assert!(f.feed("[READ:span0=a:span"));
        assert_eq!(f.allowed_bytes(), vec![b'1']);
        assert!(!Fsm::accepts(&g, "[READ:span0=a:span0=b]"));
        assert!(Fsm::accepts(&g, "[READ:span0=a:span1=b]"));
        let mut f = Fsm::new(g);
        let ten: String = (0..10).map(|i| format!(":span{i}=a")).collect();
        assert!(f.feed(&format!("[READ{ten}:span1")));
        assert_eq!(f.allowed_bytes(), vec![b'0']);
        // All fixed keys used and no list: `:` is not offered.
        let mut f = Fsm::new(Grammar::core());
        assert!(f.feed("[SEARCH:constraint=b:target=a"));
        assert!(!f.allowed_bytes().contains(&b':'));
        assert!(f.allowed_bytes().contains(&b']'));
    }

    #[test]
    fn int_range_prefixes_that_cannot_finish_are_refused() {
        let g = Grammar::code();
        let mut f = Fsm::new(g);
        assert!(f.feed("[GREP:pattern=x:max="));
        assert!(!f.allowed_bytes().contains(&b'0'));
        assert!(f.allowed_bytes().contains(&b'1'));
    }

    #[test]
    fn done_offers_nothing_so_decoders_force_eos() {
        let mut f = Fsm::new(Grammar::core());
        assert!(f.feed("[ASK:question=x]"));
        assert!(f.is_done());
        assert!(f.allowed_bytes().is_empty());
    }

    #[test]
    fn twelfth_param_only_closes() {
        let mut f = Fsm::new(Grammar::core());
        let twelve: String = (0..12).map(|i| format!(":step{i}=s")).collect();
        assert!(f.feed(&format!("[PLAN{twelve}")));
        assert!(!f.allowed_bytes().contains(&b':'));
        assert!(f.allowed_bytes().contains(&b']'));
    }

    #[test]
    fn token_length_cap_is_enforced() {
        let g = Grammar::code();
        let at_cap = "a".repeat(crate::CODE_TOKEN_MAX as usize);
        assert!(Fsm::accepts(&g, &format!("[DEF:symbol={at_cap}]")));
        assert!(!Fsm::accepts(&g, &format!("[DEF:symbol={at_cap}a]")));
        assert!(!Fsm::accepts(&g, "[DEF:symbol=]"));
    }
}

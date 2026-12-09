//! A byte-level automaton for one rune line.
//!
//! [`Fsm`] admits exactly the strings [`crate::parse_line`] accepts, for the
//! same [`Grammar`]. Use it to confine a decoder: at each step offer only
//! [`Fsm::allowed_bytes`]; once [`Fsm::is_done`] is true, force end of
//! sequence. For [`Grammar::core`] it admits the same language as the
//! existing single-op core decoders (same key sets, same 12-param cap, same
//! value bytes).
//!
//! The automaton is generic: any [`crate::Pack`] table plugs in. In a typed
//! pack, bool, enum and int-range fields are confined byte by byte through
//! [`crate::Kind::value_prefix_ok`] and closed through
//! [`crate::Kind::value_ok`].
//!
//! The state set is finite: names and keys come from the spec, the param
//! count is capped at [`MAX_PARAMS`], token length at the pack's `max_len`,
//! and typed prefixes by their enum words or range. Digits after a list stem
//! loop in one state.

use crate::codec::is_token_byte;
use crate::spec::{Field, IntentSpec, ValueClass, MAX_PARAMS};
use crate::Grammar;

/// Index of an intent in the grammar: (pack, intent).
type Ix = (u8, u8);

/// Where the automaton is inside a rune line.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum State {
    /// Nothing read yet (optional leading spaces or tabs allowed).
    Init,
    /// Uppercase prefix of at least one intent name.
    Name(String),
    /// A complete intent name.
    AfterName(Ix),
    /// Key characters so far (letters and `_`), params completed so far.
    KeyPrefix(Ix, String, u8),
    /// An exact list stem (field index) followed by 1+ digits.
    KeyDigits(Ix, u8, u8),
    /// Inside a value of field `fi`: params including this one, token
    /// length so far (always 0 for the text class, whose length is
    /// unbounded), and the value so far when the field's kind is checked
    /// by the grammar (empty otherwise, so the state set stays small).
    Value {
        /// The intent.
        ix: Ix,
        /// Params including this one.
        n: u8,
        /// Field index in the intent.
        fi: u8,
        /// Token length so far.
        len: u16,
        /// Value so far, for grammar-checked kinds.
        prefix: String,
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

fn value_start(ix: Ix, n: u8, fi: u8) -> State {
    State::Value {
        ix,
        n,
        fi,
        len: 0,
        prefix: String::new(),
    }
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
        AfterName(ix) => match b {
            b':' => KeyPrefix(*ix, String::new(), 0),
            b']' => Done,
            _ => Error,
        },
        KeyPrefix(ix, so_far, n) => {
            let (_, _, intent) = spec(g, *ix);
            if b == b'=' {
                let fixed = intent
                    .fields
                    .iter()
                    .position(|f| matches!(f, Field::One { name, .. } if *name == so_far));
                match fixed {
                    Some(fi) => value_start(*ix, n + 1, fi as u8),
                    None => Error,
                }
            } else if b.is_ascii_lowercase() || b == b'_' {
                let mut cand = so_far.clone();
                cand.push(b as char);
                if intent.fields.iter().any(|f| f.key().starts_with(&cand)) {
                    KeyPrefix(*ix, cand, *n)
                } else {
                    Error
                }
            } else if b.is_ascii_digit() {
                let stem = intent
                    .fields
                    .iter()
                    .position(|f| matches!(f, Field::List { stem, .. } if *stem == so_far));
                match stem {
                    Some(fi) => KeyDigits(*ix, fi as u8, *n),
                    None => Error,
                }
            } else {
                Error
            }
        }
        KeyDigits(ix, fi, n) => match b {
            b'0'..=b'9' => KeyDigits(*ix, *fi, *n),
            b'=' => value_start(*ix, n + 1, *fi),
            _ => Error,
        },
        Value {
            ix,
            n,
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
            let can_end = class_end && (!checked || kind.value_ok(prefix));
            match b {
                b':' if can_end && *n < MAX_PARAMS => KeyPrefix(*ix, String::new(), *n),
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
                        // Value bytes here are ASCII for tokens; for text a
                        // non-ASCII byte can never extend a typed value.
                        if !b.is_ascii() {
                            return Error;
                        }
                        p.push(b as char);
                        if !kind.value_prefix_ok(&p) {
                            return Error;
                        }
                    }
                    Value {
                        ix: *ix,
                        n: *n,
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

    fn reachable(g: Grammar) -> usize {
        let mut seen = HashSet::new();
        let mut work = VecDeque::from([State::Init]);
        seen.insert(State::Init);
        while let Some(s) = work.pop_front() {
            for b in 0u8..=255 {
                let t = transition(&g, &s, b);
                if t != State::Error && seen.insert(t.clone()) {
                    work.push_back(t);
                }
            }
        }
        seen.len()
    }

    #[test]
    fn state_set_is_finite_and_small() {
        let core = reachable(Grammar::core());
        let both = reachable(Grammar::core_and_code());
        assert!(core < 5_000, "{core}");
        // Int-range prefixes dominate (GREP/REFS max up to 1000, per param slot).
        assert!(both < 100_000, "{both}");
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

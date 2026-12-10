//! The envelope: who sent a rune stream, how sure they are, and what it is
//! about.
//!
//! A rune says what to do. An [`Envelope`] adds what a receiving agent
//! needs to weigh it: the sender, a confidence between 0 and 1, the task
//! and domain it belongs to, the entities it names and any constraints.
//! It is plain data (JSON through serde); the runes inside stay the ASCII
//! compact stream, checked by [`Envelope::check`].
//!
//! ```
//! use rune_grammar::envelope::{Envelope, Sender};
//! use rune_grammar::Grammar;
//!
//! let g = Grammar::core_and_code();
//! let env = Envelope::new("m1", Sender::new("reviewer"), "[VERIFY:claim=gate_green]", 0.9);
//! assert_eq!(env.check(&g).unwrap().len(), 1);
//! let json = serde_json::to_string(&env).unwrap();
//! let back: Envelope = serde_json::from_str(&json).unwrap();
//! assert_eq!(back, env);
//! ```

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::codec::{parse_stream, Op, ParseError};
use crate::Grammar;

/// A rune stream with its sender, confidence and context.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    /// Caller-chosen message id, unique per sender.
    pub id: String,
    /// Who sent it.
    pub from: Sender,
    /// The rune stream: ASCII compact form, one rune per line.
    pub runes: String,
    /// How sure the sender is, from 0.0 to 1.0. Deserializing refuses any
    /// other value.
    #[serde(deserialize_with = "unit_interval")]
    pub confidence: f32,
    /// What the stream belongs to.
    #[serde(default, skip_serializing_if = "Context::is_empty")]
    pub context: Context,
    /// Things the stream names, with their type.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entities: Vec<Entity>,
    /// Rules the receiver must respect while acting on the stream.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<Constraint>,
    /// The agreement the stream is written under: which packs, and which
    /// glyph means which rune. The receiver reads it under the same one;
    /// without it, a glyph means nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agreement: Option<String>,
}

/// The sending agent, as the sender states it. Nothing here is verified:
/// treat it as a claim, and authenticate the transport if it matters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sender {
    /// The agent's name.
    pub name: String,
    /// Its role, when it has one (`reviewer`, `lead`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// Version of the agent or its model, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

impl Sender {
    /// A sender with a name and nothing else.
    pub fn new(name: impl Into<String>) -> Self {
        Sender {
            name: name.into(),
            role: None,
            version: None,
        }
    }
}

fn unit_interval<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    let c = f32::deserialize(d)?;
    if (0.0..=1.0).contains(&c) {
        Ok(c)
    } else {
        Err(serde::de::Error::custom(format!(
            "confidence {c} is not between 0 and 1"
        )))
    }
}

/// What a stream belongs to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Context {
    /// Subject area (`build`, `release`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    /// Ticket or task id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// Key of a stored memory the stream builds on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<String>,
}

impl Context {
    /// True when no field is set.
    pub fn is_empty(&self) -> bool {
        self.domain.is_none() && self.task.is_none() && self.memory.is_none()
    }
}

/// A thing the stream names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entity {
    /// Its name as written in the stream.
    pub name: String,
    /// What kind of thing it is (`file`, `symbol`, `branch`).
    #[serde(rename = "type")]
    pub kind: String,
    /// Anything else known about it.
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub properties: serde_json::Value,
}

/// A rule for acting on the stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Constraint {
    /// The rule in a few words.
    pub rule: String,
    /// Where it applies, when not everywhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

/// Why an envelope is not usable.
#[derive(Debug, Clone, PartialEq)]
pub enum EnvelopeError {
    /// `id` is empty.
    MissingId,
    /// `from.name` is empty.
    MissingSender,
    /// `confidence` is not a number from 0.0 to 1.0.
    Confidence(f32),
    /// The stream holds no runes.
    Empty,
    /// A line of the stream does not parse.
    Rune {
        /// 1-based line in `runes`.
        line: usize,
        /// The parse error.
        error: ParseError,
    },
}

impl fmt::Display for EnvelopeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EnvelopeError::MissingId => write!(f, "the envelope has no id"),
            EnvelopeError::MissingSender => write!(f, "the envelope has no sender name"),
            EnvelopeError::Confidence(c) => {
                write!(f, "confidence {c} is not between 0 and 1")
            }
            EnvelopeError::Empty => write!(f, "the envelope carries no runes"),
            EnvelopeError::Rune { line, error } => write!(f, "rune line {line}: {error}"),
        }
    }
}

impl std::error::Error for EnvelopeError {}

impl Envelope {
    /// An envelope with no context, entities or constraints.
    pub fn new(
        id: impl Into<String>,
        from: Sender,
        runes: impl Into<String>,
        confidence: f32,
    ) -> Self {
        Envelope {
            id: id.into(),
            from,
            runes: runes.into(),
            confidence,
            context: Context::default(),
            entities: Vec::new(),
            constraints: Vec::new(),
            agreement: None,
        }
    }

    /// Check the envelope and parse its runes. Returns the ops in order.
    pub fn check(&self, g: &Grammar) -> Result<Vec<Op>, EnvelopeError> {
        if self.id.trim().is_empty() {
            return Err(EnvelopeError::MissingId);
        }
        if self.from.name.trim().is_empty() {
            return Err(EnvelopeError::MissingSender);
        }
        if !(0.0..=1.0).contains(&self.confidence) {
            // Also catches NaN, which compares false with everything.
            return Err(EnvelopeError::Confidence(self.confidence));
        }
        let mut ops = Vec::new();
        for (line, r) in parse_stream(g, &self.runes) {
            ops.push(r.map_err(|error| EnvelopeError::Rune { line, error })?);
        }
        if ops.is_empty() {
            return Err(EnvelopeError::Empty);
        }
        Ok(ops)
    }
}

/// The confidence of a chain of envelopes: the weakest link. An empty
/// chain is 1.0. Values outside 0..1 are clamped and NaN counts as 0, so a
/// malformed envelope can only lower the result.
pub fn chain_confidence(envelopes: &[Envelope]) -> f32 {
    envelopes
        .iter()
        .map(|e| {
            if e.confidence.is_nan() {
                0.0
            } else {
                e.confidence.clamp(0.0, 1.0)
            }
        })
        .fold(1.0_f32, f32::min)
}

/// A confidence read from certainty words in a sentence, for a translator
/// that has nothing better: `definitely`, `certainly`, `must` give 0.95;
/// `probably`, `likely`, `should` 0.75; `maybe`, `perhaps`, `might` 0.5;
/// `doubt`, `unlikely`, `unsure` 0.25; anything else 0.8.
///
/// Words are matched whole, and the doubting words are checked first, so
/// "unlikely" is 0.25 and "mustard" is not "must".
///
/// ```
/// use rune_grammar::envelope::confidence_from_words;
///
/// assert_eq!(confidence_from_words("It is unlikely to build"), 0.25);
/// assert_eq!(confidence_from_words("Maybe check the gate"), 0.5);
/// assert_eq!(confidence_from_words("Pass the mustard"), 0.8);
/// ```
pub fn confidence_from_words(text: &str) -> f32 {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .collect();
    let has = |set: &[&str]| words.iter().any(|w| set.contains(w));
    if has(&["doubt", "doubtful", "unlikely", "unsure"]) {
        0.25
    } else if has(&["maybe", "perhaps", "might"]) {
        0.5
    } else if has(&["probably", "likely", "should"]) {
        0.75
    } else if has(&["definitely", "certainly", "must"]) {
        0.95
    } else {
        0.8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g() -> Grammar {
        Grammar::core_and_code()
    }

    #[test]
    fn checks_every_field() {
        let ok = Envelope::new(
            "m1",
            Sender::new("a"),
            "[DEF:symbol=x]\n[REFS:symbol=x]",
            0.7,
        );
        assert_eq!(ok.check(&g()).unwrap().len(), 2);

        let mut e = ok.clone();
        e.id = " ".into();
        assert_eq!(e.check(&g()), Err(EnvelopeError::MissingId));
        let mut e = ok.clone();
        e.from.name.clear();
        assert_eq!(e.check(&g()), Err(EnvelopeError::MissingSender));
        for bad in [-0.1, 1.5, f32::NAN, f32::INFINITY] {
            let mut e = ok.clone();
            e.confidence = bad;
            assert!(
                matches!(e.check(&g()), Err(EnvelopeError::Confidence(_))),
                "{bad}"
            );
        }
        let mut e = ok.clone();
        e.runes = "\n\n".into();
        assert_eq!(e.check(&g()), Err(EnvelopeError::Empty));
        let mut e = ok;
        e.runes = "[DEF:symbol=x]\n[DEF:symbol=a b]".into();
        assert!(matches!(
            e.check(&g()),
            Err(EnvelopeError::Rune { line: 2, .. })
        ));
    }

    #[test]
    fn json_round_trip_and_minimal_form() {
        let mut env = Envelope::new("m2", Sender::new("lead"), "[WORK:ticket=CR-12]", 0.95);
        assert_eq!(
            serde_json::to_string(&env).unwrap(),
            r#"{"id":"m2","from":{"name":"lead"},"runes":"[WORK:ticket=CR-12]","confidence":0.95}"#
        );
        env.from.role = Some("lead".into());
        env.context.task = Some("CR-12".into());
        env.entities.push(Entity {
            name: "src/fsm.rs".into(),
            kind: "file".into(),
            properties: serde_json::json!({"lines": 447}),
        });
        env.constraints.push(Constraint {
            rule: "no_public_api_change".into(),
            scope: Some("rune-grammar".into()),
        });
        let json = serde_json::to_string(&env).unwrap();
        assert!(json.contains(r#""type":"file""#));
        let back: Envelope = serde_json::from_str(&json).unwrap();
        assert_eq!(back, env);
    }

    #[test]
    fn json_refuses_confidence_outside_0_1() {
        for c in ["1.5", "-0.1", "1e9"] {
            let json = format!(
                r#"{{"id":"m","from":{{"name":"a"}},"runes":"[DEF:symbol=x]","confidence":{c}}}"#
            );
            assert!(serde_json::from_str::<Envelope>(&json).is_err(), "{c}");
        }
        let ok = r#"{"id":"m","from":{"name":"a"},"runes":"[DEF:symbol=x]","confidence":1}"#;
        assert_eq!(
            serde_json::from_str::<Envelope>(ok).unwrap().confidence,
            1.0
        );
    }

    #[test]
    fn chain_is_the_weakest_link() {
        let e = |c: f32| Envelope::new("m", Sender::new("a"), "[DEF:symbol=x]", c);
        assert_eq!(chain_confidence(&[]), 1.0);
        assert_eq!(chain_confidence(&[e(0.95), e(0.85), e(0.4), e(0.9)]), 0.4);
        assert_eq!(chain_confidence(&[e(0.9), e(7.0)]), 0.9);
        assert_eq!(chain_confidence(&[e(0.9), e(f32::NAN)]), 0.0);
    }

    #[test]
    fn certainty_words() {
        assert_eq!(confidence_from_words("Definitely find this"), 0.95);
        assert_eq!(confidence_from_words("we MUST ship"), 0.95);
        assert_eq!(confidence_from_words("it should build"), 0.75);
        assert_eq!(confidence_from_words("probably fine"), 0.75);
        assert_eq!(confidence_from_words("perhaps later"), 0.5);
        assert_eq!(confidence_from_words("I doubt it"), 0.25);
        assert_eq!(confidence_from_words("unlikely to pass"), 0.25);
        assert_eq!(confidence_from_words("this might be unlikely"), 0.25);
        assert_eq!(confidence_from_words("find the docs"), 0.8);
        assert_eq!(confidence_from_words("mustard and shoulder"), 0.8);
    }
}

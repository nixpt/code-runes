//! The `UserPromptSubmit` hook (Claude Code, and any harness that sends the
//! same JSON): each message the user sends gets a rune reading added to the
//! model's context next to it.
//!
//! What it reads, in order (slash commands, `!` lines and messages over
//! [`MAX_CHARS`] are skipped):
//!
//! 1. Typed stand-ins are expanded first, so a person who cannot type or see
//!    emoji can still send them: `:verify:` (an intent's glyph), `:+1:`,
//!    `:-1:`, `:howdy:` (the gestures below), or a codepoint such as
//!    `0x1F44D` or `U+1F44D`.
//! 2. Runes, in ASCII or glyph form, are explained. No model.
//! 3. A lone gesture or intent glyph is read as the answer to the last
//!    question in the transcript. No model:
//!    - 👍 yes: an `EXECUTE` of the question;
//!    - 👎 no;
//!    - 🤠 howdy: `[ASK:question=status]`, the user asks how you are doing;
//!    - an intent glyph (⚡️, ✅️, 🗜️, ...): that intent applied to the
//!      question, when the question fits its first field.
//! 4. Anything else is English: translated only when `CODE_RUNES_TRANSLATOR`
//!    names a model command (see [`crate::translate`]).
//!
//! The hook never blocks a message: on any problem it prints nothing and
//! exits 0, and the message goes through unchanged. `CODE_RUNES_HOOK=off`
//! turns it off entirely.
//!
//! Environment:
//! - `CODE_RUNES_TRANSLATOR`: the model command, e.g. `claude -p --model haiku`.
//! - `CODE_RUNES_TRANSLATOR_TIMEOUT`: seconds per model call (default 12;
//!   two calls must fit in the hook's own 30 s limit).
//! - `CODE_RUNES_HOOK=off`: do nothing.

use std::time::Duration;

use rune_grammar::{expand_typed, explain_stream, from_glyphs, Grammar};
use serde_json::{json, Value};

use crate::translate::{check, core_text, Translator};

/// Messages longer than this are not translated.
pub const MAX_CHARS: usize = 4000;
/// A message this short may be a reply to the last question asked.
pub const SHORT_CHARS: usize = 60;

const VS16: char = '\u{FE0F}';

/// A reply made of one glyph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    /// 👍 (`:+1:`, `:thumbsup:`).
    Yes,
    /// 👎 (`:-1:`, `:thumbsdown:`).
    No,
    /// 🤠 (`:howdy:`, `:cowboy:`): how are you doing?
    Howdy,
    /// An intent's glyph on its own.
    Intent(&'static str),
}

/// Gesture shortcodes, expanded before the grammar's own stand-ins.
const GESTURE_CODES: [(&str, &str); 6] = [
    (":+1:", "\u{1F44D}"),
    (":thumbsup:", "\u{1F44D}"),
    (":-1:", "\u{1F44E}"),
    (":thumbsdown:", "\u{1F44E}"),
    (":howdy:", "\u{1F920}"),
    (":cowboy:", "\u{1F920}"),
];

/// [`expand_typed`] plus the gesture shortcodes.
pub fn expand(g: &Grammar, text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for piece in text.split_inclusive(char::is_whitespace) {
        let word = piece.trim_end_matches(char::is_whitespace);
        match GESTURE_CODES.iter().find(|(code, _)| *code == word) {
            Some((_, glyph)) => {
                out.push_str(glyph);
                out.push_str(&piece[word.len()..]);
            }
            None => out.push_str(piece),
        }
    }
    expand_typed(g, &out)
}

/// The gesture `text` is, if it is exactly one (skin tones and the emoji
/// variation selector are ignored).
pub fn gesture(g: &Grammar, text: &str) -> Option<Gesture> {
    let bare: String = text
        .trim()
        .chars()
        .filter(|&c| c != VS16 && !('\u{1F3FB}'..='\u{1F3FF}').contains(&c))
        .collect();
    match bare.as_str() {
        "\u{1F44D}" => return Some(Gesture::Yes),
        "\u{1F44E}" => return Some(Gesture::No),
        "\u{1F920}" => return Some(Gesture::Howdy),
        _ => {}
    }
    g.intents()
        .find(|(_, spec)| {
            spec.glyph
                .is_some_and(|gl| gl.trim_end_matches(VS16) == bare)
        })
        .map(|(_, spec)| Gesture::Intent(spec.name))
}

/// The rune reading of a gesture, given the question it answers. Returns
/// the runes (possibly empty) and a sentence for the context.
pub fn read_gesture(g: &Grammar, gesture: Gesture, question: Option<&str>) -> (String, String) {
    let q = question.map(core_text).filter(|q| !q.is_empty());
    let to = |what: &str| match question {
        Some(qq) => format!("{what}, the answer to \"{qq}\""),
        None => format!("{what} (no question found in the transcript)"),
    };
    match gesture {
        Gesture::Yes => (
            q.map(|q| format!("[EXECUTE:task={q}:async=false]"))
                .unwrap_or_default(),
            to("\u{1F44D} yes"),
        ),
        Gesture::No => (String::new(), to("\u{1F44E} no")),
        Gesture::Howdy => (
            "[ASK:question=status]".into(),
            "\u{1F920} howdy? The user asks how you are doing: answer with your status".into(),
        ),
        Gesture::Intent(name) => {
            let Some((_, spec)) = g.intent(name) else {
                return (String::new(), String::new());
            };
            let glyph = spec.glyph.unwrap_or(name);
            let rune = q.and_then(|q| {
                let first = match spec.fields.first()? {
                    rune_grammar::Field::One { name, .. } => name.to_string(),
                    rune_grammar::Field::List { stem, .. } => format!("{stem}0"),
                };
                let mut r = format!("[{name}:{first}={q}");
                if name == "EXECUTE" {
                    r += ":async=false";
                }
                r.push(']');
                check(g, &r).is_ok().then_some(r)
            });
            (
                rune.unwrap_or_default(),
                to(&format!("{glyph} {name} ({})", spec.doc.to_lowercase())),
            )
        }
    }
}

/// The context text the hook adds for one hook input, or `None` to stay
/// silent. `command` is the translator command, if any.
pub fn reading(
    g: &Grammar,
    input: &str,
    command: Option<&str>,
    timeout: Duration,
) -> Option<String> {
    let command = command.map(str::trim).filter(|c| !c.is_empty());
    let v: Value = serde_json::from_str(input).ok()?;
    let prompt = v.get("prompt")?.as_str()?.trim();
    if prompt.is_empty()
        || prompt.starts_with('/')
        || prompt.starts_with('!')
        || prompt.chars().count() > MAX_CHARS
    {
        return None;
    }
    let typed = expand(g, prompt);
    let expanded = typed != prompt;
    let question = || {
        (prompt.chars().count() <= SHORT_CHARS)
            .then(|| {
                v.get("transcript_path")
                    .and_then(Value::as_str)
                    .and_then(last_question)
            })
            .flatten()
    };

    // Runes (ASCII or glyph form): explain them, no model call.
    let ascii = from_glyphs(g, &crate::packs::expand_patterns(&typed));
    let (runes, how) = if check(g, &ascii).is_ok() {
        let how = if expanded {
            "written as runes, typed with stand-ins".to_string()
        } else {
            "written as runes".to_string()
        };
        (ascii, how)
    } else if let Some(gest) = gesture(g, &typed) {
        // A lone gesture or intent glyph answers the last question.
        let q = question();
        let (runes, said) = read_gesture(g, gest, q.as_deref());
        let typed_as = if expanded {
            format!(" (typed as `{prompt}`)")
        } else {
            String::new()
        };
        let mut c = format!(
            "code-runes reading of the user's reply{typed_as}: {said}. \
             It is a machine reading: the user's own words take precedence."
        );
        if !runes.is_empty() {
            let english: Vec<String> = explain_stream(g, &runes)
                .into_iter()
                .map(|e| format!("  {}", e.text))
                .collect();
            c += &format!("\n{runes}\n{}", english.join("\n"));
        }
        return Some(c);
    } else {
        let command = command?;
        let context = question();
        let mut t = Translator::new(command);
        t.timeout = timeout;
        let tr = t.translate(g, prompt, context.as_deref());
        let mut how = format!("translated by `{command}`");
        if let Some(c) = &context {
            how += &format!(", read as the answer to \"{c}\"");
        }
        if tr.attempts > 1 && !tr.fallback {
            how += ", corrected once by the grammar check";
        }
        if tr.fallback {
            how += ", no valid translation, so this is an ASK carrying the words";
        }
        (tr.runes, how)
    };
    let english: Vec<String> = explain_stream(g, &runes)
        .into_iter()
        .map(|e| format!("  {}", e.text))
        .collect();
    Some(format!(
        "code-runes reading of the user's message ({how}). It is a machine translation: \
         the user's own words above take precedence.\n{runes}\n{}",
        english.join("\n")
    ))
}

/// [`reading`] wrapped in Claude Code's `UserPromptSubmit` JSON.
pub fn respond(
    g: &Grammar,
    input: &str,
    command: Option<&str>,
    timeout: Duration,
) -> Option<String> {
    let context = reading(g, input, command, timeout)?;
    Some(
        json!({
            "hookSpecificOutput": {
                "hookEventName": "UserPromptSubmit",
                "additionalContext": context,
            }
        })
        .to_string(),
    )
}

/// The last question the assistant asked, from a Claude Code transcript
/// (JSON Lines): the last line ending in `?` of the last assistant text.
pub fn last_question(path: &str) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let start = text.len().saturating_sub(512 * 1024);
    let start = (start..text.len()).find(|&i| text.is_char_boundary(i))?;
    for line in text[start..].lines().rev() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if v.get("type").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        let Some(content) = v.pointer("/message/content").and_then(Value::as_array) else {
            continue;
        };
        let said: String = content
            .iter()
            .filter(|c| c.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|c| c.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n");
        if said.trim().is_empty() {
            continue;
        }
        return said
            .lines()
            .map(str::trim)
            .rev()
            .find(|l| l.ends_with('?'))
            .map(|q| q.chars().take(300).collect());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g() -> Grammar {
        Grammar::core_and_code()
    }

    fn input(prompt: &str, transcript: Option<&str>) -> String {
        json!({"hook_event_name": "UserPromptSubmit", "prompt": prompt, "transcript_path": transcript})
            .to_string()
    }

    fn context(out: &str) -> String {
        let v: Value = serde_json::from_str(out).unwrap();
        assert_eq!(v["hookSpecificOutput"]["hookEventName"], "UserPromptSubmit");
        v["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .to_string()
    }

    const OK: &str = "cat >/dev/null; echo '[DEF:symbol=parse_line:kind=fn]'";
    const T: Duration = Duration::from_secs(5);

    #[test]
    fn silent_without_a_command() {
        assert!(respond(&g(), &input("where is parse_line", None), None, T).is_none());
        assert!(respond(&g(), &input("where is parse_line", None), Some("  "), T).is_none());
    }

    #[test]
    fn silent_on_commands_empty_long_and_bad_input() {
        for p in ["/clear", "!ls", "   ", &"x".repeat(MAX_CHARS + 1)] {
            assert!(
                respond(&g(), &input(p, None), Some(OK), T).is_none(),
                "{p:.10}"
            );
        }
        assert!(respond(&g(), "not json", Some(OK), T).is_none());
        assert!(respond(&g(), "{}", Some(OK), T).is_none());
    }

    #[test]
    fn translates_and_explains() {
        let out = respond(
            &g(),
            &input("where is parse_line defined?", None),
            Some(OK),
            T,
        )
        .unwrap();
        let c = context(&out);
        assert!(c.contains("[DEF:symbol=parse_line:kind=fn]"), "{c}");
        assert!(
            c.contains("Find where the fn `parse_line` is defined."),
            "{c}"
        );
        assert!(c.contains("the user's own words above take precedence"));
    }

    #[test]
    fn runes_typed_by_the_user_skip_the_model() {
        // The command would fail; it must not be called.
        let out = respond(&g(), &input("[REFS:symbol=x]", None), Some("exit 1"), T).unwrap();
        let c = context(&out);
        assert!(
            c.contains("written as runes") && c.contains("[REFS:symbol=x]"),
            "{c}"
        );
        let glyph = respond(
            &g(),
            &input("[\u{1F517}:symbol=x]", None),
            Some("exit 1"),
            T,
        )
        .unwrap();
        assert!(context(&glyph).contains("[REFS:symbol=x]"));
    }

    #[test]
    fn short_reply_reads_the_last_question() {
        let dir = std::env::temp_dir().join(format!("cr-hook-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tr = dir.join("t.jsonl");
        std::fs::write(
            &tr,
            [
                json!({"type": "user", "message": {"content": "hi"}}).to_string(),
                json!({"type": "assistant", "message": {"content": [
                    {"type": "text", "text": "All checks pass.\n\nMerge PR #3?"}]}})
                .to_string(),
            ]
            .join("\n"),
        )
        .unwrap();
        // The fake model echoes an EXECUTE only when the question reached it.
        let cmd = "if grep -q 'answers the question: Merge PR #3?'; then echo '[EXECUTE:task=merge_pr_3:async=false]'; else echo nothing; fi";
        let out = respond(&g(), &input("yes", tr.to_str()), Some(cmd), T).unwrap();
        let c = context(&out);
        assert!(c.contains("[EXECUTE:task=merge_pr_3:async=false]"), "{c}");
        assert!(c.contains("read as the answer to \"Merge PR #3?\""), "{c}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn transcript(question: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "cr-hook-g-{}-{}",
            std::process::id(),
            question.len()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let tr = dir.join("t.jsonl");
        std::fs::write(
            &tr,
            json!({"type": "assistant", "message": {"content": [
                {"type": "text", "text": format!("All checks pass.\n\n{question}")}]}})
            .to_string(),
        )
        .unwrap();
        tr
    }

    #[test]
    fn stand_ins_expand() {
        let g = g();
        assert_eq!(expand(&g, ":+1:"), "\u{1F44D}");
        assert_eq!(expand(&g, "0x0001F44D"), "\u{1F44D}");
        assert_eq!(expand(&g, ":howdy:"), "\u{1F920}");
        assert_eq!(expand(&g, ":execute:"), "\u{26A1}\u{FE0F}");
        assert_eq!(expand(&g, "ship it :+1:\n"), "ship it \u{1F44D}\n");
        assert_eq!(expand(&g, "a:+1:b"), "a:+1:b");
    }

    #[test]
    fn gestures_are_recognised() {
        let g = g();
        assert_eq!(gesture(&g, "\u{1F44D}"), Some(Gesture::Yes));
        assert_eq!(gesture(&g, " \u{1F44D}\u{1F3FD} "), Some(Gesture::Yes)); // skin tone
        assert_eq!(gesture(&g, "\u{1F44E}"), Some(Gesture::No));
        assert_eq!(gesture(&g, "\u{1F920}"), Some(Gesture::Howdy));
        assert_eq!(gesture(&g, "\u{26A1}"), Some(Gesture::Intent("EXECUTE"))); // no VS16
        assert_eq!(
            gesture(&g, "\u{26A1}\u{FE0F}"),
            Some(Gesture::Intent("EXECUTE"))
        );
        assert_eq!(gesture(&g, "\u{1F44D} ok"), None);
        assert_eq!(gesture(&g, "yes"), None);
    }

    #[test]
    fn thumbs_up_typed_as_a_codepoint_answers_the_last_question() {
        // No translator command: gestures need no model.
        let tr = transcript("Merge PR #54?");
        let c = reading(&g(), &input("0x0001F44D", tr.to_str()), None, T).unwrap();
        assert!(c.contains("typed as `0x0001F44D`"), "{c}");
        assert!(c.contains("yes, the answer to \"Merge PR #54?\""), "{c}");
        assert!(
            c.contains("[EXECUTE:task=Merge PR #54?:async=false]"),
            "{c}"
        );
        let out = respond(&g(), &input(":+1:", tr.to_str()), None, T).unwrap();
        assert!(context(&out).contains("[EXECUTE:task=Merge PR #54?"));
    }

    #[test]
    fn thumbs_down_and_howdy() {
        let tr = transcript("Open the PR?");
        let c = reading(&g(), &input("\u{1F44E}", tr.to_str()), None, T).unwrap();
        assert!(c.contains("no, the answer to \"Open the PR?\""), "{c}");
        assert!(!c.contains("[EXECUTE"), "{c}");
        let c = reading(&g(), &input(":howdy:", None), None, T).unwrap();
        assert!(
            c.contains("[ASK:question=status]") && c.contains("how you are doing"),
            "{c}"
        );
    }

    #[test]
    fn lone_intent_glyph_applies_to_the_question() {
        let tr = transcript("Which branches are stale?");
        let c = reading(&g(), &input(":summarize:", tr.to_str()), None, T).unwrap();
        assert!(
            c.contains("[SUMMARIZE:input0=Which branches are stale?]"),
            "{c}"
        );
        // A code-pack glyph cannot take a sentence: words only, no rune.
        let c = reading(&g(), &input(":grep:", tr.to_str()), None, T).unwrap();
        assert!(c.contains("GREP") && !c.contains("[GREP"), "{c}");
        // No question: still read, no rune.
        let c = reading(&g(), &input("\u{1F44D}", None), None, T).unwrap();
        assert!(c.contains("no question found"), "{c}");
    }

    #[test]
    fn typed_runes_need_no_command() {
        let c = reading(&g(), &input("[REFS:symbol=x]", None), None, T).unwrap();
        assert!(
            c.contains("written as runes") && c.contains("[REFS:symbol=x]"),
            "{c}"
        );
        // English still needs a command.
        assert!(reading(&g(), &input("where is x used", None), None, T).is_none());
    }

    #[test]
    fn fallback_is_reported() {
        let out = respond(
            &g(),
            &input("do the thing", None),
            Some("cat >/dev/null; echo nope"),
            T,
        )
        .unwrap();
        let c = context(&out);
        assert!(
            c.contains("[ASK:question=do the thing]") && c.contains("no valid translation"),
            "{c}"
        );
    }
}

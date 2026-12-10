//! The Claude Code `UserPromptSubmit` hook: each message the user sends is
//! translated into runes and added to the model's context next to it.
//!
//! Opt-in: nothing happens unless `CODE_RUNES_TRANSLATOR` names a command
//! (see [`crate::translate`]). The hook never blocks a message: on any
//! problem it prints nothing and exits 0, and the message goes through
//! unchanged.
//!
//! Environment:
//! - `CODE_RUNES_TRANSLATOR`: the model command, e.g. `claude -p --model haiku`.
//! - `CODE_RUNES_TRANSLATOR_TIMEOUT`: seconds per model call (default 12;
//!   two calls must fit in the hook's own 30 s limit).

use std::time::Duration;

use rune_grammar::{explain_stream, Grammar};
use serde_json::{json, Value};

use crate::translate::{check, Translator};

/// Messages longer than this are not translated.
pub const MAX_CHARS: usize = 4000;
/// A message this short may be a reply to the last question asked.
pub const SHORT_CHARS: usize = 60;

/// What the hook should print for one hook input, or `None` to stay silent.
/// `command` is the translator command (from the environment in the CLI).
pub fn respond(
    g: &Grammar,
    input: &str,
    command: Option<&str>,
    timeout: Duration,
) -> Option<String> {
    let command = command.map(str::trim).filter(|c| !c.is_empty())?;
    let v: Value = serde_json::from_str(input).ok()?;
    let prompt = v.get("prompt")?.as_str()?.trim();
    if prompt.is_empty()
        || prompt.starts_with('/')
        || prompt.starts_with('!')
        || prompt.chars().count() > MAX_CHARS
    {
        return None;
    }
    // Already runes (or glyph form): explain them, no model call.
    let ascii = rune_grammar::from_glyphs(g, prompt);
    let (runes, how) = if check(g, &ascii).is_ok() {
        (ascii, "written as runes".to_string())
    } else {
        let context = if prompt.chars().count() <= SHORT_CHARS {
            v.get("transcript_path")
                .and_then(Value::as_str)
                .and_then(last_question)
        } else {
            None
        };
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
    let context = format!(
        "code-runes reading of the user's message ({how}). It is a machine translation: \
         the user's own words above take precedence.\n{runes}\n{}",
        english.join("\n")
    );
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

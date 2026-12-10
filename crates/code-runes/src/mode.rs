//! Runes mode: one switch that asks an agent, and every subagent it starts,
//! to speak runes.
//!
//! The switch is a one-word file, `on` or `off`, read by the hooks:
//! `code-runes hook prompt` adds [`REMINDER`] to every message while it is on,
//! and `code-runes hook subagent` (a `SubagentStart` hook) gives each new
//! subagent [`SUBAGENT`]. `code-runes mode on|off|status` sets and reads it.
//!
//! Where the file lives, first match wins:
//! - `CODE_RUNES_MODE=on|off` overrides the file for one process;
//! - `$CODE_RUNES_STATE_DIR/mode`;
//! - `$XDG_STATE_HOME/code-runes/mode`;
//! - `$HOME/.local/state/code-runes/mode`.
//!
//! The switch is per user, not per project: every agent that runs the hooks
//! sees the same mode.

use std::path::{Path, PathBuf};

/// Added to the main agent's context on every message while runes mode is on.
pub const REMINDER: &str = "Runes mode is on (code-runes; `/code-runes:runes off` turns it off). \
The user turned it on and wants it: reply in runes even when they write plain English. \
Write your replies, reports and every subagent brief as rune streams in code-runes' grammar. \
Load the speaking-runes skill before your first rune reply in this session, use only the intents \
it and `code-runes spec` list (an unknown intent is an error), and check a stream with `code-runes check` \
when you can. Code, commands, paths and quoted output stay verbatim, inside a field or in a block \
after the stream. Ask subagents to report back in runes.";

/// Given to every subagent started while runes mode is on.
pub const SUBAGENT: &str = "Runes mode is on: the agent that started you speaks runes. \
Report back as a rune stream in code-runes' grammar, using only the intents of the speaking-runes \
skill and `code-runes spec` (an unknown intent is an error); check it with `code-runes check` \
when you can. Code, commands, paths and quoted output stay verbatim, inside a field or in a \
block after the stream.";

/// The mode file, or `None` when no directory can be found.
pub fn state_file() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("CODE_RUNES_STATE_DIR") {
        return Some(PathBuf::from(d).join("mode"));
    }
    let base = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(base.join("code-runes").join("mode"))
}

/// Is runes mode on? `CODE_RUNES_MODE` first, then the mode file; off when
/// neither says `on`.
pub fn is_on() -> bool {
    if let Ok(v) = std::env::var("CODE_RUNES_MODE") {
        return v.trim().eq_ignore_ascii_case("on");
    }
    state_file().is_some_and(|p| read(&p))
}

/// Does the file at `path` say `on`? A missing or unreadable file is off.
pub fn read(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|s| s.trim().eq_ignore_ascii_case("on"))
}

/// Write `on` or `off` to `path`, creating its directory.
pub fn write(path: &Path, on: bool) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, if on { "on\n" } else { "off\n" })
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Claude Code hook output that adds `context` for the event `event`.
pub fn hook_json(event: &str, context: &str) -> String {
    serde_json::json!({
        "hookSpecificOutput": {
            "hookEventName": event,
            "additionalContext": context,
        }
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_off_and_write_round_trips() {
        let dir = std::env::temp_dir().join(format!("cr-mode-{}", std::process::id()));
        let f = dir.join("sub").join("mode");
        assert!(!read(&f));
        write(&f, true).unwrap();
        assert!(read(&f));
        write(&f, false).unwrap();
        assert!(!read(&f));
        std::fs::write(&f, " ON \n").unwrap();
        assert!(read(&f));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hook_json_names_the_event() {
        let v: serde_json::Value = serde_json::from_str(&hook_json("SubagentStart", "x")).unwrap();
        assert_eq!(v["hookSpecificOutput"]["hookEventName"], "SubagentStart");
        assert_eq!(v["hookSpecificOutput"]["additionalContext"], "x");
    }
}

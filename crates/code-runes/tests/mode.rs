//! Runes mode end to end: `code-runes mode` sets the switch, and the hooks
//! read it. Each test uses its own state directory.

use std::io::Write;
use std::process::{Command, Stdio};

fn state_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("cr-mode-it-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn run(dir: &std::path::Path, args: &[&str], stdin: &str) -> (bool, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_code-runes"))
        .args(args)
        .env("CODE_RUNES_STATE_DIR", dir)
        .env_remove("CODE_RUNES_MODE")
        .env_remove("CODE_RUNES_HOOK")
        .env_remove("CODE_RUNES_TRANSLATOR")
        .env_remove("CODE_RUNES_PACKS")
        .env_remove("CODE_RUNES_AGREEMENT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (out.status.success(), String::from_utf8(out.stdout).unwrap())
}

const SUBAGENT_IN: &str =
    r#"{"hook_event_name":"SubagentStart","session_id":"s","agent_type":"general-purpose"}"#;
const PROMPT_IN: &str =
    r#"{"hook_event_name":"UserPromptSubmit","session_id":"s","prompt":"how is the build?"}"#;

#[test]
fn mode_defaults_off_and_toggles() {
    let d = state_dir("toggle");
    let (ok, out) = run(&d, &["mode"], "");
    assert!(ok && out.starts_with("runes mode: off"), "{out}");
    let (ok, out) = run(&d, &["mode", "on"], "");
    assert!(ok && out.starts_with("runes mode: on"), "{out}");
    let (ok, out) = run(&d, &["mode", "status"], "");
    assert!(ok && out.starts_with("runes mode: on"), "{out}");
    let (ok, out) = run(&d, &["mode", "off"], "");
    assert!(ok && out.starts_with("runes mode: off"), "{out}");
    let (ok, _) = run(&d, &["mode", "loud"], "");
    assert!(!ok);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn hooks_speak_only_in_runes_mode() {
    let d = state_dir("hooks");
    // Off: the subagent hook says nothing; the prompt hook passes plain English through.
    assert_eq!(run(&d, &["hook", "subagent"], SUBAGENT_IN).1, "");
    assert_eq!(run(&d, &["hook", "prompt"], PROMPT_IN).1, "");

    run(&d, &["mode", "on"], "");
    let (ok, out) = run(&d, &["hook", "subagent"], SUBAGENT_IN);
    assert!(ok);
    let v: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(v["hookSpecificOutput"]["hookEventName"], "SubagentStart");
    assert!(v["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap()
        .starts_with("Runes mode is on"));

    let (ok, out) = run(&d, &["hook", "prompt"], PROMPT_IN);
    assert!(ok);
    let v: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(v["hookSpecificOutput"]["hookEventName"], "UserPromptSubmit");
    assert!(v["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap()
        .contains("/code-runes:runes off"));

    // --plain (for agents that take plain hook text, like bro) gets the reminder as text.
    let (_, out) = run(&d, &["hook", "prompt", "--plain"], PROMPT_IN);
    assert!(out.starts_with("Runes mode is on"), "{out}");

    // A rune message still gets its reading after the reminder.
    let rune = r#"{"hook_event_name":"UserPromptSubmit","prompt":"[SEARCH:target=build_status]"}"#;
    let (_, out) = run(&d, &["hook", "prompt", "--plain"], rune);
    assert!(
        out.starts_with("Runes mode is on") && out.contains("SEARCH"),
        "{out}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn hook_off_switch_silences_runes_mode_too() {
    let d = state_dir("hookoff");
    run(&d, &["mode", "on"], "");
    let out = Command::new(env!("CARGO_BIN_EXE_code-runes"))
        .args(["hook", "subagent"])
        .env("CODE_RUNES_STATE_DIR", &d)
        .env("CODE_RUNES_HOOK", "off")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success() && out.stdout.is_empty());
    let _ = std::fs::remove_dir_all(&d);
}

//! A minimal MCP server over stdio (newline-delimited JSON-RPC 2.0).
//!
//! Tools:
//! - `runes_batch`: run a stream of code runes; read-only ones execute.
//! - `runes_check`: validate and lint a stream, return canonical forms.
//! - `runes_spec`: the grammar as JSON.
//! - `runes_from_order`: convert a CAISON order's `runes` array to a stream.

use std::io::{BufRead, Write};

use rune_grammar::{economy, lint, over_budget, parse_stream, Budget, Grammar};
use serde_json::{json, Value};

use crate::caison_io::order_to_ops;
use crate::exec::{render, run_stream, Config};

const BATCH_DESC: &str = "Run several read-only code lookups in ONE call. Input is a rune stream: one ASCII op per line, \
`[INTENT:key=value:...]`. Read-only intents (executed): \
READ span0..span11=path or path#START-END (1-based lines); \
GREP pattern=REGEX [glob=*.rs] [scope=dir] [max=N]; \
DEF symbol=NAME [kind=fn|struct|enum|trait|type|const|static|mod|macro|class|def|function|interface] [scope=dir]; \
REFS symbol=NAME [scope=dir] [max=N]; \
LIST [scope=dir] [glob=GLOB] [depth=N] [max=N]; \
OUTLINE path0..path11=FILE. \
Values are tokens: no spaces and no : = [ ]; percent-escape them (%20 space, %3A colon, %3D equals, %5B/%5D brackets, %25 percent). \
Paths are relative to the working root. EDIT and TEST runes are never executed: make edits and run tests with your own tools. \
Example: [READ:span0=src/lib.rs#1-40:span1=Cargo.toml]\\n[DEF:symbol=parse_line:kind=fn]\\n[GREP:pattern=TODO:glob=*.rs:max=20]";

const CHECK_DESC: &str = "Validate a rune stream (core intents and the code pack) without running it. \
Returns, per line, ok or the parse error, lint findings (field order, required fields, list indices, value kinds) \
and the canonical ASCII form. Economy notes (a free-text value over 60 characters, a repeated rune, a stream over \
8 runes) follow as `note:` lines and do not fail the check. With max_runes, a longer stream fails.";

const SPEC_DESC: &str =
    "Return the rune grammar as JSON: every intent, its fields in canonical order, \
fixed keys and list stems, value rules and the 12-param cap.";

const ORDER_DESC: &str = "Convert a CAISON document with a `runes` array (entries like {op: \"PLAN\", goal: \"x\", steps: [\"a\"]}) \
into a canonical ASCII rune stream. Fields outside the grammar are reported as dropped.";

fn tools() -> Value {
    let stream_schema = json!({
        "type": "object",
        "properties": {"stream": {"type": "string", "description": "Rune stream, one op per line"}},
        "required": ["stream"]
    });
    json!([
        {"name": "runes_batch", "description": BATCH_DESC, "inputSchema": stream_schema,
         "annotations": {"readOnlyHint": true, "openWorldHint": false}},
        {"name": "runes_check", "description": CHECK_DESC, "inputSchema": {
            "type": "object",
            "properties": {
                "stream": {"type": "string", "description": "Rune stream, one op per line"},
                "max_runes": {"type": "integer", "minimum": 1, "description": "Optional budget: fail if the stream has more runes"}
            },
            "required": ["stream"]},
         "annotations": {"readOnlyHint": true, "openWorldHint": false}},
        {"name": "runes_spec", "description": SPEC_DESC,
         "inputSchema": {"type": "object", "properties": {}},
         "annotations": {"readOnlyHint": true, "openWorldHint": false}},
        {"name": "runes_from_order", "description": ORDER_DESC,
         "inputSchema": {"type": "object",
            "properties": {"caison": {"type": "string", "description": "CAISON document text"}},
            "required": ["caison"]},
         "annotations": {"readOnlyHint": true, "openWorldHint": false}}
    ])
}

/// Validate and lint a stream; one report line per rune line.
pub fn check_stream(text: &str) -> (String, bool) {
    check_stream_budget(text, Budget::default())
}

/// [`check_stream`] with a budget: economy notes are added after the
/// per-line results, and a stream over `budget.max_runes` fails.
pub fn check_stream_budget(text: &str, budget: Budget) -> (String, bool) {
    let g = Grammar::core_and_code();
    let mut out = String::new();
    let mut all_ok = true;
    let mut ops = Vec::new();
    for (line, r) in parse_stream(&g, text) {
        match r {
            Err(e) => {
                all_ok = false;
                out.push_str(&format!("{line}: error: {e}\n"));
            }
            Ok(op) => {
                ops.push(op.clone());
                let l = lint(&g, &op);
                if l.is_empty() {
                    out.push_str(&format!("{line}: ok {}\n", op.to_compact()));
                } else {
                    all_ok = false;
                    let msgs: Vec<String> = l
                        .iter()
                        .map(|l| format!("{}: {}", l.key.as_deref().unwrap_or("-"), l.message))
                        .collect();
                    out.push_str(&format!(
                        "{line}: lint {} -- {}\n",
                        op.to_compact(),
                        msgs.join("; ")
                    ));
                }
            }
        }
    }
    for n in economy(&g, &ops, budget) {
        match n.rune {
            Some(i) => out.push_str(&format!("note: rune {i}: {}\n", n.message)),
            None => out.push_str(&format!("note: stream: {}\n", n.message)),
        }
    }
    if over_budget(&ops, budget) {
        all_ok = false;
    }
    (out, all_ok)
}

/// Convert an order to stream text plus notes.
pub fn order_text(caison: &str) -> Result<(String, String), String> {
    let conv = order_to_ops(caison)?;
    let mut stream = Vec::new();
    let mut notes = Vec::new();
    for c in conv {
        match c.op {
            Ok(op) => stream.push(op.to_compact()),
            Err(e) => notes.push(format!("rune {}: {e}", c.index)),
        }
        if !c.dropped.is_empty() {
            notes.push(format!(
                "rune {}: dropped {}",
                c.index,
                c.dropped.join(", ")
            ));
        }
    }
    Ok((stream.join("\n"), notes.join("\n")))
}

fn text_result(text: String, is_error: bool) -> Value {
    json!({"content": [{"type": "text", "text": text}], "isError": is_error})
}

fn call_tool(cfg: &Config, params: &Value) -> Value {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let args = params.get("arguments").cloned().unwrap_or(json!({}));
    let arg = |k: &str| {
        args.get(k)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    match name {
        "runes_batch" => text_result(render(&run_stream(cfg, &arg("stream"))), false),
        "runes_check" => {
            let budget = Budget {
                max_runes: args
                    .get("max_runes")
                    .and_then(Value::as_u64)
                    .map(|n| n as usize),
            };
            let (out, ok) = check_stream_budget(&arg("stream"), budget);
            text_result(out, !ok)
        }
        "runes_spec" => text_result(Grammar::core_and_code().to_json().to_string(), false),
        "runes_from_order" => match order_text(&arg("caison")) {
            Ok((stream, notes)) if notes.is_empty() => text_result(stream, false),
            Ok((stream, notes)) => text_result(format!("{stream}\n\nnotes:\n{notes}"), false),
            Err(e) => text_result(e, true),
        },
        other => text_result(format!("unknown tool {other}"), true),
    }
}

/// Handle one JSON-RPC message. Returns the response, or None for a
/// notification.
pub fn handle(cfg: &Config, msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned()?;
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    let result = match method {
        "initialize" => {
            let version = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("2025-06-18");
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "code-runes", "version": env!("CARGO_PKG_VERSION")},
                "instructions": "Batch read-only code lookups as rune streams: one runes_batch call can read many spans, find definitions and grep. Write runes in ASCII; no emoji needed."
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools()}),
        "tools/call" => call_tool(cfg, &params),
        _ => {
            return Some(json!({"jsonrpc": "2.0", "id": id,
                "error": {"code": -32601, "message": format!("method not found: {method}")}}))
        }
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

/// Serve on stdin/stdout until EOF.
pub fn serve(cfg: &Config) -> std::io::Result<()> {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(cfg, &msg),
            Err(e) => Some(json!({"jsonrpc": "2.0", "id": null,
                "error": {"code": -32700, "message": format!("parse error: {e}")}})),
        };
        if let Some(r) = reply {
            writeln!(stdout, "{r}")?;
            stdout.flush()?;
        }
    }
    Ok(())
}

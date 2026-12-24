//! A minimal MCP server: JSON-RPC 2.0 over stdio (newline-delimited), or
//! over HTTP with [`crate::http`].
//!
//! Tools:
//! - `runes_batch`: run a stream of code runes; read-only ones execute.
//!   Only in the local profile, which has a working root.
//! - `runes_check`: validate and lint a stream, return canonical forms.
//! - `runes_explain`: one plain-English sentence per rune.
//! - `runes_glyphs`: write a stream in glyph form, or read glyphs back.
//! - `runes_guide`: how to write runes, and the packs and intents loaded.
//! - `runes_spec`: the grammar as JSON.
//! - `runes_from_order`: convert a CAISON order's `runes` array to a stream.
//!
//! The hosted profile ([`Profile::hosted`]) has every tool but
//! `runes_batch`: it reads no files and runs nothing, so it can be served
//! to a remote client such as a chat app's custom connector.

use std::io::{BufRead, Write};

use rune_grammar::{
    economy, explain_stream, from_glyphs, glyph_line, lint, over_budget, parse_stream, to_glyphs,
    Budget, Field, Grammar, Role,
};
use serde_json::{json, Value};

use crate::caison_io::order_to_ops;
use crate::exec::{render, run_stream_within, Config};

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

const EXPLAIN_DESC: &str =
    "Explain a rune stream in plain English, one sentence per rune, for a person to read. \
Accepts the ASCII form or the glyph form. A line that is not a rune is reported with the reason.";

const GLYPHS_DESC: &str = "Convert a rune stream between its ASCII form and its glyph form. \
to=glyphs (default) writes each rune with its intent's glyph in place of its name; to=line writes one glyph per rune \
on one line, a short picture of the stream; to=ascii reads the glyph form back into the canonical ASCII stream.";

const GUIDE_DESC: &str = "How to write runes: the wire format, the value rules, which packs are loaded and their intents. \
With pack=NAME, every intent of that pack with its fields in canonical order and what it means. \
Read this before writing runes for a field you have not used yet.";

const SPEC_DESC: &str =
    "Return the rune grammar as JSON: every intent, its fields in canonical order, \
fixed keys and list stems, value rules and the 12-param cap.";

const ORDER_DESC: &str = "Convert a CAISON document with a `runes` array (entries like {op: \"PLAN\", goal: \"x\", steps: [\"a\"]}) \
into a canonical ASCII rune stream. Fields outside the grammar are reported as dropped.";

/// What a server offers. The local profile has a working root and serves
/// `runes_batch`, which reads files under it; the hosted profile reads no
/// files and runs nothing.
#[derive(Debug, Clone)]
pub struct Profile {
    files: Option<Config>,
}

impl Profile {
    /// Every tool, file lookups under `cfg.root` included.
    pub fn local(cfg: Config) -> Self {
        Profile { files: Some(cfg) }
    }

    /// Every tool but `runes_batch`: nothing reads a file or runs a
    /// process, so it is safe to serve to a remote client.
    pub fn hosted() -> Self {
        Profile { files: None }
    }

    /// Whether `runes_batch` is offered.
    pub fn reads_files(&self) -> bool {
        self.files.is_some()
    }
}

const LOCAL_INSTRUCTIONS: &str = "Batch read-only code lookups as rune streams: one runes_batch call can read many spans, find definitions and grep. Write runes in ASCII; no emoji needed.";

const HOSTED_INSTRUCTIONS: &str = "Runes are a compact, checked language for intents: one line per intent, \
[INTENT:key=value:key=value]. Use these tools to write runes that check clean (runes_check), to explain a stream \
in plain English for a person (runes_explain), to move between ASCII and glyph form (runes_glyphs), and to learn the \
intents of a field (runes_guide). Nothing here reads files, sends anything or acts: runes with the write role \
(REMIND, MEET, DRAFT, BOOK and the like) only name the work, which you do with your own tools after the usual checks.";

fn tools(profile: &Profile) -> Value {
    let stream_schema = json!({
        "type": "object",
        "properties": {"stream": {"type": "string", "description": "Rune stream, one op per line"}},
        "required": ["stream"]
    });
    let ro = json!({"readOnlyHint": true, "openWorldHint": false});
    let mut list = Vec::new();
    if profile.reads_files() {
        list.push(
            json!({"name": "runes_batch", "description": BATCH_DESC, "inputSchema": stream_schema,
         "annotations": ro}),
        );
    }
    let rest = json!([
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
         "annotations": {"readOnlyHint": true, "openWorldHint": false}},
        {"name": "runes_explain", "description": EXPLAIN_DESC, "inputSchema": stream_schema,
         "annotations": ro},
        {"name": "runes_glyphs", "description": GLYPHS_DESC, "inputSchema": {
            "type": "object",
            "properties": {
                "stream": {"type": "string", "description": "Rune stream, one op per line, ASCII or glyph form"},
                "to": {"type": "string", "enum": ["glyphs", "line", "ascii"], "description": "Which form to write (default glyphs)"}
            },
            "required": ["stream"]},
         "annotations": ro},
        {"name": "runes_guide", "description": GUIDE_DESC, "inputSchema": {
            "type": "object",
            "properties": {
                "pack": {"type": "string", "description": "A loaded pack's name, for its intents in full"}
            }},
         "annotations": ro}
    ]);
    list.extend(rest.as_array().cloned().unwrap_or_default());
    Value::Array(list)
}

/// The text form of the grammar: one line per intent, pack, name, role,
/// fields in canonical order (`[x]` optional, `x0..` a list) and its doc.
pub fn spec_text(g: &Grammar) -> String {
    let mut out = String::new();
    for (pack, i) in g.intents() {
        out.push_str(&format!(
            "{:<5} {:<10} {:<9?} {}  -- {}\n",
            pack.name,
            i.name,
            i.role,
            fields_text(i.fields),
            i.doc
        ));
    }
    out
}

fn fields_text(fields: &[Field]) -> String {
    fields
        .iter()
        .map(|f| match f {
            Field::One {
                name,
                required: true,
                ..
            } => name.to_string(),
            Field::One { name, .. } => format!("[{name}]"),
            Field::List { stem, .. } => format!("{stem}0.."),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

const GUIDE_HEAD: &str = "Runes: one intent per line, [INTENT:key=value:key=value]. A stream is rune lines joined by newlines.
- Keys come in the intent's canonical order. A list is written stem0=..:stem1=.. from 0, with no gaps.
- At most 12 key=value pairs per rune. Values may not contain : [ or ].
- Core and domain packs take text values (spaces allowed). The code pack takes tokens: no spaces, percent-escape (%20 space, %3A colon).
- Typed values: date YYYY-MM-DD, time HHMM (24-hour, no colon), money like USD129.50, codes in capitals.
- read runes look something up, write and shell runes only name work (never run from a rune), message runes are results or reports, cognitive runes are reasoning steps.
- Say the least that carries the meaning: one rune per intent, short values. Check a stream with runes_check before you rely on it, and explain it with runes_explain when a person reads it.
";

/// The guide: the wire rules and the packs loaded, or one pack in full.
pub fn guide_text(g: &Grammar, pack: Option<&str>) -> Result<String, String> {
    match pack.map(str::trim).filter(|p| !p.is_empty()) {
        None => {
            let mut out = String::from(GUIDE_HEAD);
            out.push_str("\nPacks loaded (runes_guide with pack=NAME for one in full):\n");
            for p in g.packs() {
                let names: Vec<&str> = p.intents.iter().map(|i| i.name).collect();
                out.push_str(&format!("- {}: {}\n", p.name, names.join(" ")));
            }
            Ok(out)
        }
        Some(name) => {
            let p = g.packs().iter().find(|p| p.name == name).ok_or_else(|| {
                let names: Vec<&str> = g.packs().iter().map(|p| p.name).collect();
                format!("no pack {name:?} is loaded; loaded: {}", names.join(", "))
            })?;
            let mut out = format!("Pack {}:\n", p.name);
            for i in p.intents {
                let role = match i.role {
                    Role::Write | Role::Shell => format!("{:?}, never run from a rune", i.role),
                    r => format!("{r:?}"),
                };
                out.push_str(&format!(
                    "- {}{} ({}): {} -- {}\n",
                    i.name,
                    i.glyph.map(|g| format!(" {g}")).unwrap_or_default(),
                    role.to_lowercase(),
                    fields_text(i.fields),
                    i.doc
                ));
            }
            Ok(out)
        }
    }
}

/// A stream in glyph form (`to` = `glyphs`), as one glyph line (`line`),
/// or read back from glyph form into ASCII (`ascii`).
pub fn glyphs_text(g: &Grammar, text: &str, to: &str) -> Result<String, String> {
    let ascii = from_glyphs(g, text);
    let ops: Vec<_> = parse_stream(g, &ascii)
        .into_iter()
        .map(|(n, r)| r.map_err(|e| format!("line {n}: {e}")))
        .collect::<Result<_, _>>()?;
    Ok(match to {
        "" | "glyphs" => ops
            .iter()
            .map(|op| to_glyphs(g, op).unwrap_or_else(|| op.to_compact()))
            .collect::<Vec<_>>()
            .join("\n"),
        "line" => glyph_line(g, &ops),
        "ascii" => ops
            .iter()
            .map(|op| op.to_compact())
            .collect::<Vec<_>>()
            .join("\n"),
        other => return Err(format!("to must be glyphs, line or ascii, not {other:?}")),
    })
}

/// Validate and lint a stream; one report line per rune line.
pub fn check_stream(text: &str) -> (String, bool) {
    check_stream_budget(text, Budget::default())
}

/// [`check_stream`] with a budget: economy notes are added after the
/// per-line results, and a stream over `budget.max_runes` fails.
pub fn check_stream_budget(text: &str, budget: Budget) -> (String, bool) {
    let g = crate::packs::grammar();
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

/// The most runes (non-blank lines) a tool takes in one call.
pub const MAX_RUNES: usize = 1000;

/// The largest string argument a tool takes, in bytes. With [`MAX_RUNES`] it
/// bounds a reply before any of it is built.
pub const MAX_ARGUMENT: usize = 64 << 10;

/// The size past which `runes_batch` stops running runes: files make its
/// replies larger than its input.
const MAX_BATCH_OUTPUT: usize = 4 << 20;

fn too_many_runes(stream: &str) -> bool {
    stream
        .lines()
        .filter(|l| !l.trim().is_empty())
        .nth(MAX_RUNES)
        .is_some()
}

fn runes_refused() -> Value {
    text_result(format!("at most {MAX_RUNES} runes per call"), true)
}

/// The largest CAISON order, in bytes, that `runes_from_order` takes. The
/// parser's time grows with the square of a run of spaces.
pub const MAX_ORDER: usize = 32 << 10;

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

fn call_tool(profile: &Profile, params: &Value) -> Value {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    // Borrowed, not cloned: an argument can be large.
    let args = params.get("arguments").unwrap_or(&Value::Null);
    let arg = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("");
    // `caison` has its own, smaller cap.
    let long = args.as_object().is_some_and(|a| {
        a.iter()
            .any(|(k, v)| k != "caison" && v.as_str().is_some_and(|s| s.len() > MAX_ARGUMENT))
    });
    if long {
        return text_result(format!("at most {MAX_ARGUMENT} bytes per argument"), true);
    }
    if too_many_runes(arg("stream")) {
        return runes_refused();
    }
    match name {
        "runes_batch" => match &profile.files {
            Some(cfg) => match run_stream_within(cfg, arg("stream"), MAX_BATCH_OUTPUT) {
                Some(results) => text_result(render(&results), false),
                None => text_result(
                    format!("output over {MAX_BATCH_OUTPUT} bytes: send fewer runes at once"),
                    true,
                ),
            },
            None => text_result(
                "runes_batch is not offered here: this server reads no files".into(),
                true,
            ),
        },
        "runes_explain" => {
            let g = crate::packs::grammar();
            let text = crate::packs::expand_patterns(arg("stream"));
            if too_many_runes(&text) {
                return runes_refused();
            }
            let text = from_glyphs(&g, &text);
            let lines = explain_stream(&g, &text);
            let out: Vec<String> = lines
                .iter()
                .map(|l| {
                    if l.ok {
                        l.text.clone()
                    } else {
                        format!("line {}: {}", l.line, l.text)
                    }
                })
                .collect();
            let ok = !lines.is_empty() && lines.iter().all(|l| l.ok);
            if lines.is_empty() {
                text_result("no runes in the stream".into(), true)
            } else {
                text_result(out.join("\n"), !ok)
            }
        }
        "runes_glyphs" => {
            let g = crate::packs::grammar();
            let text = crate::packs::expand_patterns(arg("stream"));
            if too_many_runes(&text) {
                return runes_refused();
            }
            match glyphs_text(&g, &text, arg("to")) {
                Ok(t) => text_result(t, false),
                Err(e) => text_result(e, true),
            }
        }
        "runes_guide" => {
            let g = crate::packs::grammar();
            let pack = args.get("pack").and_then(Value::as_str);
            match guide_text(&g, pack) {
                Ok(t) => text_result(t, false),
                Err(e) => text_result(e, true),
            }
        }
        "runes_check" => {
            let budget = Budget {
                max_runes: args
                    .get("max_runes")
                    .and_then(Value::as_u64)
                    .map(|n| n as usize),
            };
            let g = crate::packs::grammar();
            let text = crate::packs::expand_patterns(arg("stream"));
            if too_many_runes(&text) {
                return runes_refused();
            }
            let text = from_glyphs(&g, &text);
            let (out, ok) = check_stream_budget(&text, budget);
            text_result(out, !ok)
        }
        "runes_spec" => text_result(crate::packs::grammar().to_json().to_string(), false),
        "runes_from_order" if arg("caison").len() > MAX_ORDER => {
            text_result(format!("order over {MAX_ORDER} bytes"), true)
        }
        "runes_from_order" => match order_text(arg("caison")) {
            Ok((stream, notes)) if notes.is_empty() => text_result(stream, false),
            Ok((stream, notes)) => text_result(format!("{stream}\n\nnotes:\n{notes}"), false),
            Err(e) => text_result(e, true),
        },
        other => text_result(format!("unknown tool {other}"), true),
    }
}

/// Handle one JSON-RPC message with every tool, file lookups under
/// `cfg.root` included. Returns the response, or None for a notification.
pub fn handle(cfg: &Config, msg: &Value) -> Option<Value> {
    handle_with(&Profile::local(cfg.clone()), msg)
}

/// Handle one JSON-RPC message with the tools of `profile`. Returns the
/// response, or None for a notification.
pub fn handle_with(profile: &Profile, msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned()?;
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").unwrap_or(&Value::Null);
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
                "instructions": if profile.reads_files() { LOCAL_INSTRUCTIONS } else { HOSTED_INSTRUCTIONS }
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools(profile)}),
        "tools/call" => call_tool(profile, params),
        _ => {
            return Some(json!({"jsonrpc": "2.0", "id": id,
                "error": {"code": -32601, "message": format!("method not found: {method}")}}))
        }
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

/// Serve on stdin/stdout until EOF.
pub fn serve(cfg: &Config) -> std::io::Result<()> {
    serve_with(&Profile::local(cfg.clone()))
}

/// Serve the tools of `profile` on stdin/stdout until EOF.
pub fn serve_with(profile: &Profile) -> std::io::Result<()> {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle_with(profile, &msg),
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

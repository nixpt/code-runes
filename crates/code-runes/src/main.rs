use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use code_runes::caison_io::apply_config;
use code_runes::mcp::{check_stream_budget, order_text, serve, spec_text, Profile};
use code_runes::{render, run_stream, Config, Status};
use rune_grammar::{
    chain_confidence, explain, explain_stream, from_glyphs, glyph_line, parse_stream, to_glyphs,
    Envelope,
};

const USAGE: &str = "code-runes: rune streams for coding agents

usage:
  code-runes run [--root DIR] [--config FILE] [STREAM|-]   run read-only runes, print results
  code-runes check [--max-runes N] [STREAM|-]              validate + lint + economy notes, canonical forms
  code-runes spec [--json]                                 print the grammar
  code-runes order FILE                                    CAISON order -> rune stream
  code-runes glyphs [--full] [STREAM|-]                    glyph line; --full: the whole stream in glyph form
  code-runes unglyph [STREAM|-]                            glyph form -> ASCII compact stream
  code-runes explain [--json] [STREAM|-]                   runes -> plain English, one sentence per rune
  code-runes envelope [FILE|-]                             check JSON Lines envelopes, say who sent what
  code-runes translate [--context Q] [--json] [TEXT|-]     English -> runes via $CODE_RUNES_TRANSLATOR
  code-runes hook prompt [--plain]                         UserPromptSubmit hook: runes, glyphs, gestures; English via a model
  code-runes hook subagent                                 SubagentStart hook: tells subagents to speak runes in runes mode
  code-runes mode [on|off|status]                          runes mode: agents and their subagents speak runes
  code-runes mcp [--root DIR] [--config FILE]              MCP server on stdio
  code-runes mcp --http ADDR [--files]                     MCP server over HTTP (/mcp); hosted tools only, no
                                                           file reads, unless --files (loopback ADDR only).
                                                           CODE_RUNES_HTTP_TOKEN=T requires a token: send
                                                           Authorization: Bearer T, or use the URL /mcp/T
  code-runes packs check [FILE...]                         can these packs load together? every clash, with free glyphs
                                                           (with --agreement: that agreement, plus FILEs)

STREAM is rune text, one op per line; '-' or nothing reads stdin. run, check,
explain and glyphs also accept the glyph form ([🔍️:target=x] for [SEARCH:target=x]).
The config file is CAISON; without --config, ROOT/code-runes.caison is used if present.

--pack FILE (any command, repeatable) adds a domain pack to the grammar: a JSON file
of intents and typed fields (see docs/PACKS.md). CODE_RUNES_PACKS=a.json:b.json does
the same for every run, the hook and the MCP server included.

--agreement FILE (any command) reads glyphs under an agreement: the packs both
sides loaded and which glyph means which rune (see docs/AGREEMENTS.md). One glyph
can mean different runes in two agreements, never two runes in one.
CODE_RUNES_AGREEMENT=FILE does the same for every run.";

fn main() -> ExitCode {
    match real_main() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("code-runes: {e}");
            ExitCode::from(2)
        }
    }
}

/// Keep glibc to a few allocation arenas. It otherwise gives new threads one
/// each, reserving 64 MiB of address space apiece, and a server with many
/// connections open runs out of it under an address-space limit.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn limit_arenas() {
    extern "C" {
        fn mallopt(param: i32, value: i32) -> i32;
    }
    /// `M_ARENA_MAX` in glibc's `malloc.h`.
    const M_ARENA_MAX: i32 = -8;
    // SAFETY: the declaration matches glibc's, and mallopt takes no pointers.
    unsafe {
        mallopt(M_ARENA_MAX, code_runes::http::MAX_WORKING as i32);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn limit_arenas() {}

fn input(arg: Option<String>) -> Result<String, String> {
    match arg.as_deref() {
        None | Some("-") => {
            let mut s = String::new();
            std::io::stdin()
                .read_to_string(&mut s)
                .map_err(|e| e.to_string())?;
            Ok(s)
        }
        Some(s) => Ok(s.to_string()),
    }
}

fn config(root: Option<String>, file: Option<String>) -> Result<Config, String> {
    let root = PathBuf::from(root.unwrap_or_else(|| ".".into()));
    let mut cfg = Config::new(&root);
    let path = match file {
        Some(f) => Some(PathBuf::from(f)),
        None => Some(root.join("code-runes.caison")).filter(|p| p.is_file()),
    };
    if let Some(p) = path {
        let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        apply_config(&mut cfg, &text).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    Ok(cfg)
}

fn real_main() -> Result<ExitCode, String> {
    let mut args = std::env::args().skip(1);
    let cmd = args.next().unwrap_or_default();
    let mut root = None;
    let mut cfg_file = None;
    let mut json = false;
    let mut full = false;
    let mut plain = false;
    let mut max_runes = None;
    let mut context = None;
    let mut http: Option<String> = None;
    let mut files = false;
    let mut pack_files: Vec<PathBuf> = Vec::new();
    let mut agreement: Option<PathBuf> = None;
    let mut rest = Vec::new();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--root" => root = Some(args.next().ok_or("--root needs a value")?),
            "--config" => cfg_file = Some(args.next().ok_or("--config needs a value")?),
            "--json" => json = true,
            "--full" => full = true,
            "--plain" => plain = true,
            "--max-runes" => {
                let n: usize = args
                    .next()
                    .ok_or("--max-runes needs a value")?
                    .parse()
                    .map_err(|_| "--max-runes needs a positive integer")?;
                if n == 0 {
                    return Err("--max-runes needs a positive integer".into());
                }
                max_runes = Some(n);
            }
            "--context" => context = Some(args.next().ok_or("--context needs a value")?),
            "--http" => {
                http = Some(
                    args.next()
                        .ok_or("--http needs an address, such as 127.0.0.1:8787")?,
                )
            }
            "--files" => files = true,
            "--pack" => pack_files.push(PathBuf::from(args.next().ok_or("--pack needs a file")?)),
            "--agreement" => {
                agreement = Some(PathBuf::from(
                    args.next().ok_or("--agreement needs a file")?,
                ))
            }
            _ => rest.push(a),
        }
    }
    if cmd == "packs" {
        return packs_cmd(&rest, agreement.as_deref(), &pack_files);
    }
    let one = rest.into_iter().next();
    // core + code + --pack files + $CODE_RUNES_PACKS, fixed for the process.
    let grammar = code_runes::packs::init(agreement.as_deref(), &pack_files)?;
    let under = code_runes::packs::agreement_name();
    // Human-facing commands read the glyph form too.
    let runes = |arg: Option<String>| -> Result<String, String> {
        // An agreed pattern is a whole line standing for a stream; expand it
        // before reading the glyph form.
        let text = code_runes::packs::expand_patterns(&input(arg)?);
        Ok(from_glyphs(&grammar, &text))
    };
    match cmd.as_str() {
        "run" => {
            let cfg = config(root, cfg_file)?;
            let results = run_stream(&cfg, &runes(one)?);
            print!("{}", render(&results));
            let failed = results.iter().any(|r| r.status == Status::Error);
            Ok(if failed {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            })
        }
        "check" => {
            let budget = rune_grammar::Budget { max_runes };
            let (out, ok) = check_stream_budget(&runes(one)?, budget);
            print!("{out}");
            Ok(if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }
        "spec" => {
            let g = grammar;
            if json {
                let v = g.to_json();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?
                );
            } else {
                print!("{}", spec_text(&g));
            }
            Ok(ExitCode::SUCCESS)
        }
        "order" => {
            let path = one.ok_or("order needs a FILE")?;
            let text = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
            let (stream, notes) = order_text(&text)?;
            println!("{stream}");
            if !notes.is_empty() {
                eprintln!("{notes}");
            }
            Ok(ExitCode::SUCCESS)
        }
        "glyphs" => {
            let g = grammar;
            let ops: Vec<_> = parse_stream(&g, &runes(one)?)
                .into_iter()
                .filter_map(|(_, r)| r.ok())
                .collect();
            if full {
                for op in &ops {
                    println!("{}", to_glyphs(&g, op).unwrap_or_else(|| op.to_compact()));
                }
            } else {
                println!("{}", glyph_line(&g, &ops));
            }
            Ok(ExitCode::SUCCESS)
        }
        "unglyph" => {
            let g = grammar;
            let text = runes(one)?;
            print!("{text}");
            if !text.is_empty() && !text.ends_with('\n') {
                println!();
            }
            let bad: Vec<String> = parse_stream(&g, &text)
                .into_iter()
                .filter_map(|(n, r)| r.err().map(|e| format!("line {n}: {e}")))
                .collect();
            for b in &bad {
                eprintln!("{b}");
            }
            Ok(if bad.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }
        "explain" => {
            let g = grammar;
            let lines = explain_stream(&g, &runes(one)?);
            if json {
                for l in &lines {
                    let v = serde_json::json!({"line": l.line, "ok": l.ok, "text": l.text});
                    println!("{v}");
                }
            } else {
                for l in &lines {
                    if l.ok {
                        println!("{}", l.text);
                    } else {
                        println!("line {}: {}", l.line, l.text);
                    }
                }
            }
            Ok(if lines.iter().all(|l| l.ok) {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }
        "envelope" => {
            let g = grammar;
            let text = match one.as_deref() {
                None | Some("-") => input(None)?,
                Some(path) => std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?,
            };
            let mut good = Vec::new();
            let mut failed = false;
            for (n, line) in text
                .lines()
                .enumerate()
                .filter(|(_, l)| !l.trim().is_empty())
            {
                let env: Envelope = match serde_json::from_str(line) {
                    Ok(e) => e,
                    Err(e) => {
                        println!("line {}: not an envelope: {e}", n + 1);
                        failed = true;
                        continue;
                    }
                };
                if env.agreement.as_deref() != under {
                    println!(
                        "line {}: {}: written under agreement {}, read under {}: load the same agreement (--agreement FILE)",
                        n + 1,
                        env.id,
                        env.agreement.as_deref().unwrap_or("(none)"),
                        under.unwrap_or("(none)")
                    );
                    failed = true;
                    continue;
                }
                match env.check(&g) {
                    Ok(ops) => {
                        println!("{} from {} ({:.2}):", env.id, env.from.name, env.confidence);
                        for op in &ops {
                            println!("  {}", explain(&g, op).unwrap_or_else(|| op.to_compact()));
                        }
                        good.push(env);
                    }
                    Err(e) => {
                        println!("line {}: {}: {e}", n + 1, env.id);
                        failed = true;
                    }
                }
            }
            if good.len() > 1 {
                println!("chain confidence {:.2}", chain_confidence(&good));
            }
            Ok(if failed {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            })
        }
        "translate" => {
            let g = grammar;
            let cmd = std::env::var("CODE_RUNES_TRANSLATOR")
                .ok()
                .filter(|c| !c.trim().is_empty())
                .ok_or("set CODE_RUNES_TRANSLATOR to a command that reads a prompt on stdin and prints the reply, e.g. 'claude -p --model haiku'")?;
            let request = input(one)?;
            let mut t = code_runes::translate::Translator::new(cmd);
            if let Some(s) = std::env::var("CODE_RUNES_TRANSLATOR_TIMEOUT")
                .ok()
                .and_then(|s| s.parse().ok())
            {
                t.timeout = std::time::Duration::from_secs(s);
            }
            let tr = t.translate(&g, request.trim(), context.as_deref());
            if json {
                let v = serde_json::json!({"runes": tr.runes, "attempts": tr.attempts, "fallback": tr.fallback, "note": tr.note});
                println!("{v}");
            } else {
                println!("{}", tr.runes);
                if let Some(n) = &tr.note {
                    eprintln!("code-runes: {n}");
                }
            }
            Ok(if tr.fallback {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            })
        }
        "hook" => {
            // Never fail a hook: the user's message must always go through.
            let which = one.as_deref().unwrap_or("");
            if which != "prompt" && which != "subagent" {
                return Err("usage: code-runes hook prompt|subagent".into());
            }
            if std::env::var("CODE_RUNES_HOOK").is_ok_and(|v| v.eq_ignore_ascii_case("off")) {
                return Ok(ExitCode::SUCCESS);
            }
            let mut stdin = String::new();
            let _ = std::io::stdin().read_to_string(&mut stdin);
            let runes_mode = code_runes::mode::is_on();
            if which == "subagent" {
                if runes_mode {
                    println!(
                        "{}",
                        code_runes::mode::hook_json("SubagentStart", code_runes::mode::SUBAGENT)
                    );
                }
                return Ok(ExitCode::SUCCESS);
            }
            let secs = std::env::var("CODE_RUNES_TRANSLATOR_TIMEOUT")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(12);
            let cmd = std::env::var("CODE_RUNES_TRANSLATOR").ok();
            let g = grammar;
            let timeout = std::time::Duration::from_secs(secs);
            let read = code_runes::hook::reading(&g, &stdin, cmd.as_deref(), timeout);
            let context = match (runes_mode, read) {
                (true, Some(r)) => Some(format!("{}\n{r}", code_runes::mode::REMINDER)),
                (true, None) => Some(code_runes::mode::REMINDER.to_string()),
                (false, r) => r,
            };
            if let Some(c) = context {
                if plain {
                    println!("{c}");
                } else {
                    println!("{}", code_runes::mode::hook_json("UserPromptSubmit", &c));
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        "mode" => {
            let file = code_runes::mode::state_file()
                .ok_or("runes mode: no state directory (set CODE_RUNES_STATE_DIR or HOME)")?;
            match one.as_deref().unwrap_or("status") {
                "on" => code_runes::mode::write(&file, true)?,
                "off" => code_runes::mode::write(&file, false)?,
                "status" => {}
                other => {
                    return Err(format!(
                        "usage: code-runes mode [on|off|status] (got {other:?})"
                    ))
                }
            }
            let on = code_runes::mode::is_on();
            let env = std::env::var("CODE_RUNES_MODE").is_ok();
            println!(
                "runes mode: {}{} ({})",
                if on { "on" } else { "off" },
                if env { ", set by CODE_RUNES_MODE" } else { "" },
                file.display()
            );
            Ok(ExitCode::SUCCESS)
        }
        "mcp" => match http {
            None => {
                let cfg = config(root, cfg_file)?;
                serve(&cfg).map_err(|e| e.to_string())?;
                Ok(ExitCode::SUCCESS)
            }
            Some(addr) => {
                let profile = if files {
                    Profile::local(config(root, cfg_file)?)
                } else {
                    Profile::hosted()
                };
                let token = std::env::var(code_runes::http::TOKEN_ENV)
                    .ok()
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty());
                limit_arenas();
                code_runes::http::serve_http(
                    profile,
                    code_runes::http::Options {
                        addr,
                        token,
                        threads: 64,
                    },
                )?;
                Ok(ExitCode::SUCCESS)
            }
        },
        "" | "help" | "-h" | "--help" => {
            println!("{USAGE}");
            Ok(ExitCode::SUCCESS)
        }
        other => Err(format!("unknown command {other:?}\n\n{USAGE}")),
    }
}

/// Glyphs offered when two intents want the same one. Pictographs with a
/// single clear reading, none of them in core or code.
const SPARE_GLYPHS: &[&str] = &[
    "🧾", "🪙", "💳", "🏷", "📦", "🚚", "🛒", "🧺", "🗃", "📇", "📒", "📓", "📔", "📕", "📗", "📘",
    "📙", "🧷", "📌", "🧭", "⏱", "⏰", "📅", "🗓", "🔔", "🎫", "🧳", "🛫", "🛬", "🏨", "🍽", "☕",
    "🥐", "🧁", "🍩", "🎟", "🪪", "🔖", "🧰", "🔩", "🪛", "🧯", "🩺", "📡", "🛰", "🔭", "🔬", "🧫",
    "🧬", "🪄", "🎯", "🏁", "🚦", "🛎", "📯", "📮", "📬", "🗳", "✉", "📤", "📥", "📉", "🪜", "🧱",
    "🪵",
];

/// `code-runes packs check [FILE...]`: load nothing, report everything.
fn packs_cmd(
    rest: &[String],
    agreement: Option<&Path>,
    pack_files: &[PathBuf],
) -> Result<ExitCode, String> {
    let (sub, files) = rest
        .split_first()
        .ok_or("packs needs a subcommand: check")?;
    if sub != "check" {
        return Err(format!(
            "unknown packs subcommand {sub:?} (try: packs check FILE...)"
        ));
    }
    let files: Vec<PathBuf> = files
        .iter()
        .map(PathBuf::from)
        .chain(pack_files.iter().cloned())
        .collect();
    let (packs, name) = code_runes::packs::gather(agreement, &files)?;
    if name.is_none() && packs.len() == rune_grammar::Grammar::core_and_code().packs().len() {
        return Err(
            "packs check needs pack files or an agreement (arguments, --pack, --agreement, or the env)"
                .into(),
        );
    }
    let under = name
        .map(|n| format!(" under agreement {n}"))
        .unwrap_or_default();
    let clashes = rune_grammar::pack_clashes(&packs);
    let intents: usize = packs.iter().map(|p| p.intents.len()).sum();
    if clashes.is_empty() {
        println!(
            "ok: {} packs, {intents} intents load together{under} (core and code included)",
            packs.len()
        );
        return Ok(ExitCode::SUCCESS);
    }
    let used: std::collections::HashSet<&str> = packs
        .iter()
        .flat_map(|p| p.intents.iter())
        .filter_map(|i| i.glyph)
        .map(|g| g.trim_end_matches('\u{FE0F}'))
        .collect();
    let mut free = SPARE_GLYPHS.iter().filter(|g| !used.contains(*g));
    for c in &clashes {
        match c {
            rune_grammar::Clash::Glyph(_, _, second) => {
                let offer: Vec<&str> = free.by_ref().take(3).copied().collect();
                println!("{c}; free for {second}: {}", offer.join(" "));
            }
            _ => println!("{c}"),
        }
    }
    println!(
        "{} clash(es): these packs can't load together{under}",
        clashes.len()
    );
    Ok(ExitCode::from(1))
}

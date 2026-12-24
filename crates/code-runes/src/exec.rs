//! The batch executor: runs the read-only runes of a stream, refuses the rest.
//!
//! Only intents whose role is [`Role::Read`] execute. Writes (`EDIT`) and
//! processes (`TEST`) are never carried out here: the result names the site
//! or targets so the agent can act with its own audited tools. Core intents
//! and messages (`WORK`, `REPORT`) are reasoning or pointers and have nothing
//! to execute. Every path is resolved inside the working root.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;
use rune_grammar::codec::decode_value;
use rune_grammar::{lint, parse_stream, Grammar, Op, Role, CODE};
use walkdir::WalkDir;

/// Limits and the working root.
#[derive(Debug, Clone)]
pub struct Config {
    /// Every path is resolved inside this directory.
    pub root: PathBuf,
    /// Default hit cap for GREP and REFS when `max` is absent.
    pub max_hits: usize,
    /// Default entry cap for LIST when `max` is absent.
    pub max_list: usize,
    /// Lines returned for a READ without a `#START-END` range.
    pub max_read_lines: usize,
    /// Files larger than this are skipped by searches and refused by READ.
    pub max_file_bytes: u64,
    /// Directory names never descended into (in addition to hidden ones).
    pub skip_dirs: Vec<String>,
}

impl Config {
    /// Defaults: 50 hits, 200 list entries, 400 lines per unranged READ,
    /// 2 MiB per file, and the usual build and dependency directories skipped.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Config {
            root: root.into(),
            max_hits: 50,
            max_list: 200,
            max_read_lines: 400,
            max_file_bytes: 2 * 1024 * 1024,
            skip_dirs: ["target", "node_modules", "dist", "build", "__pycache__"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
        }
    }
}

/// The outcome of one rune line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpResult {
    /// 1-based line number in the stream.
    pub line: usize,
    /// The rune in canonical form (or the raw line if it did not parse).
    pub rune: String,
    /// Whether it ran.
    pub status: Status,
    /// The result text, or why it failed or was not run.
    pub body: String,
}

/// How one rune line ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Executed; `body` holds the results.
    Ok,
    /// Did not parse, or failed (bad path, refused path, ...).
    Error,
    /// Not executed by design (write, shell, cognitive, message).
    NotRun,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Error => "error",
            Status::NotRun => "not-run",
        }
    }
}

/// Run every line of a rune stream.
pub fn run_stream(cfg: &Config, text: &str) -> Vec<OpResult> {
    // No bound to pass.
    run_stream_within(cfg, text, usize::MAX).unwrap_or_default()
}

/// [`run_stream`], giving up with `None` once the results hold more than
/// `max` bytes, before the runes still to come are run.
pub(crate) fn run_stream_within(cfg: &Config, text: &str, max: usize) -> Option<Vec<OpResult>> {
    let g = crate::packs::grammar();
    let mut held = 0usize;
    parse_stream(&g, text)
        .into_iter()
        .map(|(line, parsed)| {
            let raw = text.lines().nth(line - 1).unwrap_or("").trim().to_string();
            match parsed {
                Err(e) => OpResult {
                    line,
                    rune: raw,
                    status: Status::Error,
                    body: format!("not a rune: {e}"),
                },
                Ok(op) => {
                    let (status, body) = run_op(cfg, &g, &op);
                    OpResult {
                        line,
                        rune: op.to_compact(),
                        status,
                        body,
                    }
                }
            }
        })
        .map(|r: OpResult| {
            held = held.saturating_add(r.rune.len() + r.body.len());
            (held <= max).then_some(r)
        })
        .collect()
}

/// Render results as plain text: one `>> rune (status)` header per op.
pub fn render(results: &[OpResult]) -> String {
    let mut out = String::new();
    for r in results {
        let _ = writeln!(out, ">> {} ({})", r.rune, r.status.label());
        out.push_str(&r.body);
        if !r.body.ends_with('\n') && !r.body.is_empty() {
            out.push('\n');
        }
    }
    out
}

fn run_op(cfg: &Config, g: &Grammar, op: &Op) -> (Status, String) {
    let Some((_, spec)) = g.intent(&op.intent) else {
        return (Status::Error, "unknown intent".into());
    };
    let problems = lint(g, op);
    if spec.role == Role::Read && !problems.is_empty() {
        let msg = problems
            .iter()
            .map(|l| format!("{}: {}", l.key.as_deref().unwrap_or("-"), l.message))
            .collect::<Vec<_>>()
            .join("; ");
        return (Status::Error, format!("invalid: {msg}"));
    }
    let v = |k: &str| op.get(k).and_then(|s| decode_value(&CODE, s).ok());
    let list = |stem: &str| -> Vec<String> {
        op.list(stem)
            .into_iter()
            .filter_map(|s| decode_value(&CODE, s).ok())
            .collect()
    };
    let num = |k: &str, d: usize| v(k).and_then(|s| s.parse().ok()).unwrap_or(d);
    let res = match (spec.role, op.intent.as_str()) {
        (Role::Read, "READ") => Ok(read(cfg, &list("span"))),
        (Role::Read, "GREP") => grep(
            cfg,
            &v("pattern").unwrap_or_default(),
            v("glob").as_deref(),
            v("scope").as_deref(),
            num("max", cfg.max_hits),
        ),
        (Role::Read, "DEF") => def(
            cfg,
            &v("symbol").unwrap_or_default(),
            v("kind").as_deref(),
            v("scope").as_deref(),
        ),
        (Role::Read, "REFS") => refs(
            cfg,
            &v("symbol").unwrap_or_default(),
            v("scope").as_deref(),
            num("max", cfg.max_hits),
        ),
        (Role::Read, "LIST") => list_files(
            cfg,
            v("scope").as_deref(),
            v("glob").as_deref(),
            v("depth").and_then(|s| s.parse().ok()),
            num("max", cfg.max_list),
        ),
        (Role::Read, "OUTLINE") => Ok(outline(cfg, &list("path"))),
        (Role::Write, name) if name != "EDIT" => {
            return (
                Status::NotRun,
                format!("write: {name} is not executed from a rune; a person or an audited tool carries it out.\n"),
            )
        }
        (Role::Write, _) => {
            return (
                Status::NotRun,
                format!(
                    "write: not executed. Use your own edit tool at {} ({}).\n",
                    v("span").unwrap_or_default(),
                    v("action").unwrap_or_default()
                ),
            )
        }
        (Role::Shell, name) if name != "TEST" => {
            return (
                Status::NotRun,
                format!("shell: {name} is not executed from a rune; run it with your own audited tool.\n"),
            )
        }
        (Role::Shell, _) => {
            return (
                Status::NotRun,
                format!(
                    "shell: not executed. Run with your own shell tool: runner={} targets={}\n",
                    v("runner").unwrap_or_default(),
                    list("target").join(",")
                ),
            )
        }
        (Role::Message, _) => return (Status::NotRun, "message: nothing to execute\n".into()),
        (Role::Cognitive, _) => {
            return (
                Status::NotRun,
                "core intent: a reasoning step, nothing to execute\n".into(),
            )
        }
        (Role::Read, other) => Err(format!("no executor for {other}")),
    };
    match res {
        Ok(body) => (Status::Ok, body),
        Err(e) => (Status::Error, format!("{e}\n")),
    }
}

/// Resolve a relative path inside the root. Refuses anything that escapes it
/// (including through symlinks).
fn resolve(cfg: &Config, rel: &str) -> Result<PathBuf, String> {
    let root = cfg
        .root
        .canonicalize()
        .map_err(|e| format!("root {}: {e}", cfg.root.display()))?;
    let p = root.join(rel);
    let canon = p.canonicalize().map_err(|_| format!("{rel}: not found"))?;
    if !canon.starts_with(&root) {
        return Err(format!("{rel}: outside the working root"));
    }
    Ok(canon)
}

fn rel_display(cfg: &Config, p: &Path) -> String {
    let root = cfg.root.canonicalize().unwrap_or_else(|_| cfg.root.clone());
    p.strip_prefix(&root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

fn read_text(cfg: &Config, p: &Path) -> Result<String, String> {
    let meta = fs::metadata(p).map_err(|e| e.to_string())?;
    if meta.len() > cfg.max_file_bytes {
        return Err(format!(
            "{} bytes, over the {} byte limit",
            meta.len(),
            cfg.max_file_bytes
        ));
    }
    let bytes = fs::read(p).map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|_| "binary (not UTF-8)".to_string())
}

fn read(cfg: &Config, spans: &[String]) -> String {
    let mut out = String::new();
    for span in spans {
        let (path, range) = match span.split_once('#') {
            Some((p, r)) => {
                let (a, b) = r.split_once('-').unwrap_or((r, r));
                (
                    p,
                    Some((a.parse().unwrap_or(1usize), b.parse().unwrap_or(1usize))),
                )
            }
            None => (span.as_str(), None),
        };
        let text = match resolve(cfg, path).and_then(|p| read_text(cfg, &p)) {
            Ok(t) => t,
            Err(e) => {
                let _ = writeln!(out, "== {span}\nerror: {e}");
                continue;
            }
        };
        let lines: Vec<&str> = text.lines().collect();
        let total = lines.len();
        let (a, b) = match range {
            Some((a, b)) => (a, b.min(total)),
            None => (1, total.min(cfg.max_read_lines)),
        };
        let _ = writeln!(out, "== {path}#{a}-{b} ({total} lines)");
        if a <= b {
            for (i, l) in lines[a - 1..b].iter().enumerate() {
                let _ = writeln!(out, "{}\t{l}", a + i);
            }
        }
        if range.is_none() && total > b {
            let _ = writeln!(
                out,
                "... {} more lines; ask for {path}#{}-{total}",
                total - b,
                b + 1
            );
        }
    }
    out
}

/// Translate a glob to a regex. `**` crosses directories, `*` and `?` do
/// not, `{a,b}` is alternation. A glob without `/` matches the file name.
fn glob_regex(glob: &str) -> Result<(Regex, bool), String> {
    let mut re = String::from("^");
    let chars: Vec<char> = glob.chars().collect();
    let mut i = 0;
    let mut depth = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '*' if chars.get(i + 1) == Some(&'*') => {
                if chars.get(i + 2) == Some(&'/') {
                    re.push_str("(?:.*/)?");
                    i += 3;
                } else {
                    re.push_str(".*");
                    i += 2;
                }
                continue;
            }
            '*' => re.push_str("[^/]*"),
            '?' => re.push_str("[^/]"),
            '{' => {
                depth += 1;
                re.push_str("(?:");
            }
            '}' if depth > 0 => {
                depth -= 1;
                re.push(')');
            }
            ',' if depth > 0 => re.push('|'),
            _ => re.push_str(&regex::escape(&c.to_string())),
        }
        i += 1;
    }
    re.push('$');
    Regex::new(&re)
        .map(|r| (r, glob.contains('/')))
        .map_err(|e| format!("bad glob: {e}"))
}

/// Walk files under `scope` (default the root), skipping hidden and
/// configured directories, in sorted order.
fn walk(
    cfg: &Config,
    scope: Option<&str>,
    glob: Option<&str>,
    depth: Option<usize>,
) -> Result<Vec<PathBuf>, String> {
    let base = match scope {
        Some(s) => resolve(cfg, s)?,
        None => resolve(cfg, ".")?,
    };
    if base.is_file() {
        return Ok(vec![base]);
    }
    let matcher = glob.map(glob_regex).transpose()?;
    let mut w = WalkDir::new(&base).sort_by_file_name();
    if let Some(d) = depth {
        w = w.max_depth(d);
    }
    let skip = &cfg.skip_dirs;
    let mut files = Vec::new();
    for e in w.into_iter().filter_entry(|e| {
        e.depth() == 0
            || !(e.file_name().to_string_lossy().starts_with('.')
                || (e.file_type().is_dir()
                    && skip
                        .iter()
                        .any(|s| e.file_name().to_string_lossy() == s.as_str())))
    }) {
        let Ok(e) = e else { continue };
        if !e.file_type().is_file() {
            continue;
        }
        if let Some((re, with_dirs)) = &matcher {
            let rel = rel_display(cfg, e.path());
            let subject = if *with_dirs {
                rel
            } else {
                e.file_name().to_string_lossy().into_owned()
            };
            if !re.is_match(&subject) {
                continue;
            }
        }
        files.push(e.into_path());
    }
    Ok(files)
}

fn clip(line: &str) -> &str {
    let line = line.trim_end();
    if line.len() <= 200 {
        return line;
    }
    let mut end = 200;
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    &line[..end]
}

/// Lines matching `re` across the walked files, `path:line: text`.
fn search(
    cfg: &Config,
    re: &Regex,
    glob: Option<&str>,
    scope: Option<&str>,
    max: usize,
) -> Result<String, String> {
    let mut out = String::new();
    let (mut shown, mut total, mut files_hit) = (0usize, 0usize, 0usize);
    for f in walk(cfg, scope, glob, None)? {
        let Ok(text) = read_text(cfg, &f) else {
            continue;
        };
        let mut hit_here = false;
        for (i, line) in text.lines().enumerate() {
            if re.is_match(line) {
                total += 1;
                hit_here = true;
                if shown < max {
                    shown += 1;
                    let _ = writeln!(
                        out,
                        "{}:{}: {}",
                        rel_display(cfg, &f),
                        i + 1,
                        clip(line).trim_start()
                    );
                }
            }
        }
        files_hit += hit_here as usize;
    }
    if total == 0 {
        out.push_str("no matches\n");
    } else if total > shown {
        let _ = writeln!(out, "... {} more matches ({total} in {files_hit} files); narrow with glob/scope or raise max", total - shown);
    }
    Ok(out)
}

fn grep(
    cfg: &Config,
    pattern: &str,
    glob: Option<&str>,
    scope: Option<&str>,
    max: usize,
) -> Result<String, String> {
    let re = Regex::new(pattern).map_err(|e| format!("bad pattern: {e}"))?;
    search(cfg, &re, glob, scope, max)
}

const MODIFIERS: &str = r"(?:(?:pub(?:\([^)]*\))?|export|default|async|unsafe|extern|static|abstract|public|private|protected|const)\s+)*";

fn kind_keyword(kind: &str) -> &'static str {
    match kind {
        "fn" => "fn",
        "struct" => "struct",
        "enum" => "enum",
        "trait" => "trait",
        "type" => "type",
        "const" => "const",
        "static" => "static",
        "mod" => "mod",
        "macro" => r"macro_rules!",
        "class" => "class",
        "def" => "def",
        "function" => r"function\*?",
        "interface" => "interface",
        _ => "fn",
    }
}

const ALL_KINDS: &str =
    r"(?:fn|struct|enum|trait|type|const|static|mod|macro_rules!|class|def|function\*?|interface)";

fn def(
    cfg: &Config,
    symbol: &str,
    kind: Option<&str>,
    scope: Option<&str>,
) -> Result<String, String> {
    let kw = kind.map(kind_keyword).unwrap_or(ALL_KINDS);
    let pat = format!(r"^\s*{MODIFIERS}(?:{kw})\s+{}\b", regex::escape(symbol));
    let re = Regex::new(&pat).map_err(|e| e.to_string())?;
    search(cfg, &re, None, scope, cfg.max_hits)
}

fn refs(cfg: &Config, symbol: &str, scope: Option<&str>, max: usize) -> Result<String, String> {
    let re = Regex::new(&format!(r"\b{}\b", regex::escape(symbol))).map_err(|e| e.to_string())?;
    search(cfg, &re, None, scope, max)
}

fn list_files(
    cfg: &Config,
    scope: Option<&str>,
    glob: Option<&str>,
    depth: Option<usize>,
    max: usize,
) -> Result<String, String> {
    let files = walk(cfg, scope, glob, depth)?;
    let mut out = String::new();
    for f in files.iter().take(max) {
        let _ = writeln!(out, "{}", rel_display(cfg, f));
    }
    if files.is_empty() {
        out.push_str("no files\n");
    } else if files.len() > max {
        let _ = writeln!(out, "... {} more files", files.len() - max);
    }
    Ok(out)
}

fn outline(cfg: &Config, paths: &[String]) -> String {
    let re = Regex::new(&format!(
        r"^\s*{MODIFIERS}(?:{ALL_KINDS}\s+[A-Za-z_][A-Za-z0-9_]*|impl\b)"
    ))
    .expect("outline regex");
    let mut out = String::new();
    for p in paths {
        match resolve(cfg, p).and_then(|f| read_text(cfg, &f)) {
            Err(e) => {
                let _ = writeln!(out, "== {p}\nerror: {e}");
            }
            Ok(text) => {
                let _ = writeln!(out, "== {p}");
                for (i, line) in text.lines().enumerate() {
                    if re.is_match(line) {
                        let _ = writeln!(out, "{}\t{}", i + 1, clip(line).trim());
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        let (re, dirs) = glob_regex("*.rs").unwrap();
        assert!(!dirs && re.is_match("lib.rs") && !re.is_match("lib.rsx"));
        let (re, dirs) = glob_regex("crates/**/*.{rs,toml}").unwrap();
        assert!(dirs);
        assert!(re.is_match("crates/a/src/lib.rs"));
        assert!(re.is_match("crates/Cargo.toml"));
        assert!(!re.is_match("src/lib.rs"));
    }
}

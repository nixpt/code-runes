//! English to runes, through a language model the user chooses.
//!
//! code-runes has no model and no network of its own. [`Translator::translate`] builds a
//! prompt from the live grammar, pipes it to a command the user configures
//! (anything that reads a prompt on stdin and prints a reply on stdout, such
//! as `claude -p --model haiku`), and checks the reply with the grammar. An
//! invalid reply is sent back once with the checker's error; if the second
//! reply is still invalid, the result is an `ASK` rune carrying the request,
//! so the caller always gets a valid stream.
//!
//! This is the pipeline measured in `eval/translate/RESULTS.md`: Claude Haiku
//! 5.5 with one retry passed 50 of 55 cases (38 of 40 short human requests).

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rune_grammar::{parse_stream, Field, Grammar, Kind};

/// How to reach the model.
#[derive(Debug, Clone)]
pub struct Translator {
    /// A shell command line: reads the prompt on stdin, prints the reply.
    pub command: String,
    /// Longest wait for one reply.
    pub timeout: Duration,
}

/// The outcome of one translation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Translation {
    /// A valid rune stream, one rune per line.
    pub runes: String,
    /// Model calls made: 1, or 2 after a retry.
    pub attempts: u8,
    /// True when the model's replies were unusable and `runes` is the `ASK`
    /// fallback.
    pub fallback: bool,
    /// The last problem seen (a checker error or a command failure), if any.
    pub note: Option<String>,
}

const HEADER: &str = "Translate the request below into code-runes. Output ONLY rune lines: no prose, no code fences, nothing else.

A rune is one line: [INTENT:key=value:key=value]. Write fields in the order listed below. Leave out optional fields you do not need. List fields are numbered from 0 with no gaps (step0, step1, ...). One intent per line; several lines for several steps.
Core intents (SEARCH..SUMMARIZE): values are short text, without ':' '[' ']'; use underscores for spaces in short names.
Code intents (READ..REPORT): values are tokens with no spaces and none of : = [ ]; write %20 for a space. Enum fields take one of the listed values.

Grammar (intent, fields; [x] = optional, x0.. = numbered list):";

const CONVENTIONS: &str = "Conventions:
- An action to carry out (merge, close, rebuild, send, pause) is EXECUTE with async=false. Running tests is TEST; an edit site is EDIT.
- A question asked directly is ASK. Looking at a state is REFLECT (subject, question). A yes-or-no claim to check is VERIFY.
- Code lookups use the code intents: DEF for a definition, REFS for uses, GREP for a text pattern, READ for files or line spans, LIST and OUTLINE for structure.
- Steps in order are PLAN; weighing two or more things is COMPARE; condensing is SUMMARIZE; retrieving what was stored is RECALL; writing something new is CREATE.
- A work order is WORK; a report of finished work is REPORT.
- A short reply such as \"yes\" means the question it answers.

Examples:
Request: open the config loader in src/config.rs, lines 1 to 50
[READ:span0=src/config.rs#1-50]
Request: who calls load_config?
[REFS:symbol=load_config]
Request: tag the release and push it
[EXECUTE:task=tag_the_release:async=false]
[EXECUTE:task=push_the_release:async=false]
Request: which is better for the cache, sqlite or a flat file, on speed and simplicity?
[COMPARE:subject0=sqlite:subject1=flat_file:criterion0=speed:criterion1=simplicity]
Request: did the nightly job finish?
[VERIFY:claim=nightly_job_finished]
Request: draft a changelog entry for the parser fix
[CREATE:pattern=changelog_entry:constraint0=parser_fix]
";

/// The instructions every request is sent with: the grammar, the allowed
/// values, the conventions and six examples, all from the live tables.
pub fn instructions(g: &Grammar) -> String {
    let mut s = String::from(HEADER);
    s.push('\n');
    for (_, i) in g.intents() {
        let fields: Vec<String> = i
            .fields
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
            .collect();
        s += &format!(
            "{:<10} {:<9?} {}  -- {}\n",
            i.name,
            i.role,
            fields.join(" "),
            i.doc
        );
    }
    s += "\nAllowed values:\n";
    for (_, i) in g.intents() {
        for f in i.fields {
            let n = match f {
                Field::One { name, .. } => name.to_string(),
                Field::List { stem, .. } => format!("{stem}N"),
            };
            let v = match f.kind() {
                Kind::Enum { values } => values.join("|"),
                Kind::IntRange { min, max } => format!("{min}..{max}"),
                Kind::Bool => "true|false".into(),
                Kind::Span => "path or path#START-END".into(),
                Kind::Date => "YYYY-MM-DD".into(),
                Kind::Time => "HHMM, 24-hour".into(),
                Kind::Money => "currency then amount, like USD129.50".into(),
                Kind::Code { min, max } => format!("{min} to {max} capital letters or digits"),
                _ => continue,
            };
            s += &format!("{} {n}: {v}\n", i.name);
        }
    }
    s.push('\n');
    s += CONVENTIONS;
    s
}

/// The full prompt for one request. `context` is the question a short reply
/// answers; `rejected` is a previous reply and the checker's error.
pub fn prompt(
    g: &Grammar,
    request: &str,
    context: Option<&str>,
    rejected: Option<(&str, &str)>,
) -> String {
    let mut p = instructions(g);
    p.push('\n');
    if let Some(c) = context {
        p += &format!("This message answers the question: {c}\n");
    }
    p += &format!("Request: {request}\n");
    if let Some((reply, error)) = rejected {
        p += &format!(
            "\nYour previous answer was:\n{reply}\nThe rune checker rejected it: {error}\nWrite the corrected rune lines only.\n"
        );
    }
    p
}

/// The rune lines of a reply: lines that start with `[` after trimming.
/// Prose and code fences around them are dropped.
pub fn extract(reply: &str) -> String {
    reply
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with('['))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `Ok(())` when `stream` holds at least one rune and every line parses.
pub fn check(g: &Grammar, stream: &str) -> Result<(), String> {
    let parsed = parse_stream(g, stream);
    if parsed.is_empty() {
        return Err("no rune lines in the reply".into());
    }
    for (line, r) in parsed {
        r.map_err(|e| format!("line {line}: {e}"))?;
    }
    Ok(())
}

/// The fallback: an `ASK` rune carrying the request, made safe for a core
/// text value (no `:`, `[`, `]` or control characters; at most 200 chars).
pub fn fallback(request: &str) -> String {
    let q = core_text(request);
    if q.is_empty() {
        return "[ASK:question=what is being asked?]".into();
    }
    format!("[ASK:question={q}]")
}

/// `s` made safe for a core text value: `:`, `[`, `]` and control
/// characters become spaces, runs of whitespace one space, at most 200
/// characters. May be empty.
pub fn core_text(s: &str) -> String {
    let mut q: String = s
        .chars()
        .map(|c| match c {
            ':' | '[' | ']' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if q.chars().count() > 200 {
        q = q.chars().take(200).collect();
    }
    q
}

impl Translator {
    /// A translator running `command` with a 60 s timeout.
    pub fn new(command: impl Into<String>) -> Self {
        Translator {
            command: command.into(),
            timeout: Duration::from_secs(60),
        }
    }

    /// Send `input` to the command and return its stdout.
    pub fn call(&self, input: &str) -> Result<String, String> {
        let mut child = Command::new("sh")
            .arg("-c")
            .arg(&self.command)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot start the translator command: {e}"))?;
        let mut stdin = child.stdin.take().expect("piped stdin");
        let input = input.to_string();
        let writer = std::thread::spawn(move || {
            let _ = stdin.write_all(input.as_bytes());
        });
        let mut stdout = child.stdout.take().expect("piped stdout");
        let reader = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = stdout.read_to_string(&mut s);
            s
        });
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) if start.elapsed() > self.timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!(
                        "the translator command took longer than {} s",
                        self.timeout.as_secs()
                    ));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                Err(e) => return Err(e.to_string()),
            }
        };
        let _ = writer.join();
        let out = reader.join().unwrap_or_default();
        if !status.success() {
            return Err(format!("the translator command exited with {status}"));
        }
        Ok(out)
    }

    /// Translate one request: call, check, retry once with the error, and
    /// fall back to `ASK`.
    pub fn translate(&self, g: &Grammar, request: &str, context: Option<&str>) -> Translation {
        let first = match self.call(&prompt(g, request, context, None)) {
            Ok(reply) => extract(&reply),
            Err(e) => {
                return Translation {
                    runes: fallback(request),
                    attempts: 1,
                    fallback: true,
                    note: Some(e),
                }
            }
        };
        let err = match check(g, &first) {
            Ok(()) => {
                return Translation {
                    runes: first,
                    attempts: 1,
                    fallback: false,
                    note: None,
                }
            }
            Err(e) => e,
        };
        let second = self
            .call(&prompt(g, request, context, Some((&first, &err))))
            .map(|r| extract(&r));
        match second {
            Ok(s) => match check(g, &s) {
                Ok(()) => Translation {
                    runes: s,
                    attempts: 2,
                    fallback: false,
                    note: Some(err),
                },
                Err(e2) => Translation {
                    runes: fallback(request),
                    attempts: 2,
                    fallback: true,
                    note: Some(e2),
                },
            },
            Err(e2) => Translation {
                runes: fallback(request),
                attempts: 2,
                fallback: true,
                note: Some(e2),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g() -> Grammar {
        Grammar::core_and_code()
    }

    #[test]
    fn instructions_cover_every_intent_and_enum() {
        let s = instructions(&g());
        for (_, i) in g().intents() {
            assert!(s.contains(&format!("\n{:<10}", i.name)), "{}", i.name);
        }
        assert!(s.contains("TEST runner: cargo|pytest|npm|go|make"));
        assert!(s.contains("EDIT action: replace|insert|delete"));
        assert!(s.contains("Conventions:"));
    }

    #[test]
    fn prompt_carries_context_and_rejection() {
        let p = prompt(&g(), "yes", Some("Merge PR #3?"), Some(("[X]", "bad")));
        assert!(p.contains("This message answers the question: Merge PR #3?\nRequest: yes\n"));
        assert!(p.contains("Your previous answer was:\n[X]\nThe rune checker rejected it: bad"));
    }

    #[test]
    fn extract_keeps_rune_lines_only() {
        let r = "Sure:\n```\n[DEF:symbol=a]\n  [REFS:symbol=a]\n```\n";
        assert_eq!(extract(r), "[DEF:symbol=a]\n[REFS:symbol=a]");
    }

    #[test]
    fn fallback_is_always_valid() {
        for req in ["", "a:b [c] d", "line\nbreak", &"x".repeat(500)] {
            let f = fallback(req);
            assert!(check(&g(), &f).is_ok(), "{f}");
        }
        assert_eq!(fallback("what's up: now?"), "[ASK:question=what's up now?]");
    }

    fn script(body: &str) -> Translator {
        Translator::new(format!("cat >/dev/null; {body}"))
    }

    #[test]
    fn valid_first_reply_is_used() {
        let t = script("echo '[DEF:symbol=parse_line:kind=fn]'").translate(
            &g(),
            "where is parse_line",
            None,
        );
        assert_eq!(t.runes, "[DEF:symbol=parse_line:kind=fn]");
        assert_eq!((t.attempts, t.fallback), (1, false));
    }

    #[test]
    fn retry_sends_the_error_and_uses_the_fix() {
        // First call: no "rejected" in the prompt -> invalid reply.
        // Second call: the prompt carries the checker error -> valid reply.
        let t = Translator::new(
            "if grep -q 'rune checker rejected' ; then echo '[REPORT:gate=green]'; else echo '[REPORT:message=x]'; fi",
        )
        .translate(&g(), "report green", None);
        assert_eq!(t.runes, "[REPORT:gate=green]");
        assert_eq!((t.attempts, t.fallback), (2, false));
        assert!(t.note.unwrap().contains("message"));
    }

    #[test]
    fn falls_back_to_ask_after_two_bad_replies() {
        let t = script("echo 'no runes here'").translate(&g(), "do the thing", None);
        assert_eq!(t.runes, "[ASK:question=do the thing]");
        assert_eq!((t.attempts, t.fallback), (2, true));
    }

    #[test]
    fn failing_or_slow_command_falls_back() {
        let t = script("exit 3").translate(&g(), "x", None);
        assert!(t.fallback && t.note.unwrap().contains("exited"));
        let mut slow = script("sleep 5");
        slow.timeout = Duration::from_millis(200);
        let t = slow.translate(&g(), "x", None);
        assert!(t.fallback && t.note.unwrap().contains("longer than"));
    }
}

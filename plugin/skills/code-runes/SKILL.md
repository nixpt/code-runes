---
name: code-runes
description: Batch several read-only code lookups into ONE tool call with the code-runes MCP server (runes_batch). Use when you need to read more than one file or line span, find where a symbol is defined, find its uses, grep, list files or outline files before an edit. Skip for a single known file read, and never use it to edit files or run commands.
---

# code-runes

`runes_batch` takes a rune stream: one ASCII op per line, `[INTENT:key=value:...]`.
All read-only ops in the stream run in one call and come back together, so
"read these three spans, find this definition, grep for that" costs one tool
call instead of five.

## Read-only runes (executed)

| Rune | Fields (canonical order; `[x]` optional) | Does |
|------|-------------------------------------------|------|
| `READ` | `span0`..`span11` = `path` or `path#START-END` | Return those files or 1-based inclusive line ranges, numbered |
| `GREP` | `pattern` `[glob]` `[scope]` `[max]` | Regex search, `path:line: text` |
| `DEF` | `symbol` `[kind]` `[scope]` | Definition sites (`kind`: fn struct enum trait type const static mod macro class def function interface) |
| `REFS` | `symbol` `[scope]` `[max]` | Whole-word uses |
| `LIST` | `[scope]` `[glob]` `[depth]` `[max]` | Files under a directory |
| `OUTLINE` | `path0`..`path11` | Definitions per file with line numbers |

Paths are relative to the working root. Hidden directories and `target`,
`node_modules`, `dist`, `build`, `__pycache__` are skipped. `max` is 1..1000
(default 50 hits); `depth` is 1..64.

## Value rules

- One fact per field. Values are tokens: no spaces and none of `: = [ ]`.
- Percent-escape when you need them: `%20` space, `%3A` colon, `%3D` equals,
  `%5B` `%5D` brackets, `%25` percent. Example: `pattern=fn%20parse_line`.
- At most 12 `key=value` pairs per op. Need more spans? Add another `READ` line.
- Lists are numbered from 0 with no gaps: `span0`, `span1`, ...

## Not executed (they name work for your own tools)

- `EDIT` `span` `action` (replace | insert | delete): make the edit with your own edit tool.
- `TEST` `runner` (cargo | pytest | npm | go | make) `target0..`: run tests with your own shell tool.
- `WORK` `ticket` `[repo]` `[done_when]` `file0..` and `REPORT` `[ticket]` `[commit]` `[branch]` `[tests]` `[gate]` `file0..`:
  pointer-only messages between agents. Put one fact in each field
  (`commit=3f2a9c1`, `tests=41_passed`, `gate=green`), not a paragraph.

## Economy: say the least that carries the meaning

- One rune when there is one fact. A reply of `[REPORT:gate=green]` is complete.
- Do not restate runes you received; a count in a `VERIFY` is enough.
- A value names a fact; it is not a sentence. Put detail in a file and point to it.
- Add a glyph line only when a person is reading.

`runes_check` (and `code-runes check`) prints `note:` lines for a free-text
value over 60 characters, a repeated rune, and a stream over 8 runes. Notes
never fail a check. `max_runes` (CLI `--max-runes N`) is a hard budget: a
longer stream fails.

The 11 core reasoning intents (`SEARCH PLAN REASON COMPARE VERIFY REFLECT
RECALL CREATE EXECUTE ASK SUMMARIZE`) also parse; they are reasoning steps
and are reported as not run.

## Example

One call:

```
[DEF:symbol=parse_line:kind=fn]
[REFS:symbol=parse_line:max=20]
[READ:span0=crates/rune-grammar/src/codec.rs#120-180:span1=crates/rune-grammar/src/fsm.rs#1-40]
[GREP:pattern=MAX_PARAMS:glob=*.rs:max=10]
```

The reply has one `>> rune (ok|error|not-run)` header per line, then results.

## Other tools

- `runes_check`: validate a stream and get canonical forms without running it.
- `runes_spec`: the full grammar as JSON.
- `runes_from_order`: turn a CAISON document with a `runes` array into a stream.

## Output style

Write runes as plain ASCII. You never need emoji or glyphs to use this
server; glyph lines are an optional human-facing rendering only.

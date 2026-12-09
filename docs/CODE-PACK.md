# The code pack

The runes `code-runes` understands, what each one does, and what comes
back. Values are tokens (no spaces, none of `: = [ ]`, at most 96 bytes;
see [GRAMMAR.md](GRAMMAR.md) for percent escapes). Paths are relative to
the working root (`--root`, default the current directory).

## Read runes (executed)

| Rune | Fields (canonical order; `[x]` optional) | Does |
|------|-------------------------------------------|------|
| `READ` | `span0`..`span11` = `path` or `path#START-END` | Returns each file or 1-based inclusive line range, numbered. A file without a range returns its first 400 lines. |
| `GREP` | `pattern` `[glob]` `[scope]` `[max]` | Regex search (Rust `regex` syntax), `path:line: text`. |
| `DEF` | `symbol` `[kind]` `[scope]` | Lines that define `symbol`. `kind`: `fn struct enum trait type const static mod macro class def function interface`. |
| `REFS` | `symbol` `[scope]` `[max]` | Whole-word uses of `symbol`. |
| `LIST` | `[scope]` `[glob]` `[depth]` `[max]` | Files under a directory. |
| `OUTLINE` | `path0`..`path11` | Definition lines per file, with line numbers. |

- `max` is 1..1000 (default 50 hits for `GREP`/`REFS`, 200 entries for
  `LIST`); `depth` is 1..64.
- `glob`: `*` and `?` stay inside one directory, `**` crosses
  directories, `{a,b}` is alternation. A glob without `/` matches the file
  name only.
- `DEF` and `OUTLINE` match definition keywords line by line (Rust,
  Python, JavaScript/TypeScript, Go and similar). They are a fast
  text match, not a parser.
- Hidden files and directories and `target`, `node_modules`, `dist`, `build`,
  `__pycache__` are skipped. Files over 2 MiB and non-UTF-8 files are
  skipped by searches and refused by `READ`.

## Runes that are not executed

| Rune | Fields | Meaning |
|------|--------|---------|
| `EDIT` | `span` `action` (`replace`, `insert`, `delete`) | Names an edit site. Make the edit with your own edit tool. |
| `TEST` | `runner` (`cargo`, `pytest`, `npm`, `go`, `make`) `target0..` | Names tests. Run them with your own shell tool. |
| `WORK` | `ticket` `[repo]` `[done_when]` `file0..` | A work order that points at files. |
| `REPORT` | `[ticket]` `[commit]` `[branch]` `[tests]` `[gate]` `file0..` | A report: one fact per field (`commit=3f2a9c1`, `tests=41_passed`). `gate` is `green`, `red` or `skipped`. |

The 11 core intents (`SEARCH`, `PLAN`, ...) also parse in a code-runes
stream; they are reasoning steps and come back as not run.

## Output

`runes_batch` (and `code-runes run`) returns one header per rune line,
then that rune's result:

```text
>> [DEF:symbol=MAX_PARAMS:kind=const] (ok)
crates/rune-grammar/src/spec.rs:13: pub const MAX_PARAMS: u8 = 12;
>> [READ:span0=crates/rune-grammar/src/spec.rs#9-13] (ok)
== crates/rune-grammar/src/spec.rs#9-13 (516 lines)
9	/// Hard cap on `key=value` pairs in one op. Shared by every pack.
...
>> [EDIT:span=Cargo.toml#1-2:action=replace] (not-run)
write: not executed. Use your own edit tool at Cargo.toml#1-2 (replace).
>> [READ:span0=../x] (error)
invalid: span0: path must not contain ..
```

The status is `ok`, `error` or `not-run`. One bad line does not stop the
others. The CLI exits 1 when any line is an error.

## Config

Every limit has a default. To change them, put a CAISON file named
`code-runes.caison` at the working root, or pass `--config FILE`:

```text
@caison("1.0")
max_hits: 50
max_list: 200
max_read_lines: 400
max_file_bytes: 2097152
skip_dirs: ["target", "node_modules", "dist", "build", "__pycache__"]
```

## Orders

`code-runes order FILE` (MCP: `runes_from_order`) turns a CAISON document
with a `runes` array into a canonical stream. Each record names its intent
in `op` and its fields by record name (`steps`, not `step0`). Fields that
are not part of the grammar, such as `why` or `see`, are reported as
dropped. See `examples/order.caison`.

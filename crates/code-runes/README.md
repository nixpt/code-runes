# code-runes

Rune streams for coding agents. One MCP call carries several read-only code
lookups and returns all the results:

```text
[DEF:symbol=parse_line:kind=fn]
[REFS:symbol=MAX_PARAMS:scope=crates:max=20]
[READ:span0=crates/rune-grammar/src/spec.rs#1-20:span1=Cargo.toml]
[GREP:pattern=fn%20transition:glob=*.rs]
```

[Try the grammar in your browser](https://nixpt.github.io/code-runes/), no install needed.

Edits and test runs are never executed from a rune. `EDIT` and `TEST` name
the site or the targets; the agent does the work with its own tools.

## Install

```sh
cargo install code-runes
code-runes --help
```

`cargo install` puts the binary in `~/.cargo/bin`. MCP clients start it by
name, so that directory must be on the `PATH` the client sees, or use the
absolute path in the client's config.

## Use it from an agent

- Claude Code: `claude mcp add code-runes -- code-runes mcp`, or add the
  repository as a plugin marketplace.
- opencode: an `mcp` entry with `"command": ["code-runes", "mcp"]`.
- Any MCP client: run `code-runes mcp [--root DIR] [--config FILE]` as a
  stdio server. Tools: `runes_batch`, `runes_check`, `runes_spec`,
  `runes_from_order`, `runes_explain`, `runes_glyphs`, `runes_guide`.
- Remote clients: `code-runes mcp --http ADDR` serves the same tools over
  HTTP, without `runes_batch`. See
  `docs/DUET.md` in the repository.

Step-by-step setup, including what to do when opencode reports
`NotFound: ChildProcess.spawn`, is in
[docs/PLUGINS.md](https://github.com/nixpt/code-runes/blob/main/docs/PLUGINS.md).

## CLI

```text
code-runes run [--root DIR] [--config FILE] [STREAM|-]   run read-only runes
code-runes check [--max-runes N] [STREAM|-]              validate + lint + economy notes
code-runes spec [--json]                                 print the grammar
code-runes order FILE                                    CAISON order -> rune stream
code-runes glyphs [--full] [STREAM|-]                    glyph line, or the stream in glyph form
code-runes unglyph [STREAM|-]                            glyph form -> ASCII stream
code-runes explain [--json] [STREAM|-]                   runes -> plain English, one sentence per rune
code-runes envelope [FILE|-]                             check JSON Lines envelopes, say who sent what
code-runes translate [--context Q] [--json] [TEXT|-]     English -> runes via $CODE_RUNES_TRANSLATOR
code-runes hook prompt [--plain]                         UserPromptSubmit hook: runes, glyphs, gestures; English via a model
code-runes mcp [--root DIR] [--config FILE]              MCP server on stdio
code-runes mcp --http ADDR [--files]                     MCP server over HTTP; no file reads unless --files (loopback only)
```

## The code pack

| Rune | Role | Fields (canonical order; `[x]` optional) |
|------|------|-------------------------------------------|
| `READ` | read | `span0..` = `path` or `path#START-END` |
| `GREP` | read | `pattern` `[glob]` `[scope]` `[max]` |
| `DEF` | read | `symbol` `[kind]` `[scope]` |
| `REFS` | read | `symbol` `[scope]` `[max]` |
| `LIST` | read | `[scope]` `[glob]` `[depth]` `[max]` |
| `OUTLINE` | read | `path0..` |
| `EDIT` | write (not run) | `span` `action` = replace, insert or delete |
| `TEST` | shell (not run) | `runner` = cargo, pytest, npm, go or make; `target0..` |
| `WORK` | message | `ticket` `[repo]` `[done_when]` `file0..` |
| `REPORT` | message | `[ticket]` `[commit]` `[branch]` `[tests]` `[gate]` `file0..` |

Values are tokens: no spaces and none of `: = [ ]`; percent-escape when
needed (`%20`, `%3A`, `%3D`, `%5B`, `%5D`, `%25`). Full reference:
[docs/CODE-PACK.md](https://github.com/nixpt/code-runes/blob/main/docs/CODE-PACK.md).

## Safety

Only read-role runes execute. Paths stay inside the working root (`..`,
absolute paths and symlinks that leave the root are refused). No network,
no writes, no processes. (`mcp --http` listens on the address you give.) See
[docs/SECURITY.md](https://github.com/nixpt/code-runes/blob/main/docs/SECURITY.md).

## Library

The executor is also a library: `code_runes::run_stream(&Config::new(root), stream)`
returns one `OpResult` per line. The grammar is the
[`rune-grammar`](https://crates.io/crates/rune-grammar) crate.

## Minimum Rust version

1.75, checked in CI.

## License

MIT or Apache-2.0, at your option.

# Using code-runes from an agent

Every client below starts the same stdio MCP server, `code-runes mcp`, in
the project directory. It offers seven tools: `runes_batch`, `runes_check`,
`runes_spec`, `runes_from_order`, `runes_explain`, `runes_glyphs` and
`runes_guide`. For clients that connect by URL, such as Claude Duet and
claude.ai, see [DUET.md](DUET.md).

First install the binary:

```sh
cargo install code-runes        # from crates.io
cargo install --path crates/code-runes   # or from a checkout of this repo
```

Both put `code-runes` in `~/.cargo/bin`. A client finds the binary on the
`PATH` of the process that starts the server, which is not always your
shell's `PATH`. If a client cannot find it, give the absolute path instead
of `code-runes` (run `command -v code-runes` to get it).

## Claude Code

As a plugin, from this repository's marketplace manifest:

```text
/plugin marketplace add nixpt/code-runes
/plugin install code-runes@code-runes
```

(`/plugin marketplace add /path/to/code-runes` works for a local checkout.)
The plugin starts `code-runes mcp` and adds the `code-runes` skill, which
tells the model when a batch helps and how to write runes.

Without the plugin system, add only the server:

```sh
claude mcp add code-runes -- code-runes mcp
```

## opencode

1. Copy `opencode/opencode.json` to your project root, or merge its `mcp`
   and `instructions` entries into your existing config.
2. Copy `opencode/code-runes.md` to `.opencode/code-runes.md` in your
   project.
3. Check it: `opencode mcp list` should print `code-runes  connected`.

```json
{
  "$schema": "https://opencode.ai/config.json",
  "mcp": {
    "code-runes": {
      "type": "local",
      "command": ["code-runes", "mcp"],
      "enabled": true
    }
  },
  "instructions": [".opencode/code-runes.md"]
}
```

Checked with opencode 2.4.5 on Linux:

- With `code-runes` on the server's `PATH`, this config connects and the
  server reports its tools.
- opencode 2 runs MCP servers from its own server process (by default a
  background service), so the binary must be on that process's `PATH`. If
  it is not, `opencode mcp list` shows
  `failed: NotFound: ChildProcess.spawn (code-runes mcp)`. Fix it by
  putting the absolute path in `command`, for example
  `"command": ["/home/you/.cargo/bin/code-runes", "mcp"]`.
- opencode connects MCP servers lazily. The first `opencode mcp list` in a
  directory it has not opened yet can print `No MCP servers configured`;
  run it again.
- opencode 2 writes new entries as `"mcp": {"servers": {...}}` (that is
  what `opencode mcp add code-runes -- code-runes mcp` produces). It also
  reads the shape above, which older opencode versions use, so the shipped
  file works with both.

## Any other MCP client

Run the server over stdio:

```sh
code-runes mcp [--root DIR] [--config FILE]
```

`--root` defaults to the directory the client starts it in. Every path in
a rune is resolved inside that root. `--config` points at a CAISON config
(see [CODE-PACK.md](CODE-PACK.md#config)); without it,
`ROOT/code-runes.caison` is used if present.

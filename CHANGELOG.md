# Changelog

## Unreleased

### Added

- `code-runes mcp --http ADDR` serves MCP over HTTP, with no file access
  unless `--files` is given on a loopback address. See
  [docs/DUET.md](docs/DUET.md).
- The `runes_explain`, `runes_glyphs` and `runes_guide` tools, and the
  assistant pack.

### Security

- The HTTP server refuses to start on a non-loopback address without a
  non-blank `CODE_RUNES_HTTP_TOKEN` (exit 2). The Docker image therefore
  needs `-e CODE_RUNES_HTTP_TOKEN=...`.
- A batch is limited to 64 messages and a 4 MiB response; an empty batch is
  an invalid request (`-32600`).
- The `Bearer` scheme is matched in any case.

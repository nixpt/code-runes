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
- A request declaring a huge `Content-Length` no longer aborts the server:
  a length over 1 MiB is answered `413` before any of the body is read. The
  HTTP layer is now the crate's own, without `tiny_http`, whose 0.12 release
  allocates the whole unread length when it drops a request.
- `caison` 0.1.2: malformed orders no longer hang or abort the parser. A
  document with more than 1024 brackets is refused.
- The token is checked before the body is read; requests have a 10-second
  deadline, a 16 KiB head cap and at most 64 connections. The 4 MiB response
  cap also covers single replies.
- A token ending in `/` or containing `?` is refused at start.
- At most 4 requests are worked on at once, of the 64 connections open, and
  each keeps its place until its response is sent, within 10 seconds. A
  request still waiting at its deadline is answered `503`. `mcp --http` also
  keeps glibc to 4 allocation arenas.
- The MCP tools take at most 1000 runes per stream and 64 KiB per argument,
  over stdio too, and `runes_batch` stops once its output passes 4 MiB. Over
  HTTP a body with more than 10,000 arrays, objects and commas is refused
  before it is parsed. Measured (release, x86-64 Linux, hosted tools): 64
  connections sending the worst calls found, up to 1 MiB each, peak at
  83 MiB, and 64 slow readers of 2.7 MB responses at 86 MiB, both within a
  512 MiB limit.
- A CAISON order over 32 KiB is refused, also summed over a batch: parsing
  time grows with the square of a run of spaces (0.33 s at 32 KiB, 11.9 s at
  200 KB).

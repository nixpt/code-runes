# Security

code-runes lets a model read code. This page says what the server can and
cannot do, so you can decide where to run it.

## What runs

- Only read-role runes execute: `READ`, `GREP`, `DEF`, `REFS`, `LIST`,
  `OUTLINE`.
- `EDIT` and `TEST` are never executed. They come back as `not-run` with a
  pointer, and the agent has to use its own tools (and their permission
  prompts) to act on them.
- The server writes no files, starts no processes and opens no network
  connections. It speaks MCP over stdin and stdout, or over HTTP when
  started with `--http` (below).

## Over HTTP (`code-runes mcp --http ADDR`)

- By default the HTTP server has no `runes_batch` and no working root: it
  reads no files. Its tools only parse, check, explain and convert the text
  they are sent. This is the mode to put on the internet.
- `CODE_RUNES_HTTP_TOKEN` requires a token, as `Authorization: Bearer` on
  `/mcp` or in the path `/mcp/TOKEN`; it is compared in constant time.
  Without it, anyone who can reach the port can call the tools, so the
  server refuses to start on any address but loopback unless the token is
  set and not blank. A tunnel to a loopback port needs a token too.
- The `/mcp/TOKEN` form can land in proxy or platform logs.
- Request bodies over 1 MiB are refused, from the declared length before any
  of it is read. The request line and headers are capped at 16 KiB. A batch
  over 64 messages, or a response over 4 MiB, is refused.
- The token is checked before the body is read. A client has 10 seconds to
  send its request, and 64 connections are served at once; more get `503`.
  Only 4 are worked on at a time, each until its response is sent (10 seconds
  at most); one still waiting at its deadline gets `503`.
- A stream of more than 1000 runes or an argument over 64 KiB is refused,
  and so is a body with more than 10,000 arrays, objects and commas. With
  these, the worst load measured (release, x86-64 Linux, hosted tools, 64
  connections) stayed under 90 MiB. `runes_batch` (`--files`) was not
  measured.
- There is no per-client limit, so one client can fill those 64, even without
  the token and by sending nothing. `GET /` then answers `503` too, so a
  host's health check fails (`render.yaml` checks `/`). No slot is kept for
  health checks: the same silent connections would fill it, as the server
  cannot tell them apart before they send. Put a proxy in front if that
  matters.
- A CAISON order over 32 KiB is refused, also summed over a batch.
- `--files` adds `runes_batch`, with the rules below. The server then
  starts only on a loopback address, and refuses any request whose
  `Origin` is not a page on this machine, so a web page you visit cannot
  read your files through it (DNS rebinding). Never expose it beyond the
  machine.

## Translation (`translate` and the prompt hook)

These are separate from the MCP server. `translate` and the hook's English
path run nothing until `CODE_RUNES_TRANSLATOR` is set. Without it, the hook
only reads what needs no model (runes, typed stand-ins and lone gestures),
reading the transcript's last assistant message for a short reply; it starts
no process. `CODE_RUNES_HOOK=off` turns the hook off entirely.

- They run exactly one program: the command line in `CODE_RUNES_TRANSLATOR`,
  through `sh -c`, with the prompt on stdin. The user sets it; code-runes
  never chooses or downloads a model.
- What goes to that command is the grammar, the conventions, six fixed
  examples, the user's message and, for a short reply, the last question
  from the Claude Code transcript. Nothing else from the project.
- The reply is only parsed and checked. Runes in it are never executed, by
  `translate` or by the hook. The same holds for a gesture: 👍 is added to
  the context as "yes, the answer to <question>"; the hook acts on nothing.
- The hook prints context and always exits 0. If the command fails, hangs
  past `CODE_RUNES_TRANSLATOR_TIMEOUT` (default 12 s, killed after) or
  returns no valid runes, the message goes through unchanged.

## What it can read

- Every path is resolved inside the working root (`--root`, default the
  directory the client starts the server in). The grammar refuses `..`
  and absolute paths; after resolving, a path whose canonical form is
  outside the root is refused, so a symlink cannot lead out.
- Directory walks (`GREP`, `DEF`, `REFS`, `LIST`) do not follow symlinks
  and skip hidden files and directories (`.git`, `.env`, ...) and
  `target`, `node_modules`, `dist`, `build`, `__pycache__`.
- Files over 2 MiB and files that are not UTF-8 are skipped by searches
  and refused by `READ`.
- Hidden files are not skipped when named directly: `READ` of `.env` or
  `.git/config` returns it. Inside the root, anything the server's user can
  read is readable through `READ`. Do not start the server with a root
  that holds secrets you would not paste into the model yourself.

## Resource limits

- At most 12 params per rune, 96 bytes per code-pack value.
- `max` is capped at 1000 hits, `depth` at 64, unranged `READ` at 400
  lines; the defaults are lower and can be changed in `code-runes.caison`.
- `GREP` patterns use the Rust `regex` crate, which runs in linear time
  (no catastrophic backtracking).

## Reporting a problem

Please report a vulnerability privately through GitHub's private
vulnerability reporting on <https://github.com/nixpt/code-runes>
(Security tab, "Report a vulnerability") rather than in a public issue.

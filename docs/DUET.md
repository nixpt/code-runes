# code-runes in Claude Duet (and other remote MCP clients)

Claude Duet, like claude.ai, reaches tools through **remote MCP servers**,
added as a custom connector by URL. It cannot start `code-runes mcp` on
your laptop the way Claude Code does. So code-runes ships a second
transport: `code-runes mcp --http ADDR` serves the same server over MCP's
Streamable HTTP transport, at `/mcp`.

## What the connector offers

Served over HTTP, code-runes uses the **hosted profile**: every tool except
`runes_batch`. It reads no files, starts no processes and opens no network
connections, so it is safe to put on the internet.

| Tool | What it does |
|---|---|
| `runes_check` | Validate and lint a stream; canonical forms, economy notes. Takes ASCII or glyph form. |
| `runes_explain` | One plain-English sentence per rune, for a person to read. |
| `runes_glyphs` | ASCII to glyph form (`to=glyphs`), a one-line glyph picture (`to=line`), or glyphs back to ASCII (`to=ascii`). |
| `runes_guide` | The wire rules and the packs loaded; `pack=NAME` for one pack's intents in full. |
| `runes_spec` | The whole grammar as JSON. |
| `runes_from_order` | A CAISON order's `runes` array as a stream. |

The coding lookups (`READ`, `GREP`, `DEF`, ...) need your code on disk, so
they stay with Claude Code and the stdio server. The code pack's runes still
check and explain over HTTP; they just don't run.

## What it is for outside coding

The core intents (`PLAN`, `VERIFY`, `COMPARE`, `ASK`, ...) and the domain
packs are not about code:

- **The assistant pack** (`packs/assistant.json`): `TASK`, `REMIND`, `MEET`,
  `DRAFT`, `SCHEDULE`, `DONE`. Ask in runes from the
  [rune keyboard](https://nixpt.github.io/code-runes/keyboard.html) on your
  phone (with **Load a pack**), or ask Claude to keep a running record of your asks as runes, and
  `runes_explain` reads them back in plain English.
- **The swarm pack** (`packs/swarm.json`): `SUBTASK`, `HANDOFF`, `BLOCKED`,
  `NEED`, for agents sharing a plan. See
  [packs/swarm/README.md](../packs/swarm/README.md).
- **The other packs**: travel, cafe, books, helpdesk, ops, sales and
  warehouse, each a typed vocabulary for its field. Typed fields catch
  mistakes a sentence would hide: `on=2027-02-30` fails the check.
- **Glyph streams**: a person who reads glyphs, or types them on the
  keyboard, gets the same checked meaning as the ASCII form.

Write runes (`REMIND`, `MEET`, `DRAFT`, `BOOK`) are never run from a rune.
They name the work; Claude does it with its own connectors and asks you
first, as it would for any plain-English ask.

## Run it locally

```sh
cargo install --path crates/code-runes   # or: cargo install code-runes, once released
CODE_RUNES_PACKS=packs/assistant.json:packs/travel.json \
  code-runes mcp --http 127.0.0.1:8787
# code-runes: MCP over HTTP at http://127.0.0.1:8787/mcp (hosted tools)
```

Check it with any MCP client, or by hand:

```sh
curl -s http://127.0.0.1:8787/mcp -H 'Content-Type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"runes_explain","arguments":{"stream":"[REMIND:what=call the dentist:on=2027-01-04:at=0900]"}}}'
```

## Put it where Duet can reach it

Duet connects from the internet, so the server needs a public **HTTPS**
URL. Any of these work:

- **Render**, with the Blueprint in `render.yaml` (steps [below](#render)).
- **Another container host** (Fly.io, Railway, Cloud Run, a VPS): build
  the `Dockerfile` at the repository root. It serves every domain pack and
  listens on `$PORT` (default 8080). The host's HTTPS front end gives the
  URL.

  ```sh
  docker build -t code-runes .
  docker run -p 8080:8080 -e CODE_RUNES_HTTP_TOKEN="$(openssl rand -hex 24)" code-runes
  ```

  The image listens on `0.0.0.0`, so it needs `CODE_RUNES_HTTP_TOKEN`:
  without it the server exits with status 2.

- **Your laptop, through a tunnel** (for trying it): run the server on
  `127.0.0.1:8787` as above, **with `CODE_RUNES_HTTP_TOKEN` set** to a long
  random string (a loopback server starts without one, and the tunnel would
  then let anyone in), then expose it, for example with
  `cloudflared tunnel --url http://127.0.0.1:8787`. It works only while
  the laptop is awake.

## Render

`render.yaml` describes one free Docker web service that serves every
domain pack, with a random token made for you.

1. Merge this branch into `main` (or pick the branch in step 3).
2. On <https://dashboard.render.com>, choose **New > Blueprint**, connect
   GitHub if asked, and pick the `code-runes` repository.
3. Render reads `render.yaml` and shows one service, `code-runes`, on the
   free plan. Choose **Deploy Blueprint**. The first build compiles the
   Rust binary and takes a few minutes.
4. Open the service. Its address is at the top, such as
   `https://code-runes.onrender.com`. Under **Environment**, reveal
   `CODE_RUNES_HTTP_TOKEN` and copy it.
5. The connector URL is the address, then `/mcp/`, then the token:
   `https://code-runes.onrender.com/mcp/TOKEN`.

A free service sleeps after a while with no requests, and the next call
waits for it to start again (up to about a minute). A paid instance stays
awake. Each push to the branch redeploys it.

## The token

The hosted tools hold no secrets, but a public URL is open to anyone who
finds it. So a server on any address but loopback starts only with
`CODE_RUNES_HTTP_TOKEN` set (not blank). Set it to a long random string, and
the server then wants either:

- `Authorization: Bearer TOKEN` on requests to `/mcp`, or
- the URL `/mcp/TOKEN`, for clients that take only a URL, such as a custom
  connector.

Any other path answers 404. Treat the URL with the token in it as a
password: anyone with it can call the tools. The `/mcp/TOKEN` form puts the
token in the URL, so it can land in the logs of a proxy or hosting platform.
Use the header where the client can send one, and change the token if such
logs are exposed.

A batch holds at most 64 messages and a response at most 4 MiB. A token may
not end with `/` or contain `?`: the server refuses to start with one.

## Add it to Claude Duet

1. In Duet, open **Settings > Plugins** (or **Connections**), and choose
   **Add custom connector**.
2. Name it `runes` and give the URL: `https://YOUR-HOST/mcp/TOKEN`.
3. Ask Duet something that uses it, for example:
   - "Explain this: `[MEET:who0=Priya:who1=Sam:about=Q1 roadmap:on=2027-01-06:at=1400:minutes=30]`"
   - "Write my to-dos for this week as assistant-pack runes and check them."
   - "Show that plan as glyphs."

## Serving your files over HTTP (local only)

`code-runes mcp --http 127.0.0.1:8787 --files [--root DIR]` adds
`runes_batch`, with the same root and limits as the stdio server. It starts
only on a loopback address, and refuses any request a browser page on
another origin makes, so a web page cannot read your files through it. Do
not tunnel it to the internet.

---
name: runes
description: "Runes mode and decoding: `/code-runes:runes on` makes this agent and every subagent it starts speak runes, `off` returns to plain language, `status` says which; `explain STREAM` decodes a rune stream into plain English."
argument-hint: "on | off | status | explain [STREAM]"
disable-model-invocation: true
allowed-tools: Bash(code-runes mode:*), Bash(code-runes explain:*)
---

# /code-runes:runes

The user ran `/code-runes:runes` with: `$ARGUMENTS`

Do exactly one of these, by the first word of the arguments.

## `on`, `off`, `status` (or nothing, which means `status`)

Run `code-runes mode on`, `code-runes mode off` or `code-runes mode status` and
tell the user the line it prints, in one sentence.

- **on**: runes mode is a per-user switch read by the code-runes hooks. From this
  reply on, write your replies, reports and every subagent brief as rune streams
  in code-runes' grammar (the speaking-runes skill), and ask subagents to report
  in runes. Each new subagent is also told so by the `SubagentStart` hook.
  Code, commands, paths and quoted output stay verbatim.
- **off**: from this reply on, write plain language again. Subagents you start
  are no longer told to speak runes.
- If the line says `set by CODE_RUNES_MODE`, tell the user that variable
  overrides the switch in this environment.

## `explain [STREAM]`

Decode a rune stream into plain English, one sentence per rune. The stream is
everything after `explain`. If it is empty, use the last rune stream in this
conversation (yours or another agent's); if there is none, ask for one.

Pass the stream on stdin through a quoted heredoc, never on the command line
(runes are full of brackets, colons and quotes):

```sh
code-runes explain <<'RUNES'
[SEARCH:target=build_status]
RUNES
```

Glyph forms work too. Show the user the output as it is, in plain English,
even when runes mode is on: explaining is the point. If the command reports an
error, show the line it names and what is wrong.

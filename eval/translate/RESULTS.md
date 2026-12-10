# English to runes: results

Measured 2026-12-10 on the 55 cases in `cases.jsonl`, graded by the rule in
[README.md](README.md) with `grade.py`. Each arm saw only the request (and,
for a short reply, the question it answers); no case was in any prompt.

| Arm | Pass | Human (40) | Brief (15) | Code-answer cases (16) | Valid streams |
|---|---:|---:|---:|---:|---:|
| Keyword rules | 13 | 6 | 7 | 1 | 25 |
| SmolLM2-360M, grammar-confined (the demo page) | 7 | 5 | 2 | 7 | 43 |
| Claude Haiku 5.5 | 48 | 38 | 10 | 12 | 52 |
| Claude Haiku 5.5, one retry on a checker error | **50** | **38** | **12** | **14** | **54** |

"Code-answer cases" are those where an accepted answer uses only code-pack
runes; it is the fair subset for the demo model, which is confined to the
code pack.

## The arms

- **Keyword rules**: a deterministic translator that matches verbs to the 11
  core intents (an earlier private prototype; not published here). It found
  no intent for 31 of the 55 requests ("merge 224 and 225", "what's the
  status?") and once wrote an invalid rune (a `:` inside a PLAN goal).
- **SmolLM2-360M, confined**: the in-browser demo (`site/`), run headless
  with `site/run-tasks.mjs`, greedy, at most 64 tokens and 3 runes. Its
  prompt and mask cover only the code pack, so it cannot answer a core case.
  Its 12 invalid streams are repetition loops that hit the token budget
  mid-rune: confinement keeps every token legal but does not make a rune end.
- **Claude Haiku 5.5**: `prompt.md` (the grammar from `code-runes spec`, the
  allowed values, the conventions from README.md and six examples that are
  not cases), one fresh one-turn call per case through a headless agent CLI,
  no tools (`run_command.py`). Every reply was rune lines only.
  - Median 6.3 s per case and 44 output tokens. About 7.7k input tokens, of
    which about 4.3k was that CLI's own system prompt; a direct API call
    would send about 3k.
- **One retry**: for an invalid reply, the checker's error is sent back once
  with the request. 2 of the 3 invalid replies were fixed; the third kept
  inventing a key.

## What failed for Haiku

| Case | Got | Why it failed |
|---|---|---|
| h05 "diff the two branches" | `EXECUTE` | read as an action, not COMPARE |
| h34 "go with your recommendation" | `task=converge_the_engine_not_the_glyphs` | named the option's content, not "option a" |
| b01 gate + report READY | `REPORT:Message=...` | invented key, kept after retry |
| b05 "Do not merge; open a PR and wait" | `PLAN` | a plan of two steps, not the accepted EXECUTE |
| b12 insert at line 35 | `span=src/lib.rs#35` | a span must be `#35-35`; the grammar could accept `#35` |

## Conclusion

A hosted model, checked by the grammar and retried once with the checker's
error, gets the intent right on 38 of 40 short human requests. Keyword rules
and the 360M demo model do not. A translator for real use should be: model ->
`code-runes check` -> one retry -> fall back to `ASK` when still invalid.

## Reproduce

```sh
python3 run_command.py runs/mine.jsonl -- <command that reads a prompt on stdin>
python3 grade.py runs/mine.jsonl
```

`runs/` holds every arm's replies (`id`, `runes`, and tokens and time where
recorded).

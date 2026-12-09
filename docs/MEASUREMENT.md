# Measured: plain tool calls vs one code-runes batch

Three real lookup tasks in this repository, run with `python3 docs/measure.py . <path-to-code-runes>`.

- **Plain** emulates an agent harness: `Grep` returns `path:line:text`, `Glob`
  returns paths, `Read` returns numbered lines (the whole file, or an
  offset/limit window for a targeted read). One tool use = one call.
- **code-runes** sends `runes_batch` calls to the real MCP server over stdio.
- **bytes** = request arguments (JSON) + response text. **~tokens** = bytes / 4,
  a rough estimate, not a tokenizer count.
- **files** = files whose content (whole, span or outline) came back.

| Task | Mode | Calls | Files | Bytes | ~Tokens |
|------|------|------:|------:|------:|--------:|
| T1 `MAX_PARAMS`: definition and every enforcement site | plain, whole-file reads | 5 | 4 | 74817 | 18704 |
| | plain, targeted reads | 13 | 4 | 9660 | 2415 |
| | **code-runes batch** | **2** | 4 | 9766 | 2442 |
| T2 How `EDIT`/`TEST` runes are handled, and their tests | plain, whole-file reads | 3 | 2 | 27474 | 6868 |
| | plain, targeted reads | 4 | 2 | 3753 | 938 |
| | **code-runes batch** | **2** | 2 | 3666 | 916 |
| T3 Outline the grammar crate and read the `CODE` table | plain, whole-file reads | 5 | 4 | 73615 | 18404 |
| | plain, targeted reads | 3 | 1 | 15980 | 3995 |
| | **code-runes batch** | **3** | 4 | 10930 | 2732 |

Totals over the three tasks:

| Mode | Calls | Bytes | ~Tokens |
|------|------:|------:|--------:|
| plain, whole-file reads | 13 | 175906 | 43976 |
| plain, targeted reads | 20 | 29393 | 7348 |
| code-runes batch | 7 | 24362 | 6090 |

## What this shows, and what it does not

- **Calls.** The batch needs 7 calls against 13 (whole-file) or 20
  (targeted). Each task is two-phase (locate, then read), and the batch
  does each phase in one call however many files are involved.
- **Bytes.** Against whole-file reads the batch returns about 7x less.
  Against an agent that already reads targeted windows, bytes are about
  the same for T1/T2 (same spans, different framing); T3 is smaller
  because `OUTLINE` replaces a grep over every definition line.
- Plain "targeted" T1 pays 13 calls because there are 12 separate hit
  windows; a careful agent would merge some, so real numbers sit between
  the two plain rows.
- Not measured: wall-clock time, model-side reasoning tokens, or accuracy
  of an agent choosing the runes itself. These are scripted lookups on one
  small repository, not a benchmark over many codebases.

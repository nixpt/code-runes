# English to runes: the test set

`cases.jsonl` holds 55 requests in English, each with what a correct
translation into runes looks like. It is written before any translator is
measured against it, so it judges translators rather than describing one.

- `h01`..`h40` (`"source":"human"`): short requests of the kind a person
  types to a coding agent, paraphrased from real messages with every
  project, agent and machine name replaced.
- `b01`..`b15` (`"source":"brief"`): sentences in the style of the Markdown
  briefs and reports that agents send each other.

## A case

```json
{"id":"h28","source":"human","text":"is the gate green on PR 47?",
 "reference":"[VERIFY:claim=gate_green_on_pr_47]",
 "intents":[["VERIFY"],["ASK"]],"must":["47"]}
```

- `text`: the request.
- `context` (optional): the question the request answers. A bare "yes"
  means the thing it says yes to.
- `reference`: one correct translation. It is valid and canonical in the
  core and code packs.
- `intents`: every accepted intent sequence, in order. More than one
  sequence is listed when the request honestly reads more than one way
  (`h24`, "check this project").
- `must`: terms the translation has to keep.
- `note` (optional): why the case is shaped the way it is.

## Grading

A translation passes a case when all three hold:

1. every line parses in the core and code packs, and there is at least one;
2. its intent sequence equals one of `intents`;
3. every `must` term appears in some value. Values are percent-decoded,
   and both sides are compared lowercased with `_` read as a space.

Lint notes do not fail a case; they are reported separately.
`grade.py RUNS.jsonl` applies the rule; `run_command.py` runs a translator
over every case. Measured results are in [RESULTS.md](RESULTS.md).
`crates/code-runes/tests/translate_cases.rs` checks that every reference
passes its own case, and that the rule rejects wrong answers.

## Swarm pack cases

`swarm.jsonl` holds 8 more (`s01`..`s08`, `"source":"brief"`) for the
[swarm pack](../../packs/swarm/README.md), in the same shape and graded by
the same rule in the core, code and swarm packs. No translator has been
measured on them yet. From the repository root:

```sh
eval/translate/run_command.py /tmp/swarm.jsonl --cases eval/translate/swarm.jsonl \
  --prompt eval/translate/prompt-swarm.md -- claude -p --model haiku
CODE_RUNES_PACKS=packs/swarm.json eval/translate/grade.py /tmp/swarm.jsonl \
  --cases eval/translate/swarm.jsonl
```

## Conventions the cases follow

- An action to carry out (merge, close, rebuild, send, pause) is `EXECUTE`
  with `async=false`. Running tests is `TEST`, an edit site is `EDIT`.
- A question asked directly is `ASK`. A request to look at a state is
  `REFLECT` (`subject`, `question`). A yes-or-no claim to check is `VERIFY`.
- Code lookups use the code pack: `DEF` for a definition, `REFS` for uses,
  `GREP` for a text pattern, `READ` for files or line spans, `LIST` and
  `OUTLINE` for structure.
- Steps in order are `PLAN`; two or more things weighed against each other
  are `COMPARE`; condensing is `SUMMARIZE`; retrieving what was stored is
  `RECALL`; writing something new is `CREATE`.
- A work order is `WORK`, a report of finished work is `REPORT`.
- The core has no intent for storing a memory; `h26` writes it as `CREATE`
  of a note. Proposing a 12th intent for it is out of scope here.

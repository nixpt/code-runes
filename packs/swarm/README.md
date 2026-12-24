# Swarm pack

Coordination between agents: an orchestrator fans a plan out to sub-agents,
and they hand work back. Code, diffs and reports stay in files; the runes
point to them.

## Runes

All four are `message` runes: none is ever run.

| Rune | Fields (canonical order; `[x]` optional, `x0..` a list) | Means |
|---|---|---|
| `SUBTASK` | `task` `role` `[after0..]` `done_when` | One plan line: a task, who takes it, the tasks it waits for, and when it is done |
| `HANDOFF` | `task` `status` `[out0..]` `[note]` | A finished task's result |
| `BLOCKED` | `task` `reason` `[detail]` | A task cannot go on |
| `NEED` | `task` `input` `source` | The task is missing an input; `source` is the task, file or agent it should come from |

`PLAN` (core) stays the ordered list of steps in one agent's head. `SUBTASK`
is for a plan shared between agents, where each line needs an id, a role and
its dependencies.

## Canonical form

A rune is `[INTENT:key=value:...]` with the fields in the order above and
list items numbered from 0 with no gaps. The grammar enforces:

- `task` and each `after`: capital letters and digits, 1 to 12 (`T1`, `R2D`);
- `role`: `research`, `implement`, `test`, `review`, `document`, `integrate`;
- `status`: `done`, `failed`;
- `reason`: `missing_input`, `failed_dependency`, `no_access`, `tool_error`,
  `conflict`, `out_of_scope`, `needs_decision`, `over_budget`;
- each `out`: `path` or `path#START-END`, relative, no `..`.

Values are tokens of up to 96 bytes with no spaces: write `%20` for a space,
`%3A` for `:`, `%3D` for `=`.

The grammar checks one rune at a time. That a task id exists, that `after`
has no cycle, and that an output file is there are for the orchestrator to
check.

## No DONE here

The [assistant pack](../assistant/README.md) owns `DONE`, and the two packs
load together. A finished task is `HANDOFF` with `status=done`; a failed one
is `HANDOFF` with `status=failed`.

    code-runes explain --pack packs/swarm.json < packs/swarm.runes

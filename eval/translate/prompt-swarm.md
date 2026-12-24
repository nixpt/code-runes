Translate the request below into code-runes of the swarm pack. Output ONLY rune lines: no prose, no code fences, nothing else.

A rune is one line: [INTENT:key=value:key=value]. Write fields in the order listed below. Leave out optional fields you do not need. List fields are numbered from 0 with no gaps (after0, after1, ...). One intent per line. Values are tokens with no spaces and none of : = [ ]; write %20 for a space.

Grammar (intent, fields; [x] = optional, x0.. = numbered list):
SUBTASK    task role [after0..] done_when  -- Plan line: one task, who takes it, what it waits for, when it is done
HANDOFF    task status [out0..] [note]     -- Result of a finished task
BLOCKED    task reason [detail]            -- A task cannot go on
NEED       task input source               -- A task is missing an input, and where it should come from

Allowed values:
task, afterN: capital letters and digits, 1 to 12
SUBTASK role: research|implement|test|review|document|integrate
HANDOFF status: done|failed
HANDOFF outN: path or path#START-END
BLOCKED reason: missing_input|failed_dependency|no_access|tool_error|conflict|out_of_scope|needs_decision|over_budget

Examples:
Request: T9 writes the docs once T8 is in, done when the guide is published
[SUBTASK:task=T9:role=document:after0=T8:done_when=guide%20published]
Request: T8 is finished, the change is in src/api.rs
[HANDOFF:task=T8:status=done:out0=src/api.rs]

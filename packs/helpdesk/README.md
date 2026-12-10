# Helpdesk pack

A small domain pack for a support team's ticket queue. Data is synthetic
JSON Lines in `data/tickets.jsonl` (fake customers like `C1001`, no real
people or contact details).

## Runes

- `TIXFIND` (read): find tickets by `status`, `priority`, and/or `customer`.
- `TIXSHOW` (read): show one ticket's details and full history by `ticket` id.
- `TIXQUEUE` (read): summarise the queue with counts by status and by
  priority, plus the oldest open ticket.
- `TIXROW` (message): result rune for one ticket summary (id, customer,
  subject, status, priority, created, updated).
- `TIXCOUNT` (message): result rune for one queue count (`by` status/priority,
  group `name`, `count`).
- `TIXLOG` (message): result rune for one ticket history event (at, actor,
  kind, note).
- `TIXACT` (write): names an action on a ticket (`reply`, `status`, or
  `escalate`) with optional status/priority/message. Never run by the tool;
  a person or audited system carries it out.

## Tool access

- Reads local files only: `packs/helpdesk/data/tickets.jsonl`.
- No network, no database, no shell commands.
- Write actions (`TIXACT`) are reported to stderr as "not run" and produce no
  stdout rune.

## Run

```sh
CR=/path/to/code-runes
$CR check --pack packs/helpdesk.json < packs/helpdesk.runes
cd packs/helpdesk && PYTHONPATH=.. python3 tool.py < requests.runes
CODE_RUNES=$CR sh packs/check-tool.sh helpdesk
```

## Limits

- Read-only over the bundled sample data; no live ticket system.
- `TIXFIND` filters are exact matches (AND when combined); no text search.
- No pagination, assignment, or SLA tracking.
- Queue summary always reports all status/priority buckets and the oldest open
  ticket; it does not accept filters.

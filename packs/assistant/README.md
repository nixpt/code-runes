# Assistant pack

Everyday asks for a personal assistant: to-dos, reminders, meetings,
drafts and the calendar. It is the pack the hosted server
([docs/DUET.md](../../docs/DUET.md)) is built around: a chat assistant
writes these runes as a short, checked record of what you asked for, and
explains them back to you in plain English.

## Runes

- `TASK` (message): a to-do, with whose it is (`me`, `assistant`, `other`),
  a due date, a priority and who it is for.
- `REMIND` (write): a reminder on a date, at a time, optionally repeating.
- `MEET` (write): people to meet (`who0..`), what about, and optionally the
  date, time, length in minutes and place.
- `DRAFT` (write): a message for a person to send: to whom, by which
  channel (`email`, `chat`, `text`, `letter`), about what, in what tone,
  by when.
- `SCHEDULE` (read): the calendar from one date, optionally until another,
  optionally for one person.
- `DONE` (message): a to-do is finished, with what came of it.

## Nothing runs from a rune

This pack has no `tool.py`. `REMIND`, `MEET` and `DRAFT` are write runes:
they name the work and are never run from a rune. The assistant that reads
them does the work with its own tools (its calendar, its mail), with the
same confirmations it would ask for anyway. `SCHEDULE` is answered the same
way, from whatever calendar the assistant can already see.

    code-runes explain --pack packs/assistant.json < packs/assistant.runes

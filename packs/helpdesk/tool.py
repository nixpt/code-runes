#!/usr/bin/env python3
"""Helpdesk pack tool: reads request runes on stdin, prints result runes on stdout."""

import json
import os
import sys

from runes import Pack, note

HERE = os.path.dirname(os.path.abspath(__file__))
DATA = os.path.join(HERE, "data", "tickets.jsonl")
STATUS_ORDER = ["open", "pending", "resolved", "closed"]
PRIORITY_ORDER = ["low", "medium", "high", "urgent"]


def load_tickets():
    tickets = []
    with open(DATA, encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line:
                tickets.append(json.loads(line))
    return tickets


def row(pack, t):
    return pack.rune(
        "TIXROW",
        ticket=t["id"],
        customer=t["customer"],
        subject=t["subject"],
        status=t["status"],
        priority=t["priority"],
        created=t["created"],
        updated=t.get("updated"),
    )


def handle_find(pack, f, tickets):
    status = f.get("status")
    priority = f.get("priority")
    customer = f.get("customer")
    matches = []
    for t in tickets:
        if status and t["status"] != status:
            continue
        if priority and t["priority"] != priority:
            continue
        if customer and t["customer"] != customer:
            continue
        matches.append(t)
    matches.sort(key=lambda t: (t["created"], t["id"]))
    for t in matches:
        print(row(pack, t))
    if not matches:
        note("no tickets matched")


def handle_show(pack, f, tickets):
    ticket = f.get("ticket")
    found = None
    for t in tickets:
        if t["id"] == ticket:
            found = t
            break
    if not found:
        note(f"ticket not found: {ticket}")
        return
    print(row(pack, found))
    for ev in found.get("history", []):
        print(pack.rune(
            "TIXLOG",
            ticket=found["id"],
            at=ev["at"],
            actor=ev["actor"],
            kind=ev["kind"],
            note=ev["note"],
        ))


def handle_queue(pack, f, tickets):
    by_status = {s: 0 for s in STATUS_ORDER}
    by_priority = {p: 0 for p in PRIORITY_ORDER}
    for t in tickets:
        by_status[t["status"]] = by_status.get(t["status"], 0) + 1
        by_priority[t["priority"]] = by_priority.get(t["priority"], 0) + 1
    for s in STATUS_ORDER:
        print(pack.rune("TIXCOUNT", by="status", name=s, count=by_status.get(s, 0)))
    for p in PRIORITY_ORDER:
        print(pack.rune("TIXCOUNT", by="priority", name=p, count=by_priority.get(p, 0)))
    open_tickets = [t for t in tickets if t["status"] == "open"]
    open_tickets.sort(key=lambda t: (t["created"], t["id"]))
    if open_tickets:
        oldest = open_tickets[0]
        print(row(pack, oldest))
        note(f"oldest open ticket: {oldest['id']}")


def handle_act(pack, f):
    ticket = f.get("ticket", "?")
    action = f.get("action", "?")
    if action == "reply":
        note(f"not run: reply to {ticket} (draft only): {f.get('message', '')}")
    elif action == "status":
        note(f"not run: change status of {ticket} to {f.get('status', '?')}: {f.get('message', '')}")
    elif action == "escalate":
        note(f"not run: escalate {ticket} to priority {f.get('priority', '?')}: {f.get('message', '')}")
    else:
        note(f"not run: action {action} for {ticket}")


def main():
    pack = Pack.load(os.path.join(HERE, "..", "helpdesk.json"))
    tickets = load_tickets()
    for intent, f in pack.requests(sys.stdin):
        if intent == "TIXFIND":
            handle_find(pack, f, tickets)
        elif intent == "TIXSHOW":
            handle_show(pack, f, tickets)
        elif intent == "TIXQUEUE":
            handle_queue(pack, f, tickets)
        elif intent == "TIXACT":
            handle_act(pack, f)
        else:
            note(f"unknown intent: {intent}")


if __name__ == "__main__":
    main()

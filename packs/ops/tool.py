#!/usr/bin/env python3
"""Answer ops runes on stdin with typed OPSFINDING runes on stdout.

Sample mode is the default so `check-tool.sh` is deterministic; pass
--sample explicitly for the same thing, or --live to run the allowlisted
read-only commands on this machine. Nothing here changes the system.
"""

import argparse
import json
import os
import re
import subprocess
import sys

from runes import Pack, note

DATA = os.path.join(os.path.dirname(os.path.abspath(__file__)), "data")
UNIT_SAFE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9@._:-]{0,63}$")
LEVELS = ["emerg", "alert", "crit", "err", "warning", "notice", "info", "debug"]
RANK = {name: i for i, name in enumerate(LEVELS)}
TIMEOUT = 5


# ------------------------------------------------------------------ input

def read_sample(name):
    path = os.path.join(DATA, name)
    with open(path, encoding="utf-8") as f:
        return f.read()


def read_json(name):
    return json.loads(read_sample(name))


def run(argv, ok_codes=(0,)):
    """Run one fixed, read-only command; return stdout or None."""
    try:
        p = subprocess.run(
            argv, capture_output=True, text=True, timeout=TIMEOUT, check=False
        )
    except (OSError, subprocess.TimeoutExpired) as exc:
        note("ops: could not run", argv[0] + ":", exc)
        return None
    if p.returncode not in ok_codes:
        note("ops:", " ".join(argv), "exited", p.returncode)
        return None
    return p.stdout


# ---------------------------------------------------------------- helpers

def emit(pack, check, target, state, **extra):
    print(pack.rune("OPSFINDING", check=check, target=target, state=state, **extra))


def disk_findings(pack, fields, live):
    mount = fields.get("mount")
    warn_at = int(fields.get("warn_at", 85))
    text = run(["df", "-P"]) if live else read_sample("df.txt")
    if text is None:
        emit(pack, "disk", mount or "all", "unknown", detail="df did not answer")
        return
    found = 0
    for line in text.splitlines()[1:]:
        parts = line.split(None, 5)
        if len(parts) < 6:
            continue
        _fs, blocks, used, avail, capacity, where = parts
        if mount and where != mount:
            continue
        found += 1
        try:
            percent = int(capacity.rstrip("%"))
            total = int(blocks)
            free = int(avail)
        except ValueError:
            emit(pack, "disk", where, "unknown", detail="unreadable df row")
            continue
        state = "crit" if percent >= 95 else "warn" if percent >= warn_at else "ok"
        detail = "%.1fG free of %.1fG" % (free / 1048576.0, total / 1048576.0)
        emit(pack, "disk", where, state, percent=percent, detail=detail)
    if not found:
        note("ops: no disk row matched", mount or "all filesystems")


def load_findings(pack, fields, live):
    text = run(["uptime"]) if live else read_sample("uptime.txt")
    if text is None:
        emit(pack, "load", "machine", "unknown", detail="uptime did not answer")
        return
    m = re.search(r"load averages?:\s*([0-9.]+)[, ]+([0-9.]+)[, ]+([0-9.]+)", text)
    if not m:
        note("ops: could not read load average")
        emit(pack, "load", "machine", "unknown", detail="unreadable uptime")
        return
    values = {"one": m.group(1), "five": m.group(2), "fifteen": m.group(3)}
    wanted = [fields["window"]] if fields.get("window") else ["one", "five", "fifteen"]
    for window in wanted:
        emit(pack, "load", window, "ok", detail=values[window])
    if not fields.get("window"):
        up = re.search(r"\bup\s+(.+?),\s+\d+\s+users?,\s+load averages?:", text)
        if up:
            detail = "up " + re.sub(r"\s+", " ", up.group(1)).strip().replace(":", ".")
            emit(pack, "load", "uptime", "ok", detail=detail)


def service_findings(pack, fields, live):
    unit = fields.get("unit", "")
    if not UNIT_SAFE.match(unit):
        note("ops: refused unsafe unit name", repr(unit))
        emit(pack, "service", "rejected", "unknown", detail="unsafe unit name")
        return
    if live:
        text = run(["systemctl", "is-active", unit], ok_codes=(0, 3, 4))
        raw = (text or "").strip().splitlines()
        state = raw[0] if raw else "unknown"
    else:
        state = read_json("services.json").get(unit, "unknown")
    if state not in ("active", "inactive", "failed"):
        state = "unknown"
    emit(pack, "service", unit, state, detail="" if state != "unknown" else "no such unit")


def log_findings(pack, fields, live):
    unit = fields.get("unit", "")
    if not UNIT_SAFE.match(unit):
        note("ops: refused unsafe unit name", repr(unit))
        emit(pack, "logs", "rejected", "unknown", detail="unsafe unit name")
        return
    lines = max(1, min(int(fields.get("lines", 20)), 200))
    level = fields.get("level")
    if level and level not in RANK:
        note("ops: refused unknown log level", repr(level))
        emit(pack, "logs", unit, "unknown", detail="unsafe log level")
        return
    if live:
        argv = ["journalctl", "-u", unit, "-n", str(lines), "--no-pager"]
        if level:
            argv += ["-p", level]
        text = run(argv)
        if text is None:
            emit(pack, "logs", unit, "unknown", detail="journalctl did not answer")
            return
        rows = [line for line in text.splitlines() if not line.startswith("-- ")]
        if not rows:
            note("ops: no journal lines for", unit)
            emit(pack, "logs", unit, "unknown", detail="no matching log lines")
            return
        state = "crit" if level in ("emerg", "alert", "crit", "err") else "warn" if level == "warning" else "ok"
        for line in rows[-lines:]:
            emit(pack, "logs", unit, state, level=level or "", detail=line)
        return
    entries = read_json("journal.json").get(unit, [])
    if level:
        entries = [e for e in entries if RANK.get(e.get("level", "info"), 6) <= RANK[level]]
    entries = entries[-lines:]
    if not entries:
        note("ops: no sample journal lines for", unit)
        emit(pack, "logs", unit, "unknown", detail="no matching log lines")
        return
    for e in entries:
        lev = e.get("level", "info")
        state = "crit" if lev in ("emerg", "alert", "crit", "err") else "warn" if lev == "warning" else "ok"
        ts = e.get("ts", "").replace(":", ".")
        emit(pack, "logs", unit, state, level=lev, detail="%s %s" % (ts, e.get("msg", "")))


def port_findings(pack, fields, live):
    wanted = fields.get("port")
    limit = max(1, min(int(fields.get("limit", 20)), 100))
    text = run(["ss", "-ltn"]) if live else read_sample("ports.txt")
    if text is None:
        emit(pack, "port", str(wanted or "tcp"), "unknown", detail="ss did not answer")
        return
    shown = 0
    for line in text.splitlines():
        parts = line.split()
        if len(parts) < 4 or parts[0] != "LISTEN":
            continue
        local = parts[3]
        host, _, port_text = local.rpartition(":")
        if not port_text.isdigit():
            continue
        port = int(port_text)
        if wanted and str(port) != str(wanted):
            continue
        if shown >= limit:
            note("ops: port list truncated at", limit)
            break
        shown += 1
        target = "ipv6" if ":" in host else (host or "*")
        emit(pack, "port", target, "open", port=port, detail="tcp listener")
    if not shown:
        note("ops: no listening port matched", wanted or "any")
        emit(pack, "port", str(wanted or "tcp"), "unknown", detail="no matching listener")


# ------------------------------------------------------------------- main

def main():
    ap = argparse.ArgumentParser(description="answer ops runes with typed findings")
    mode = ap.add_mutually_exclusive_group()
    mode.add_argument("--sample", action="store_true", help="use canned data (default)")
    mode.add_argument("--live", action="store_true", help="run allowed read-only commands")
    args = ap.parse_args()
    live = args.live

    pack = Pack.load("ops")
    for intent, fields in pack.requests(sys.stdin):
        try:
            if intent == "DISKUSAGE":
                disk_findings(pack, fields, live)
            elif intent == "LOADINFO":
                load_findings(pack, fields, live)
            elif intent == "SERVICESTATE":
                service_findings(pack, fields, live)
            elif intent == "UNITLOGS":
                log_findings(pack, fields, live)
            elif intent == "OPENPORTS":
                port_findings(pack, fields, live)
            elif intent == "OPSACTION":
                note(
                    "not run:",
                    fields.get("action", "action"),
                    fields.get("target", ""),
                    "-",
                    fields.get("reason", "no reason given"),
                )
                note("ops: shell runes are named only; a person or audited tool runs them")
            else:
                note("ops: no handler for", intent)
        except Exception as exc:  # keep stdout runes-only even if one answer fails
            note("ops:", intent, "failed:", exc)


if __name__ == "__main__":
    main()

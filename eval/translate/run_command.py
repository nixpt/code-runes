#!/usr/bin/env python3
"""Run one translator arm: pipe each case's prompt to COMMAND, record its reply.

usage: run_command.py OUT.jsonl [--cases FILE] [--prompt FILE] -- COMMAND [ARGS...]

COMMAND reads the prompt on stdin and prints the rune lines on stdout, one
fresh process per case (no shared session). Examples:
  run_command.py runs/x.jsonl -- claude -p --model haiku
  run_command.py runs/x.jsonl -- llm -m claude-haiku
The prompt is prompt.md (or --prompt), then the question a short reply answers (when the
case has one), then the request.
"""
import json, os, subprocess, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
out_path = sys.argv[1]
split = sys.argv.index("--")
cmd = sys.argv[split + 1:]
opts = sys.argv[2:split]


def opt(name, default):
    return opts[opts.index(name) + 1] if name in opts else os.path.join(HERE, default)


prompt = open(opt("--prompt", "prompt.md")).read()
with open(out_path, "w") as out:
    for line in open(opt("--cases", "cases.jsonl")):
        c = json.loads(line)
        p = prompt + "\n"
        if c.get("context"):
            p += f"This message answers the question: {c['context']}\n"
        p += f"Request: {c['text']}\n"
        t0 = time.time()
        try:
            r = subprocess.run(cmd, input=p, capture_output=True, text=True, timeout=180)
            reply = r.stdout
        except subprocess.TimeoutExpired:
            reply = ""
        runes = "\n".join(l.strip() for l in reply.splitlines() if l.strip())
        out.write(json.dumps({"id": c["id"], "runes": runes, "ms": int((time.time() - t0) * 1000)}) + "\n")
        out.flush()
        print(c["id"], repr(runes[:70]), file=sys.stderr)

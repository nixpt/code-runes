#!/usr/bin/env python3
"""Grade translations against cases.jsonl by the rule in README.md.

usage: grade.py RUNS.jsonl [--code-runes PATH] [--cases FILE]

RUNS.jsonl holds one {"id", "runes"} object per case. Validity comes from
`code-runes explain --json`, so the grammar is the real one. Cases of a
domain pack need it in CODE_RUNES_PACKS.
"""
import json, os, subprocess, sys, urllib.parse

HERE = os.path.dirname(os.path.abspath(__file__))
CASES = os.path.join(HERE, "cases.jsonl")
CODE = {"READ", "GREP", "DEF", "REFS", "LIST", "OUTLINE", "EDIT", "TEST", "WORK", "REPORT"}


def norm(s):
    return s.lower().replace("_", " ")


def grade(case, stream, code_runes="code-runes"):
    """(passed, reason). Rule: valid, accepted intent sequence, every must term kept."""
    stream = stream.strip()
    if not stream:
        return False, "empty"
    out = subprocess.run([code_runes, "explain", "--json", "-"], input=stream,
                         capture_output=True, text=True).stdout
    lines = [json.loads(l) for l in out.splitlines() if l.strip()]
    if not lines:
        return False, "no runes"
    bad = [l for l in lines if not l["ok"]]
    if bad:
        return False, "invalid: " + bad[0]["text"]
    intents, values = [], []
    for l in (x for x in stream.splitlines() if x.strip()):
        body = l.strip()[1:-1].split(":")
        intents.append(body[0])
        for kv in body[1:]:
            v = kv.split("=", 1)[1] if "=" in kv else ""
            try:
                v = urllib.parse.unquote(v, errors="strict")
            except UnicodeDecodeError:
                pass
            values.append(norm(v))
    if intents not in case["intents"]:
        return False, f"intents {intents}"
    blob = "\n".join(values)
    miss = [t for t in case["must"] if norm(t) not in blob]
    return (False, f"missing {miss}") if miss else (True, "pass")


def main():
    args = sys.argv[1:]
    cr = "code-runes"
    if "--code-runes" in args:
        i = args.index("--code-runes"); cr = args[i + 1]; del args[i:i + 2]
    path = CASES
    if "--cases" in args:
        i = args.index("--cases"); path = args[i + 1]; del args[i:i + 2]
    cases = {c["id"]: c for c in map(json.loads, open(path))}
    code_ids = {i for i, c in cases.items() if any(all(x in CODE for x in s) for s in c["intents"])}
    runs = [json.loads(l) for l in open(args[0])]
    tally = {"all": [0, 0], "human": [0, 0], "brief": [0, 0], "code": [0, 0], "valid": [0, 0]}
    fails = []
    for r in runs:
        c = cases[r["id"]]
        ok, why = grade(c, r["runes"], cr)
        for k, hit in (("all", True), (c["source"], True), ("code", r["id"] in code_ids)):
            if hit:
                tally[k][0] += ok; tally[k][1] += 1
        tally["valid"][0] += not (why.startswith("invalid") or why in ("empty", "no runes"))
        tally["valid"][1] += 1
        if not ok:
            fails.append(f"{r['id']}: {why}")
    print("  ".join(f"{k} {a}/{b}" for k, (a, b) in tally.items()))
    for f in fails:
        print("  " + f)


if __name__ == "__main__":
    main()

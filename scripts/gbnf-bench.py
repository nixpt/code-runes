#!/usr/bin/env python3
"""Measure grammar-constrained rune decoding on a running llama-server.

For each request in eval/translate/cases.jsonl, asks the server to write
runes three ways: unconstrained, with the exported GBNF, and with the same
grammar in Lark through llguidance (needs a server built with
-DLLAMA_LLGUIDANCE=ON). Conditions are interleaved, and their order flips
each repetition, so load on the machine falls on all three alike. Greedy
decoding, a fixed token budget.

Prints, per condition: outputs `code-runes check` accepts, outputs cut off
by the token budget, decode ms/token, and the per-request setup time the
server does not count as prompt or decode (grammar parsing).

usage: scripts/gbnf-bench.py --server http://127.0.0.1:8131 --code-runes target/release/code-runes
       [--cases eval/translate/cases.jsonl] [--n 40] [--reps 3] [--max-runes 3] [--n-predict 64]
"""

import argparse
import json
import statistics as st
import subprocess
import sys
import time
import urllib.request

HEAD = """Translate each request into runes: one [INTENT:key=value:...] per line, fields in order.
Intents: SEARCH target constraint | PLAN goal step0.. | ASK question | EXECUTE task async | SUMMARIZE input0.. focus | REFLECT on | VERIFY claim | READ path | GREP pattern | TEST target.
Request: find a coffee shop open now
Runes:
[SEARCH:target=coffee shop:constraint=open now]
Request: merge 224 and 225
Runes:
[EXECUTE:task=merge_pr_224:async=false]
[EXECUTE:task=merge_pr_225:async=false]
"""

CONDS = ("none", "gbnf", "llg")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", required=True)
    ap.add_argument("--code-runes", required=True)
    ap.add_argument("--cases", default="eval/translate/cases.jsonl")
    ap.add_argument("--n", type=int, default=40)
    ap.add_argument("--reps", type=int, default=3)
    ap.add_argument("--max-runes", type=int, default=3)
    ap.add_argument("--n-predict", type=int, default=64)
    ap.add_argument("--json", help="write every result here")
    a = ap.parse_args()

    def export(*flags: str) -> str:
        return subprocess.run(
            [a.code_runes, "gbnf", "--max-runes", str(a.max_runes), *flags],
            check=True, capture_output=True, text=True,
        ).stdout

    grammars = {"none": None, "gbnf": export(), "llg": export("--lark")}
    cases = [json.loads(line) for line in open(a.cases)][: a.n]

    def run(text: str, cond: str) -> dict:
        body = {
            "prompt": HEAD + f"Request: {text}\nRunes:\n",
            "n_predict": a.n_predict,
            "temperature": 0,
            "cache_prompt": True,
            "stop": ["\nRequest:", "\n\n"],
        }
        if grammars[cond]:
            body["grammar"] = grammars[cond]
        req = urllib.request.Request(
            a.server.rstrip("/") + "/completion",
            data=json.dumps(body).encode(),
            headers={"Content-Type": "application/json"},
        )
        t = time.perf_counter()
        j = json.loads(urllib.request.urlopen(req, timeout=600).read())
        wall = (time.perf_counter() - t) * 1000
        tm = j["timings"]
        out = j["content"].strip("\n")
        ok = subprocess.run([a.code_runes, "check", "-"], input=out, capture_output=True, text=True).returncode == 0
        return {
            "cond": cond, "n": tm["predicted_n"], "decode_ms": tm["predicted_ms"],
            "setup_ms": wall - tm["prompt_ms"] - tm["predicted_ms"], "ok": ok, "out": out,
        }

    run("warm up", "none")
    rows = []
    for rep in range(a.reps):
        order = CONDS if rep % 2 == 0 else CONDS[::-1]
        for c in cases:
            for cond in order:
                rows.append(run(c["text"], cond) | {"id": c["id"], "rep": rep})
    if a.json:
        json.dump(rows, open(a.json, "w"), indent=1)

    print(f"{'':5} {'valid':>9} {'cut off':>8} {'invalid':>8} {'ms/token':>9} {'setup ms':>9}")
    for cond in CONDS:
        rs = [r for r in rows if r["cond"] == cond]
        cut = sum(r["n"] >= a.n_predict for r in rs)
        bad = sum((not r["ok"]) and r["n"] < a.n_predict for r in rs)
        ms_tok = sum(r["decode_ms"] for r in rs) / sum(r["n"] for r in rs)
        print(
            f"{cond:5} {sum(r['ok'] for r in rs):>4}/{len(rs):<4} {cut:>8} {bad:>8} "
            f"{ms_tok:>9.2f} {st.median(r['setup_ms'] for r in rs):>9.1f}"
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())

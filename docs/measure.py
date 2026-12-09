"""Measure plain tool calls vs code-runes batches on 3 lookup tasks in this repo.

Plain tools are emulated as an agent harness renders them: Grep -> "path:line:text"
lines, Glob -> paths, Read -> "     N\tline" (whole file, or offset/limit for a span).
Runes go through the real MCP server over stdio. Bytes = request args JSON + response text.
Usage: python3 docs/measure.py [REPO_ROOT] [CODE_RUNES_BIN]
"""
import json, os, re, subprocess, sys

ROOT = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else ".")
BIN = sys.argv[2] if len(sys.argv) > 2 else "code-runes"
SKIP = {"target", "node_modules", "dist", "build", "__pycache__"}

def files_under(d):
    out = []
    for dp, dns, fns in os.walk(os.path.join(ROOT, d)):
        dns[:] = sorted(x for x in dns if not x.startswith(".") and x not in SKIP)
        for f in sorted(fns):
            if not f.startswith("."):
                out.append(os.path.relpath(os.path.join(dp, f), ROOT))
    return out

class Plain:
    def __init__(s): s.calls = 0; s.bytes = 0; s.files = set()
    def _acct(s, args, out): s.calls += 1; s.bytes += len(json.dumps(args)) + len(out.encode())
    def grep(s, pattern, path="."):
        rx = re.compile(pattern); lines = []
        for f in files_under(path):
            try: text = open(os.path.join(ROOT, f), encoding="utf-8").read()
            except Exception: continue
            for i, l in enumerate(text.splitlines(), 1):
                if rx.search(l): lines.append(f"{f}:{i}:{l}")
        out = "\n".join(lines); s._acct({"pattern": pattern, "path": path, "output_mode": "content", "-n": True}, out); return lines
    def glob(s, pattern, path):
        out = "\n".join(f for f in files_under(path) if re.fullmatch(pattern, os.path.basename(f)))
        s._acct({"pattern": pattern, "path": path}, out); return out.split("\n")
    def read(s, f, a=None, b=None):
        lines = open(os.path.join(ROOT, f), encoding="utf-8").read().splitlines()
        a = a or 1; b = min(b or len(lines), len(lines))
        out = "\n".join(f"{i:>6}\t{lines[i-1]}" for i in range(a, b + 1))
        args = {"file_path": os.path.join(ROOT, f)}
        if a != 1 or b != len(lines): args.update(offset=a, limit=b - a + 1)
        s._acct(args, out); s.files.add(f); return out

class Runes:
    def __init__(s):
        s.p = subprocess.Popen([BIN, "mcp", "--root", ROOT], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        s.id = 0; s.calls = 0; s.bytes = 0; s.files = set()
        s._rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "measure", "version": "0"}})
        s.p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n")
    def _rpc(s, method, params):
        s.id += 1
        s.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": s.id, "method": method, "params": params}) + "\n"); s.p.stdin.flush()
        return json.loads(s.p.stdout.readline())
    def batch(s, stream):
        args = {"stream": stream}
        r = s._rpc("tools/call", {"name": "runes_batch", "arguments": args})
        out = r["result"]["content"][0]["text"]
        s.calls += 1; s.bytes += len(json.dumps(args)) + len(out.encode())
        for m in re.finditer(r"^== ([^#\s]+)", out, re.M): s.files.add(m.group(1))
        return out
    def close(s): s.p.stdin.close(); s.p.wait()

def spans_from_hits(hits, pad=6):
    per = {}
    for h in hits:
        f, ln, _ = h.split(":", 2); per.setdefault(f, []).append(int(ln))
    out = []
    for f, lns in per.items():
        lns.sort(); a, b = lns[0] - pad, lns[0] + pad
        for l in lns[1:]:
            if l - pad <= b: b = l + pad
            else: out.append((f, max(a, 1), b)); a, b = l - pad, l + pad
        out.append((f, max(a, 1), b))
    return out

def hits_from_runes(out):
    return [m.group(0) for m in re.finditer(r"^[\w./-]+:\d+:.*$", out, re.M)]

def read_stream(spans):
    lines, cur = [], []
    for f, a, b in spans:
        cur.append(f"span{len(cur)}={f}#{a}-{b}")
        if len(cur) == 12: lines.append("[READ:" + ":".join(cur) + "]"); cur = []
    if cur: lines.append("[READ:" + ":".join(cur) + "]")
    return "\n".join(lines)

results = []
def record(task, mode, t):
    results.append(dict(task=task, mode=mode, calls=t.calls, files=len(t.files), bytes=t.bytes, tokens=round(t.bytes / 4)))

# T1: where is MAX_PARAMS defined, and every place that enforces it (grammar crate)
T1 = "T1 MAX_PARAMS: definition + every enforcement site"
p = Plain(); hits = p.grep(r"\bMAX_PARAMS\b", "crates/rune-grammar/src")
for f in sorted({h.split(":")[0] for h in hits}): p.read(f)
record(T1, "plain, whole-file reads", p)
p = Plain(); hits = p.grep(r"\bMAX_PARAMS\b", "crates/rune-grammar/src")
for f, a, b in spans_from_hits(hits): p.read(f, a, b)
record(T1, "plain, targeted reads", p)
r = Runes(); out = r.batch("[DEF:symbol=MAX_PARAMS:kind=const:scope=crates/rune-grammar/src]\n[REFS:symbol=MAX_PARAMS:scope=crates/rune-grammar/src]")
r.batch(read_stream(spans_from_hits(sorted(set(hits_from_runes(out)))))); r.close()
record(T1, "code-runes batch", r)

# T2: how the executor treats EDIT/TEST runes, and where that is tested
T2 = "T2 EDIT/TEST handling + its tests"
pat = r"Role::(Write|Shell)|Status::NotRun"
p = Plain(); hits = p.grep(pat, "crates/code-runes")
for f in sorted({h.split(":")[0] for h in hits}): p.read(f)
record(T2, "plain, whole-file reads", p)
p = Plain(); hits = p.grep(pat, "crates/code-runes")
for f, a, b in spans_from_hits(hits): p.read(f, a, b)
record(T2, "plain, targeted reads", p)
r = Runes(); out = r.batch("[GREP:pattern=Role%3A%3A(Write|Shell)|Status%3A%3ANotRun:scope=crates/code-runes]")
r.batch(read_stream(spans_from_hits(hits_from_runes(out)))); r.close()
record(T2, "code-runes batch", r)

# T3: outline every grammar source file and read the CODE pack table
T3 = "T3 outline grammar crate + CODE table"
p = Plain(); fs = p.glob(r".*\.rs", "crates/rune-grammar/src")
for f in fs: p.read(f)
record(T3, "plain, whole-file reads", p)
p = Plain(); fs = p.glob(r".*\.rs", "crates/rune-grammar/src")
defs = p.grep(r"^\s*(pub(\([^)]*\))?\s+)?(fn|struct|enum|trait|type|const|static|mod|impl)\b", "crates/rune-grammar/src")
code_line = next(int(h.split(":")[1]) for h in defs if "static CODE" in h)
p.read("crates/rune-grammar/src/spec.rs", code_line, code_line + 160)
record(T3, "plain, targeted reads", p)
r = Runes(); out = r.batch("[LIST:scope=crates/rune-grammar/src:glob=*.rs]")
paths = [l for l in out.splitlines() if l.endswith(".rs")]
out = r.batch("[OUTLINE:" + ":".join(f"path{i}={x}" for i, x in enumerate(paths)) + "]\n[DEF:symbol=CODE:kind=static:scope=crates/rune-grammar/src]")
code_line = int(re.search(r"spec\.rs:(\d+):", out).group(1))
r.batch(f"[READ:span0=crates/rune-grammar/src/spec.rs#{code_line}-{code_line + 160}]"); r.close()
record(T3, "code-runes batch", r)

print(json.dumps(results, indent=1))

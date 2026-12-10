"""Helper for pack tools: read request runes, write result runes.

A pack tool is `packs/NAME/tool.py`. It reads request runes on stdin, one
per line, and prints result runes on stdout, nothing else. Notes, warnings
and "not run" messages go to stderr. Every line it prints must pass
`code-runes check --pack packs/NAME.json`; `packs/check-tool.sh NAME` runs
that check.

    from runes import Pack
    pack = Pack.load("travel")             # packs/travel.json
    for intent, f in pack.requests(sys.stdin):
        if intent == "FLIGHTS":
            print(pack.rune("FARE", flight="AA1234", from_="SAN", ...))

Field names that are Python keywords take a trailing underscore (`from_`).
List fields take a Python list (`traveller=["A", "B"]` gives
`traveller0=A:traveller1=B`). Values are written in the pack's canonical
field order; None and "" are left out. Standard library only.
"""

import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
_LIST_KEY = re.compile(r"^([a-z_]+?)(\d+)$")


class RuneError(ValueError):
    """A line that is not a rune of this pack."""


class Pack:
    def __init__(self, spec):
        self.spec = spec
        self.name = spec["name"]
        values = spec.get("values", {"class": "text"})
        self.token = values.get("class") == "token"
        self.intents = {i["name"]: i for i in spec["intents"]}

    @classmethod
    def load(cls, name_or_path):
        path = name_or_path
        if not path.endswith(".json"):
            path = os.path.join(HERE, name_or_path + ".json")
        with open(path, encoding="utf-8") as f:
            return cls(json.load(f))

    # ---------------------------------------------------------------- read

    def parse(self, line):
        """`[INTENT:k=v:...]` -> (intent, {field: value or [values]})."""
        line = line.strip()
        if not (line.startswith("[") and line.endswith("]")):
            raise RuneError(f"not a rune: {line!r}")
        parts = line[1:-1].split(":")
        intent, fields = parts[0], {}
        for p in parts[1:]:
            k, sep, v = p.partition("=")
            if not sep:
                raise RuneError(f"bad param {p!r} in {line!r}")
            v = self._decode(v)
            m = _LIST_KEY.match(k)
            if m:
                fields.setdefault(m.group(1), []).append(v)
            else:
                fields[k] = v
        return intent, fields

    def requests(self, stream):
        """Yield (intent, fields) for each rune line; skip blanks and `#` lines."""
        for line in stream:
            line = line.strip()
            if line and not line.startswith("#"):
                yield self.parse(line)

    # --------------------------------------------------------------- write

    def rune(self, intent, **values):
        """A rune of `intent` with `values`, in canonical field order."""
        spec = self.intents.get(intent)
        if spec is None:
            raise RuneError(f"{intent} is not in pack {self.name}")
        values = {k.rstrip("_"): v for k, v in values.items()}
        out = "[" + intent
        known = set()
        for f in spec.get("fields", []):
            if f["field"] == "one":
                key = f["name"]
                known.add(key)
                v = values.get(key)
                if v is not None and str(v) != "":
                    out += f":{key}={self._encode(v)}"
            else:
                stem = f["stem"]
                known.add(stem)
                items = [x for x in (values.get(stem) or []) if x is not None and str(x) != ""]
                for i, v in enumerate(items):
                    out += f":{stem}{i}={self._encode(v)}"
        unknown = set(values) - known
        if unknown:
            raise RuneError(f"{intent} has no field {', '.join(sorted(unknown))}")
        return out + "]"

    # -------------------------------------------------------------- values

    def _encode(self, v):
        if isinstance(v, bool):
            v = "true" if v else "false"
        s = str(v)
        if self.token:
            return "".join(
                c if (0x21 <= ord(c) <= 0x7E and c not in ":=[]%") else "".join(f"%{b:02X}" for b in c.encode())
                for c in s.strip()
            )
        s = re.sub(r"[\x00-\x1f\x7f:\[\]]", " ", s)
        return re.sub(r"\s+", " ", s).strip()

    def _decode(self, v):
        if not self.token:
            return v
        return re.sub(r"%([0-9A-Fa-f]{2})", lambda m: chr(int(m.group(1), 16)), v).encode("latin-1").decode("utf-8", "replace")


def money(currency, amount):
    """`money("USD", 129.5)` -> `USD129.50`; whole amounts stay whole (`USD300`)."""
    amount = round(float(amount), 2)
    if amount == int(amount):
        return f"{currency}{int(amount)}"
    return f"{currency}{amount:.2f}"


def note(*msg):
    """A note for the person, on stderr (stdout carries runes only)."""
    print(*msg, file=sys.stderr)

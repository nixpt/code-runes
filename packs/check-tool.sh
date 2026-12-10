#!/bin/sh
# Check one pack's tool: its example requests go in, and every line that
# comes out must be a rune of the pack (code-runes check). Run from anywhere:
#   packs/check-tool.sh cafe
# CODE_RUNES picks the binary (default: code-runes on PATH).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
name=${1:?usage: check-tool.sh NAME}
cr=${CODE_RUNES:-code-runes}
dir="$here/$name"
[ -f "$dir/tool.py" ] || { echo "no $dir/tool.py" >&2; exit 2; }
[ -f "$dir/requests.runes" ] || { echo "no $dir/requests.runes" >&2; exit 2; }

# The requests themselves must be runes of the pack.
grep -v '^\s*#' "$dir/requests.runes" | grep -v '^\s*$' | "$cr" check --pack "$here/$name.json" >/dev/null \
  || { echo "$name: requests.runes has lines that are not runes of the pack" >&2; exit 1; }

out=$(cd "$dir" && PYTHONPATH="$here" python3 tool.py < requests.runes)
[ -n "$out" ] || { echo "$name: the tool printed no results" >&2; exit 1; }
printf '%s\n' "$out" | "$cr" check --pack "$here/$name.json"
echo "$name: $(printf '%s\n' "$out" | wc -l) result runes, all valid"

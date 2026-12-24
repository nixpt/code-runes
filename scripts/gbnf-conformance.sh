#!/usr/bin/env bash
# Check the exported GBNF with llama.cpp's own grammar engine.
#
# Exports a corpus (canonical runes, samples of the grammar, streams and
# near-misses for four test grammars; for core + code and each shipped pack,
# every rune line in the repository as written and written back
# canonically, plus samples and near-misses) with the reference matcher's verdict on
# each case, then runs llama.cpp's test-gbnf-validator on every case and
# requires the same verdict. The reference matcher is itself tested against
# the FSM (crates/rune-grammar/tests/gbnf.rs), so agreement here means
# llama.cpp accepts only runes the FSM accepts and every canonical rune
# encode writes.
#
# usage: VALIDATOR=/path/to/test-gbnf-validator scripts/gbnf-conformance.sh [OUT_DIR]
#   Build the validator from llama.cpp with -DLLAMA_BUILD_TESTS=ON
#   (cmake --build build --target test-gbnf-validator). Tested at 1c67757.
#   RUNE_GBNF_CASES=N sets the cases per grammar (default 600).
set -euo pipefail

: "${VALIDATOR:?set VALIDATOR to the test-gbnf-validator binary of llama.cpp}"
here=$(cd "$(dirname "$0")/.." && pwd)
out=${1:-$(mktemp -d)}
mkdir -p "$out"

export RUNE_GBNF_CORPUS="$out"
cargo test -q --manifest-path "$here/Cargo.toml" \
  -p rune-grammar --test gbnf -- --ignored export_conformance_corpus >/dev/null
# Core + code and every shipped pack, with every rune line in the repository.
cargo test -q --manifest-path "$here/Cargo.toml" \
  -p code-runes --test gbnf_repo -- --ignored export_repo_corpus >/dev/null

fail=0
for g in "$out"/*.gbnf; do
  name=$(basename "$g" .gbnf)
  agree=0 accept=0 reject=0 bad=0
  while IFS=$'\t' read -r file want; do
    if "$VALIDATOR" "$g" "$out/$name/$file" | grep -q 'is valid according'; then
      got=1 accept=$((accept + 1))
    else
      got=0 reject=$((reject + 1))
    fi
    if [ "$got" = "$want" ]; then
      agree=$((agree + 1))
    else
      bad=$((bad + 1))
      echo "MISMATCH $name/$file: llama.cpp=$got reference=$want" >&2
    fi
  done < "$out/$name/expect.tsv"
  printf '%-20s %5d cases  %5d accepted  %5d rejected  %d mismatches\n' \
    "$name" "$agree" "$accept" "$reject" "$bad"
  [ "$bad" = 0 ] || fail=1
done
exit $fail

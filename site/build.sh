#!/bin/sh
# Build the page's local files: the rune-grammar wasm module (pkg/) and the
# vendored runtime (vendor/). Both are generated, not committed.
# Needs: rustup target wasm32-unknown-unknown, and `npm ci` in this directory.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/.." && pwd)
target=${CARGO_TARGET_DIR:-$root/target}
jobs=${CARGO_BUILD_JOBS:-2}

(cd "$root" && CARGO_TARGET_DIR="$target" cargo build --locked -j "$jobs" -p rune-grammar-wasm \
  --target wasm32-unknown-unknown --profile wasm)
mkdir -p "$here/pkg" "$here/vendor"
cp "$target/wasm32-unknown-unknown/wasm/rune_grammar_wasm.wasm" "$here/pkg/"

nm="$here/node_modules"
cp "$nm/@huggingface/transformers/dist/transformers.min.js" "$here/vendor/"
cp "$nm/onnxruntime-web/dist/ort-wasm-simd-threaded.asyncify.mjs" "$here/vendor/"
cp "$nm/onnxruntime-web/dist/ort-wasm-simd-threaded.asyncify.wasm" "$here/vendor/"
for f in LICENSE; do
  cp "$nm/@huggingface/transformers/$f" "$here/vendor/transformers.LICENSE" 2>/dev/null || true
  cp "$nm/onnxruntime-web/$f" "$here/vendor/onnxruntime-web.LICENSE" 2>/dev/null || true
done
cp "$root/docs/demo-prompts.txt" "$root/examples/tasks.jsonl" "$here/"
ls -l "$here/pkg" "$here/vendor"

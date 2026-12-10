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
# Every vendored file ships with its license. onnxruntime-web's npm package has
# no LICENSE file, so a committed copy (third_party/) stands in for it.
cp "$nm/@huggingface/transformers/LICENSE" "$here/vendor/transformers.LICENSE"
if [ -f "$nm/onnxruntime-web/LICENSE" ]; then
  cp "$nm/onnxruntime-web/LICENSE" "$here/vendor/onnxruntime-web.LICENSE"
else
  cp "$here/third_party/onnxruntime-web.LICENSE" "$here/vendor/onnxruntime-web.LICENSE"
fi
cp "$root/docs/demo-prompts.txt" "$root/examples/tasks.jsonl" "$here/"
# Domain packs the keyboard can load (generated copies of ../packs).
mkdir -p "$here/packs"
cp "$root"/packs/*.json "$here/packs/"
ls -l "$here/pkg" "$here/vendor"

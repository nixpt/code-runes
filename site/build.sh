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
# Domain packs the keyboard can load: copies of ../packs with every
# "values_file" filled in (one value per line, blank and # lines skipped, as
# code-runes reads it), since the page can't read the pack's data folder.
mkdir -p "$here/packs"
node -e '
const fs = require("fs"), path = require("path");
const [src, out] = process.argv.slice(1);
const fill = (v, dir) => {
  if (Array.isArray(v)) return v.map((x) => fill(x, dir));
  if (!v || typeof v !== "object") return v;
  const o = {};
  for (const [k, x] of Object.entries(v)) if (k !== "values_file") o[k] = fill(x, dir);
  if (v.values_file) o.values = fs.readFileSync(path.join(dir, v.values_file), "utf8")
    .split("\n").map((l) => l.trim()).filter((l) => l && !l.startsWith("#"));
  return o;
};
for (const f of fs.readdirSync(src).filter((f) => f.endsWith(".json"))) {
  const pack = JSON.parse(fs.readFileSync(path.join(src, f), "utf8"));
  fs.writeFileSync(path.join(out, f), JSON.stringify(fill(pack, src), null, 1) + "\n");
}
' "$root/packs" "$here/packs"
# Agreements the keyboard offers, and an index of them (name and doc).
mkdir -p "$here/agreements"
cp "$root"/agreements/*.json "$here/agreements/"
# The runes-glyphs agreement's font (its glyphs are private-use code points).
mkdir -p "$here/agreements/glyphs"
cp "$root"/agreements/glyphs/runes-glyphs.ttf "$here/agreements/glyphs/"
# Pictures the agreements name, at the paths they name (relative to the
# agreement file), so the keyboard can show them.
node -e '
const fs = require("fs"), path = require("path");
const [src, out] = process.argv.slice(1);
for (const f of fs.readdirSync(src).filter((f) => f.endsWith(".json") && f !== "index.json")) {
  const a = JSON.parse(fs.readFileSync(path.join(src, f), "utf8"));
  for (const p of Object.values(a.pictures || {})) {
    const to = path.join(out, p);
    fs.mkdirSync(path.dirname(to), { recursive: true });
    fs.copyFileSync(path.join(src, p), to);
  }
}
' "$root/agreements" "$here/agreements"
node -e '
const fs = require("fs"), dir = process.argv[1];
const list = fs.readdirSync(dir).filter((f) => f.endsWith(".json") && f !== "index.json").sort()
  .map((f) => { const a = JSON.parse(fs.readFileSync(dir + "/" + f, "utf8")); return { name: a.name, doc: a.doc, file: f }; });
fs.writeFileSync(dir + "/index.json", JSON.stringify(list, null, 1) + "\n");
' "$here/agreements"
ls -l "$here/pkg" "$here/vendor"

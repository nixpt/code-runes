// Offline after first load: the page, its scripts, the rune-grammar wasm
// and the vendored runtime are cached here. The model files are cached by
// transformers.js in the browser's Cache API (cache "transformers-cache").
const CACHE = "code-runes-demo-v5";
const SHELL = [
  "./", "index.html", "style.css", "app.js", "engine.js", "runes.js", "glyphs.js", "tasks.js", "playground.js", "keyboard.html", "keyboard.js", "demo-prompts.txt", "tasks.jsonl",
  "pkg/rune_grammar_wasm.wasm",
  "vendor/transformers.min.js",
  "vendor/ort-wasm-simd-threaded.asyncify.mjs",
  "vendor/ort-wasm-simd-threaded.asyncify.wasm",
];

self.addEventListener("install", (e) => {
  e.waitUntil(caches.open(CACHE).then((c) => c.addAll(SHELL)).then(() => self.skipWaiting()));
});

self.addEventListener("activate", (e) => {
  e.waitUntil(
    caches.keys()
      .then((ks) => Promise.all(ks.filter((k) => k.startsWith("code-runes-demo-") && k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim()),
  );
});

// Same-origin GETs: network first, cache as fallback (so edits show up
// online and the page still opens offline).
self.addEventListener("fetch", (e) => {
  const url = new URL(e.request.url);
  if (e.request.method !== "GET" || url.origin !== location.origin) return;
  e.respondWith(
    fetch(e.request)
      .then((r) => {
        if (r.ok) {
          const copy = r.clone();
          caches.open(CACHE).then((c) => c.put(e.request, copy));
        }
        return r;
      })
      .catch(() => caches.match(e.request, { ignoreSearch: true })),
  );
});

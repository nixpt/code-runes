// Headless Chrome test and measurement for the demo page.
//
//   node test/headless.mjs [--bench] [--offline] [--model NAME] [--dtype q8]
//
// Env: CHROME (browser binary, default google-chrome-stable),
//      PROFILE (Chrome user-data dir; reuse it so the model downloads once).
// Writes results/<model>-<dtype>.json and prints a summary.
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import puppeteer from "puppeteer-core";

const site = fileURLToPath(new URL("..", import.meta.url));
const args = process.argv.slice(2);
const opt = (k, d) => (args.includes(k) ? args[args.indexOf(k) + 1] : d);
const model = opt("--model", "SmolLM2-135M-Instruct");
const dtype = opt("--dtype", "q8");
const port = Number(opt("--port", "8787"));
const bench = args.includes("--bench");
const offline = args.includes("--offline");
const isolated = args.includes("--isolated");
const chrome = process.env.CHROME ?? "/usr/bin/google-chrome-stable";
const profile = process.env.PROFILE;

const server = spawn(process.execPath, ["serve.mjs", String(port), ...(isolated ? ["--isolated"] : [])], {
  cwd: site,
  stdio: ["ignore", "pipe", "inherit"],
});
await new Promise((r) => server.stdout.once("data", r));

const browser = await puppeteer.launch({
  executablePath: chrome,
  headless: true,
  userDataDir: profile,
  protocolTimeout: 0,
  args: ["--no-first-run", "--no-default-browser-check", "--disable-gpu"],
});
const out = { model, dtype, isolated, chrome: await browser.version() };
try {
  const page = await browser.newPage();
  page.setDefaultTimeout(0);
  page.on("console", (m) => {
    if (m.type() === "error" || m.type() === "warn") console.error("[page]", m.text());
  });
  page.on("pageerror", (e) => console.error("[pageerror]", e.message));

  // Count bytes on the wire per origin.
  const cdp = await page.createCDPSession();
  await cdp.send("Network.enable");
  const reqs = new Map();
  const bytes = { page: 0, model: 0, other: 0 };
  cdp.on("Network.responseReceived", (e) => reqs.set(e.requestId, e.response.url));
  cdp.on("Network.loadingFinished", (e) => {
    const url = reqs.get(e.requestId) ?? "";
    const k = url.startsWith(`http://127.0.0.1:${port}`) ? "page" : /huggingface\.co|hf\.co|xethub/.test(url) ? "model" : "other";
    bytes[k] += e.encodedDataLength;
    files.push([url.replace(/\?.*/, ""), e.encodedDataLength]);
  });
  const files = [];
  cdp.on("Network.requestServedFromCache", (e) => files.push([reqs.get(e.requestId) ?? e.requestId, "cache"]));

  const url = `http://127.0.0.1:${port}/`;
  await page.goto(url, { waitUntil: "load" });
  await page.waitForFunction(() => window.codeRunes);
  out.crossOriginIsolated = await page.evaluate(() => self.crossOriginIsolated);
  out.hardwareConcurrency = await page.evaluate(() => navigator.hardwareConcurrency);
  const pageBytesBeforeModel = bytes.page;

  const load = await page.evaluate(async (model, dtype) => {
    const d = await window.codeRunes.Demo.load({ model, dtype });
    window.__demo = d;
    return { ...d.stats, vocab: d.vocabSize };
  }, model, dtype);
  out.load = load;
  out.wire_bytes = { ...bytes, page_before_model: pageBytesBeforeModel };
  out.wire_files = files.slice();
  console.log("load", JSON.stringify(load), "wire", JSON.stringify(out.wire_bytes));

  const one = async (request, confined) =>
    page.evaluate((r, c) => window.__demo.generate(r, { confined: c }), request, confined);
  const req = "Where is the function parse_line defined?";
  // Warm-up run (first inference compiles kernels), then the measured pair.
  out.warmup = await one(req, true);
  out.sample = { confined: await one(req, true), unconfined: await one(req, false) };
  // Same request without the prefix cache: greedy output must match.
  out.sample.confined_no_prefix_cache = await page.evaluate(
    (r) => window.__demo.generate(r, { confined: true, prefixCache: false }), req);
  for (const [k, r] of Object.entries(out.sample)) {
    console.log(k, JSON.stringify(r.text), "valid", r.check.valid, "first", r.first_token_ms, "ms", r.tokens_per_s, "tok/s", "mask", r.mask_ms_per_token, "ms");
  }

  if (bench) {
    const t0 = Date.now();
    out.bench = await page.evaluate(async () => {
      const text = await (await fetch("demo-prompts.txt")).text();
      const prompts = window.codeRunes.parsePrompts(text);
      return window.codeRunes.runBench(window.__demo, prompts);
    });
    out.bench_wall_s = Math.round((Date.now() - t0) / 1000);
    console.log("bench", JSON.stringify(out.bench.summary, null, 1));
  }

  if (offline) {
    // Second visit with the network off: service worker + Cache API only.
    await page.reload({ waitUntil: "load" });
    await page.waitForFunction(() => navigator.serviceWorker?.controller);
    await page.setOfflineMode(true);
    const p2 = await browser.newPage();
    await p2.setOfflineMode(true);
    let ok = false, err = null, r = null;
    try {
      await p2.goto(url, { waitUntil: "load" });
      await p2.waitForFunction(() => window.codeRunes, { timeout: 20000 });
      r = await p2.evaluate(async (model, dtype) => {
        const d = await window.codeRunes.Demo.load({ model, dtype });
        const g = await d.generate("Run the cargo tests.", { confined: true });
        return { load_ms: d.stats.load_ms, text: g.text, valid: g.check.valid };
      }, model, dtype);
      ok = r.valid;
    } catch (e) {
      err = e.message;
    }
    out.offline = { ok, err, r };
    console.log("offline", JSON.stringify(out.offline));
  }
} finally {
  await browser.close();
  server.kill();
  mkdirSync(`${site}/results`, { recursive: true });
  const f = `${site}/results/${model}-${dtype}${isolated ? "-isolated" : ""}.json`;
  writeFileSync(f, JSON.stringify(out, null, 1));
  console.log("wrote", f);
}

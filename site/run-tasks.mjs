// Run task JSONL headless: one task per line in, one JSON report per line
// out, in the same order. Reports go to stdout, logs to stderr.
//
//   node run-tasks.mjs tasks.jsonl > reports.jsonl
//   node run-tasks.mjs - < tasks.jsonl
//   node run-tasks.mjs --model 135M tasks.jsonl
//
// --model sets the model for tasks that do not name one (default 360M).
// The page's own TaskRunner (tasks.js) does the work, in headless Chrome,
// so this door and the page's Tasks panel give the same reports. Nothing
// in a rune is ever executed. Exit 0 when every task's done_when passed,
// 1 when any did not, 2 when the run itself failed.
// Env: CHROME, PROFILE (see test/harness.mjs).
import { readFileSync } from "node:fs";
import { openPage } from "./test/harness.mjs";

const args = process.argv.slice(2);
const opt = (k, d) => (args.includes(k) ? args[args.indexOf(k) + 1] : d);
const model = opt("--model", "360M");
const port = Number(opt("--port", "8788"));
const file = args.filter((a, i) => !a.startsWith("--") && !["--model", "--port"].includes(args[i - 1])).at(-1);
if (!file) {
  console.error("usage: node run-tasks.mjs [--model 135M|360M] [--port N] <tasks.jsonl|->");
  process.exit(2);
}
const text = readFileSync(file === "-" ? 0 : file, "utf8");

let allOk = true;
const h = await openPage({ port });
try {
  await h.page.goto(h.url, { waitUntil: "load" });
  await h.page.waitForFunction(() => window.codeRunes);
  await h.page.evaluate((m) => window.codeRunes.startTasks(m), model);
  const lines = text.split("\n");
  for (let i = 0; i < lines.length; i++) {
    if (!lines[i].trim()) continue;
    const rep = await h.page.evaluate((l, n) => window.codeRunes.runTask(l, n), lines[i], i + 1);
    allOk &&= rep.ok;
    process.stdout.write(JSON.stringify(rep) + "\n");
    console.error(`${rep.id}: ${rep.ok ? "ok" : "not ok"}${rep.usage ? ` (${rep.usage.tokens} tokens, ${rep.usage.ms} ms)` : ""}`);
  }
} catch (e) {
  console.error("run failed:", e.message);
  process.exitCode = 2;
} finally {
  await h.close();
}
if (process.exitCode !== 2) process.exitCode = allOk ? 0 : 1;

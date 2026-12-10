// Playground smoke check: the page opens, the grammar engine loads, every
// rune's starting line from the reference table is valid, and the
// examples give the expected verdict. No model is loaded.
import { openPage } from "./harness.mjs";

const shots = process.argv[2];
const { page, url, close } = await openPage({ port: 8791 });
let fail = 0;
try {
  await page.setViewport({ width: 1100, height: 900 });
  await page.goto(url, { waitUntil: "networkidle0" });
  await page.waitForFunction(() => document.querySelectorAll("#spec-table button.intent").length > 0);
  const names = await page.$$eval("#spec-table button.intent", (bs) => bs.map((b) => b.dataset.intent));
  for (const n of names) {
    await page.$eval("#pg-input", (t) => (t.value = ""));
    await page.click(`#spec-table button.intent[data-intent="${n}"]`);
    const [v, text] = await page.$eval("#pg-verdict", (d) => [d.className, d.textContent]);
    const line = await page.$eval("#pg-input", (t) => t.value);
    const ok = v.includes("ok");
    if (!ok) fail++;
    console.log(`${ok ? "ok  " : "FAIL"} ${n.padEnd(8)} ${line}  -> ${text}`);
  }
  const ex = await page.$$eval("#pg-examples button", (bs) => bs.map((b) => b.textContent));
  for (const [i, label] of ex.entries()) {
    await page.click(`#pg-examples button:nth-child(${i + 1})`);
    const v = await page.$eval("#pg-verdict", (d) => d.className);
    const want = label.startsWith("Broken") ? "bad" : "ok";
    if (!v.includes(want)) fail++;
    console.log(`${v.includes(want) ? "ok  " : "FAIL"} example "${label}" -> ${v}`);
  }
  if (shots) {
    await page.click("#pg-examples button:nth-child(2)");
    await page.screenshot({ path: `${shots}/desktop.png`, fullPage: true });
    await page.setViewport({ width: 390, height: 844, isMobile: true });
    await page.screenshot({ path: `${shots}/mobile.png`, fullPage: false });
    await page.emulateMediaFeatures([{ name: "prefers-color-scheme", value: "dark" }]);
    await page.setViewport({ width: 1100, height: 900 });
    await page.$eval("#playground", (s) => s.scrollIntoView());
    await page.screenshot({ path: `${shots}/dark-playground.png` });
  }
} finally {
  await close();
}
console.log(fail ? `${fail} failed` : "all passed");
process.exit(fail ? 1 : 0);

// Rune keyboard check: the page opens, the grammar engine loads, every key
// is there, a line built from the fields is the canonical rune and passes
// the engine, a bad value is caught, copy formats, gestures, edit, delete
// and undo work, and nothing overflows a phone-width screen.
// `node test/keyboard-check.mjs [screenshot-dir]`; CHROME picks the browser.
import { openPage } from "./harness.mjs";

const shots = process.argv[2];
const { page, url, close } = await openPage({ port: 8792 });
let fail = 0;
const expect = (ok, what, got) => {
  if (!ok) fail++;
  console.log(`${ok ? "ok  " : "FAIL"} ${what}${ok ? "" : `  (got ${JSON.stringify(got)})`}`);
};
const copyText = () => page.$eval("#copytext", (p) => p.textContent);
const press = (sel) => page.click(sel);

try {
  await page.setViewport({ width: 1200, height: 900 });
  await page.goto(url + "keyboard.html", { waitUntil: "networkidle0" });
  await page.evaluate(() => localStorage.clear());
  await page.reload({ waitUntil: "networkidle0" });
  await page.waitForFunction(() => document.querySelectorAll(".key[data-intent]").length > 0);

  const status = await page.$eval("#status", (s) => s.textContent);
  expect(status.includes("rune-grammar"), "grammar engine loaded", status);
  const keys = await page.$$eval(".key", (ks) => ks.length);
  expect(keys === 24, "24 keys: 3 gestures, 11 core, 10 code", keys);

  // The example stream opens checked.
  const ex = await page.$$eval("#tape .msg", (ms) => ms.map((m) => m.className));
  expect(ex.length === 2 && ex.every((c) => c.includes("ok")), "example stream is checked", ex);
  if (shots) await page.screenshot({ path: `${shots}/keyboard-desktop.png`, fullPage: true });

  // Build a VERIFY line from scratch.
  await press("#clear");
  await press('.key[data-intent="VERIFY"]');
  await page.type("#f-claim", "tests pass: all of them");
  await page.type("#f-evidence-0", "cargo test");
  await press('[data-addto="evidence"]');
  await page.type("#f-evidence-1", "96 passed");
  await press("#ed-add");
  expect((await copyText()) === "[VERIFY:claim=tests pass all of them:evidence0=cargo test:evidence1=96 passed]",
    "core text: colon becomes a space, list indexed", await copyText());

  // A code-pack line: tokens are percent-escaped, optional fields skipped, enum chips.
  await press('.key[data-intent="DEF"]');
  await page.type("#f-symbol", "parse line");
  await press('[data-chip="kind"][data-v="fn"]');
  await press("#ed-add");
  const two = (await copyText()).split("\n")[1];
  expect(two === "[DEF:symbol=parse%20line:kind=fn]", "code token escaped, canonical order", two);

  // A missing required field disables Add line.
  await press('.key[data-intent="PLAN"]');
  expect(await page.$eval("#ed-add", (b) => b.disabled), "Add line disabled without the required goal", false);
  await page.type("#f-goal", "ship");
  expect(!(await page.$eval("#ed-add", (b) => b.disabled)), "Add line enabled once goal is set", true);
  await press("#ed-cancel");

  // EXECUTE starts with async=false (a required bool).
  await press('.key[data-intent="EXECUTE"]');
  await page.type("#f-task", "merge");
  const pv = await page.$eval("#ed-preview code", (c) => c.textContent);
  expect(pv === "[EXECUTE:task=merge:async=false]", "required bool defaults to false", pv);
  await press("#ed-cancel");

  // The engine catches a bad value: a GREP max out of range.
  await press('.key[data-intent="GREP"]');
  await page.type("#f-pattern", "TODO");
  await page.type("#f-max", "5000");
  const bad = await page.$eval("#ed-preview .msg", (m) => [m.className, m.textContent]);
  expect(bad[0].includes("bad"), "out-of-range max is flagged by the engine", bad);
  await press("#ed-cancel");

  // Copy formats.
  await press('[data-fmt="glyphs"]');
  const gf = (await copyText()).split("\n");
  expect(gf[0].startsWith("[✅️:claim=") && gf[1].startsWith("[📍️:symbol="), "glyph form", gf);
  await press('[data-fmt="line"]');
  expect((await copyText()) === "✅️ → 📍️", "glyph line", await copyText());
  await press('[data-fmt="runes"]');

  // Edit the first line, then delete it, then undo the delete.
  await press('[data-edit="0"]');
  await page.$eval("#f-claim", (i) => (i.value = ""));
  await page.type("#f-claim", "build is green");
  await press("#ed-add");
  expect((await copyText()).startsWith("[VERIFY:claim=build is green:"), "edit keeps the line's place", await copyText());
  await press('[data-del="0"]');
  expect((await copyText()).split("\n").length === 1, "delete", await copyText());
  await press("#undo");
  expect((await copyText()).split("\n").length === 2, "undo", await copyText());

  // A gesture is a whole reply; undo brings the stream back.
  await press('.key[data-gesture="👍"]');
  expect((await copyText()) === "👍", "gesture replaces the stream", await copyText());
  await press("#undo");
  expect((await copyText()).split("\n").length === 2, "undo after gesture", await copyText());

  // The stream survives a reload.
  await page.reload({ waitUntil: "networkidle0" });
  await page.waitForFunction(() => document.querySelectorAll(".key[data-intent]").length > 0);
  expect((await copyText()).split("\n").length === 2, "stream kept across reload", await copyText());

  // Glyph book: the grammar's glyph is the default, an override changes the
  // key and decodes, an agreed pattern is memory, and the book survives a
  // reload and a clear/apply round trip.
  const defGlyph = await page.$eval('.key[data-intent="SEARCH"] .g', (e) => e.textContent);
  expect(defGlyph.includes("🔍"), "default key glyph comes from the grammar", defGlyph);

  await page.select("#gb-intent", "SEARCH");
  await page.$eval("#gb-glyph", (i) => (i.value = ""));
  await page.type("#gb-glyph", "🔎");
  await press("#gb-set");
  const over = await page.$eval('.key[data-intent="SEARCH"] .g', (e) => e.textContent);
  expect(over === "🔎", "an override shows on the key", over);

  // A GIF asset is an <img> with the glyph as alt and a marker a browser can animate.
  await page.select("#gb-type", "gif");
  await page.type("#gb-src", "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==");
  await press("#gb-set");
  const img = await page.$eval('.key[data-intent="SEARCH"] .g', (e) => ({ tag: e.tagName, alt: e.alt, anim: e.dataset.animated }));
  expect(img.tag === "IMG" && img.anim === "true" && img.alt === "🔎", "a GIF glyph is an animated img", img);

  await page.type("#gb-cglyph", "🦐🌻");
  await page.type("#gb-cmean", "lunch at the pier");
  await press("#gb-cadd");
  await page.type("#gb-decode", "🦐🌻");
  const dec = await page.$eval("#gb-decoded", (p) => p.textContent);
  expect(dec.includes("lunch at the pier"), "an agreed pattern decodes", dec);

  await page.$eval("#gb-decode", (i) => (i.value = ""));
  await page.type("#gb-decode", "[🔎:target=coffee]");
  const dec2 = await page.$eval("#gb-decoded", (p) => p.textContent);
  expect(dec2.includes("[SEARCH:target=coffee]"), "a glyph line decodes through the book", dec2);

  await press("#gb-export");
  const exported = await page.$eval("#gb-json", (t) => t.value);
  expect(exported.includes('"SEARCH"'), "export carries the book", exported.slice(0, 40));
  await press("#gb-clear");
  const cleared = await page.$eval('.key[data-intent="SEARCH"] .g', (e) => e.textContent);
  expect(cleared.includes("🔍"), "clear returns to the grammar", cleared);
  await page.$eval("#gb-json", (t, v) => (t.value = v), exported);
  await press("#gb-apply");
  const reapplied = await page.$eval('.key[data-intent="SEARCH"] .g', (e) => e.tagName);
  expect(reapplied === "IMG", "apply restores the book", reapplied);

  await page.reload({ waitUntil: "networkidle0" });
  await page.waitForFunction(() => document.querySelectorAll(".key[data-intent]").length > 0);
  const kept = await page.$eval('.key[data-intent="SEARCH"] .g', (e) => e.tagName);
  expect(kept === "IMG", "the book is kept across reload", kept);
  await press("#gb-clear");

  // Phone width: no sideways scroll.
  for (const width of [360, 400, 720]) {
    await page.setViewport({ width, height: 800 });
    const over = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    expect(over <= 0, `no overflow at ${width}px`, over);
    if (shots && width === 400) {
      await press('.key[data-intent="PLAN"]');
      await page.screenshot({ path: `${shots}/keyboard-phone.png`, fullPage: true });
    }
  }
} finally {
  await close();
}
console.log(fail ? `${fail} failed` : "all passed");
process.exit(fail ? 1 : 0);

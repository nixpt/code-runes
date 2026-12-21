// Rune keyboard check: the page opens, the grammar engine loads, every key
// is there, a line built from the fields is the canonical rune and passes
// the engine, a bad value is caught, copy formats, gestures, edit, delete
// and undo work, and nothing overflows a phone-width screen.
// `node test/keyboard-check.mjs [screenshot-dir]`; CHROME picks the browser.
import { writeFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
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

  // A domain pack: load travel, build a flight search, a bad date is caught.
  await press("#pk-travel");
  await page.waitForFunction(() => document.querySelector('.key[data-intent="FLIGHTS"]'));
  const groups = await page.$$eval(".group h3", (hs) => hs.map((h) => h.textContent));
  expect(groups.includes("Travel pack"), "travel pack adds its own key group", groups);
  await press('.key[data-intent="FLIGHTS"]');
  await page.type("#f-from", "SAN");
  await page.type("#f-to", "JFK");
  await press('[data-chip="sort"][data-v="price"]');
  const fl = await page.$eval("#ed-preview code", (c) => c.textContent);
  expect(fl === "[FLIGHTS:from=SAN:to=JFK:sort=price]", "flight search line", fl);
  await page.type("#f-depart", "2027-02-30");
  const bd = await page.$eval("#ed-preview .msg", (m) => m.textContent);
  expect(/YYYY-MM-DD/.test(bd) && (await page.$eval("#ed-add", (b) => b.disabled)), "February 30 is refused", bd);
  await page.$eval("#f-depart", (i) => (i.value = ""));
  await page.type("#f-depart", "2027-01-15");
  await press("#ed-add");
  const last = (await copyText()).split("\n").pop();
  expect(last === "[FLIGHTS:from=SAN:to=JFK:depart=2027-01-15:sort=price]", "flight line added", last);
  await page.reload({ waitUntil: "networkidle0" });
  await page.waitForFunction(() => document.querySelector('.key[data-intent="FLIGHTS"]'));
  expect((await copyText()).includes("[FLIGHTS:"), "pack and its lines kept across reload", await copyText());
  await press("#pk-reset");
  const after = await page.$$eval('.key[data-intent="FLIGHTS"]', (k) => k.length);
  expect(after === 0 && !(await copyText()).includes("FLIGHTS"), "removing packs drops their keys and lines", await copyText());

  // The stream survives a reload.
  await page.reload({ waitUntil: "networkidle0" });
  await page.waitForFunction(() => document.querySelectorAll(".key[data-intent]").length > 0);
  expect((await copyText()).split("\n").length === 2, "stream kept across reload", await copyText());

  // Agreements: the same 💰 is a different rune under each, nothing under none.
  const glyphOfKey = (name) => page.$eval(`.key[data-intent="${name}"] .g`, (g) => g.tagName === "IMG" ? g.alt : g.textContent).catch(() => null);
  const pick = async (name) => {
    await page.select("#ag-select", name);
    await page.waitForFunction((n) => document.querySelector("#ag-status").textContent.includes(n ? `agreement ${n}` : "No agreement"), {}, name);
  };
  const opts = await page.$$eval("#ag-select option", (os) => os.map((o) => o.value));
  expect(opts.includes("darjeeling-cafe") && opts.includes("sales-desk"), "shipped agreements are offered", opts);
  await pick("darjeeling-cafe");
  expect((await glyphOfKey("SALESLINE")) === "💰" && (await glyphOfKey("STOCKCHECK")) === "🌱",
    "darjeeling-cafe: 💰 is SALESLINE, 🌱 is STOCKCHECK", [await glyphOfKey("SALESLINE"), await glyphOfKey("STOCKCHECK")]);
  await page.reload({ waitUntil: "networkidle0" });
  await page.waitForFunction(() => document.querySelector('.key[data-intent="SALESLINE"]'));
  expect((await page.$eval("#ag-select", (s) => s.value)) === "darjeeling-cafe" && (await glyphOfKey("SALESLINE")) === "💰",
    "the agreement survives a reload", await page.$eval("#ag-select", (s) => s.value));
  await pick("sales-desk");
  expect((await glyphOfKey("REVENUE")) === "💰" && (await glyphOfKey("SALESLINE")) === null,
    "sales-desk: 💰 is REVENUE and the cafe's runes are gone", [await glyphOfKey("REVENUE"), await glyphOfKey("SALESLINE")]);
  // Glyph-form output reads under the agreement.
  await press("#clear");
  await press('.key[data-intent="REVENUE"]');
  await page.type("#f-start", "2026-11-01");
  await page.type("#f-end", "2026-11-30");
  await press("#ed-add");
  await press('[data-fmt="glyphs"]');
  expect((await copyText()) === "[💰:start=2026-11-01:end=2026-11-30]", "glyph form uses the agreement's 💰", await copyText());
  await press('[data-fmt="runes"]');
  // The runes-glyphs agreement: private-use code points, drawn by its own font.
  await pick("runes-glyphs");
  expect((await glyphOfKey("SEARCH")) === "\uee00", "runes-glyphs: SEARCH is U+EE00", await glyphOfKey("SEARCH"));
  expect(await page.$eval("#ag-key-row", (e) => e.hidden), "an agreement without rotation hides the key field", "shown");
  const drawn = await page.evaluate(async () => { await document.fonts.load('26px "Code Runes"', "\uee00"); return document.fonts.check('26px "Code Runes"', "\uee00"); });
  expect(drawn, "the Code Runes font loads and draws U+EE00", drawn);
  // The agreement's pictures draw the keys; the glyph text stays alt.
  const pic = await page.$eval('.key[data-intent="SEARCH"] .g', (g) => ({ tag: g.tagName, src: g.getAttribute("src"), alt: g.alt }));
  expect(pic.tag === "IMG" && pic.src.endsWith("glyphs/glyphs/search.svg") && pic.alt === "\uee00",
    "the agreement's picture is on the key, with the glyph as alt", pic);
  // Its patterns are listed, a tap inserts the stream, and a typed one decodes.
  const pats = await page.$$eval("#ag-patterns button", (bs) => bs.map((b) => b.textContent));
  expect(pats.length === 2 && pats.includes("👁✅"), "the agreement's patterns are listed", pats);
  await press("#clear");
  await press('#ag-patterns button[data-pattern="0"]');
  const inserted = await copyText();
  expect(inserted.includes("[REFLECT:subject=build:question=green]") && inserted.includes("[VERIFY:claim=green:evidence0=tests]"),
    "a tapped pattern inserts its stream", inserted);
  await page.type("#ag-decode", "👁✅");
  await page.waitForFunction(() => !document.getElementById("ag-decoded").hidden);
  const decoded = await page.$eval("#ag-decoded", (p) => p.textContent);
  expect(decoded.includes("[REFLECT:subject=build:question=green]"), "a typed pattern decodes", decoded);
  // A picture path that is a URL is refused: opening an agreement must not
  // fetch from another host.
  const badFile = join(tmpdir(), `cr-bad-pic-${process.pid}.json`);
  await writeFile(badFile, JSON.stringify({ name: "bad-pic", doc: "x", pictures: { SEARCH: "https://tracker.example/x.png" } }));
  await (await page.$("#agfile")).uploadFile(badFile);
  await page.waitForFunction(() => document.querySelector("#ag-status").textContent.includes("relative to the agreement"));
  const why = await page.$eval("#ag-status", (s) => s.textContent);
  expect(why.includes("want a path relative to the agreement, inside its folder"), "an absolute picture URL is refused", why);
  await rm(badFile, { force: true });
  // A rotating agreement: the key field, a turned glyph form, and decode.
  await pick("rotating-sales");
  expect(!(await page.$eval("#ag-key-row", (e) => e.hidden)), "a rotating agreement shows its key field", "hidden");
  await press("#clear");
  await press('.key[data-intent="SEARCH"]');
  await page.type("#f-target", "coffee");
  await press("#ed-add");
  await press('.key[data-intent="ASK"]');
  await page.type("#f-question", "why");
  await press("#ed-add");
  await press('[data-fmt="glyphs"]');
  const plain = await copyText();
  await page.type("#ag-key", "the agreed key");
  const turned = await copyText();
  expect(turned !== plain && turned.split("\n").length === 2, "the key turns the glyph form", [plain, turned]);
  const decode = async (v) => {
    await page.$eval("#ag-decode", (i, x) => { i.value = x; i.dispatchEvent(new Event("input", { bubbles: true })); }, v);
    return page.$eval("#ag-decoded", (p) => p.textContent);
  };
  const un = await decode(turned);
  expect(un.includes("[SEARCH:target=coffee]") && un.includes("[ASK:question=why]"), "decode turns it back", un);
  await page.$eval("#ag-key", (i) => (i.value = ""));
  await page.type("#ag-key", "a different key");
  const wrong = await decode(turned);
  expect(!wrong.includes("[SEARCH:target=coffee]"), "a wrong key reads differently", wrong);
  await press('[data-fmt="runes"]');
  await pick("");
  expect(await page.$eval("#ag-patterns", (p) => p.hidden), "no agreement: the pattern list is hidden", "shown");
  expect((await glyphOfKey("REVENUE")) === null && (await page.$$eval(".key", (ks) => ks.length)) === 24,
    "no agreement: back to the 24 standard keys", await page.$$eval(".key", (ks) => ks.length));

  // Phone width: no sideways scroll.
  for (const width of [360, 400, 720]) {
    await page.setViewport({ width, height: 800 });
    const over = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    expect(over <= 0, `no overflow at ${width}px`, over);
    if (shots && width === 400) {
      await press("#pk-travel");
      await page.waitForFunction(() => document.querySelector('.key[data-intent="FLIGHTS"]'));
      await press('.key[data-intent="FLIGHTS"]');
      await page.screenshot({ path: `${shots}/keyboard-phone.png`, fullPage: true });
    }
  }
} finally {
  await close();
}
console.log(fail ? `${fail} failed` : "all passed");
process.exit(fail ? 1 : 0);

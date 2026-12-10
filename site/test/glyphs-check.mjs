// Glyph book check: the model is DOM-free, so it runs in node.
// `node test/glyphs-check.mjs`. Covers defaults from the grammar, overrides,
// reset, agreed patterns (longest match), decoding, assets and JSON round trip.
import { GlyphBook, glyphHtml } from "../glyphs.js";

const spec = {
  packs: [
    {
      name: "core",
      intents: [
        { name: "SEARCH", glyph: "🔍️", doc: "Retrieve information" },
        { name: "VERIFY", glyph: "✅️", doc: "Check a claim" },
      ],
    },
  ],
};

let fail = 0;
const eq = (got, want, what) => {
  const ok = JSON.stringify(got) === JSON.stringify(want);
  if (!ok) fail++;
  console.log(`${ok ? "ok  " : "FAIL"} ${what}${ok ? "" : `  (got ${JSON.stringify(got)}, want ${JSON.stringify(want)})`}`);
};

const b = new GlyphBook(spec);
eq(b.glyphOf("SEARCH"), "🔍️", "default glyph comes from the grammar");
eq(b.entry("SEARCH").pack, "core", "an entry knows its pack");
eq(b.entry("NOPE"), null, "an unknown intent has no entry");

b.set("SEARCH", { glyph: "🔎" });
eq(b.glyphOf("SEARCH"), "🔎", "an override wins");
eq(b.decodeLine("[🔎:target=coffee]"), "[SEARCH:target=coffee]", "the override decodes");
eq(b.decodeLine("[🔍️:target=coffee]"), "[SEARCH:target=coffee]", "the grammar glyph still decodes");
b.reset("SEARCH");
eq(b.glyphOf("SEARCH"), "🔍️", "reset returns to the grammar");

b.addCustom({ glyph: "🦐🌻", meaning: "lunch" });
eq(b.decodeLine("🦐🌻"), "lunch", "an agreed pattern decodes");
b.addCustom({ glyph: "🦐🌻🧿", meaning: "the whole thing" });
eq(b.decodeLine("🦐🌻🧿"), "the whole thing", "the longest agreed pattern wins");
eq(b.decodeLine("🦐🌻 extra"), "lunch extra", "a prefix match keeps the rest");
eq(b.decodeLine("[❓:question=nope]"), null, "an unknown glyph is not guessed");
b.addCustom({ glyph: "🦐🌻", meaning: "second lunch" });
eq(b.custom.length, 2, "the same pattern is agreed once");

b.set("VERIFY", { asset: { type: "gif", src: "a.gif" } });
const html = glyphHtml(b.entry("VERIFY"));
eq(html.includes("<img") && html.includes('data-animated="true"'), true, "a GIF asset is an animated img");
eq(html.includes('alt="✅️"'), true, "the img keeps the glyph as alt text");
b.set("VERIFY", { glyph: "[bad:glyph]" });
eq(b.glyphOf("VERIFY"), "badglyph", "a glyph can't carry the stream's delimiters");
b.set("VERIFY", { glyph: '<x&"' });
eq(glyphHtml(b.entry("VERIFY")).includes("&lt;x&amp;&quot;"), true, "glyph text is escaped");

const round = new GlyphBook(spec, JSON.parse(JSON.stringify(b.toJSON())));
eq(round.custom.length, b.custom.length, "a round trip keeps the agreed patterns");
eq(round.glyphOf("VERIFY"), b.glyphOf("VERIFY"), "a round trip keeps the overrides");
round.set("NOPE", { glyph: "x" });
eq(round.overrides.NOPE, undefined, "an unknown intent is ignored");

console.log(fail ? `${fail} failed` : "all passed");
process.exit(fail ? 1 : 0);

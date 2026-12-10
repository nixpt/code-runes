# Agreements

A glyph means nothing on its own. 💰 is sales `REVENUE` only because both
sides loaded the sales pack; to anyone else it's an emoji. An **agreement**
writes that understanding down: which packs are in force, and which glyph
stands for which rune.

- Inside one agreement, a glyph has exactly one meaning; otherwise nobody
  could read it back.
- Between agreements, the same glyph can mean different things. A café's 💰
  can be one item's takings while a sales desk's 💰 is a quarter's revenue.
- Without the agreement, a glyph stream reads as noise. That is a feature: the
  meaning lives with the people who agreed on it.

## The file

`agreements/NAME.json`:

```json
{
  "name": "darjeeling-cafe",
  "doc": "A cafe's till and pantry: 💰 is one item's takings, 🌱 asks what stock is fresh",
  "packs": ["../packs/cafe.json"],
  "glyphs": {
    "SALESLINE": "💰",
    "STOCKCHECK": "🌱"
  },
  "pictures": {
    "SALESLINE": "pics/till.svg"
  },
  "patterns": [
    {"glyphs": "🧾🪙", "means": "a sale", "stream": "[SALESLINE:date=2026-12-10:item=tea]"}
  ]
}
```

| Key | Meaning |
|---|---|
| `name` | 1 to 64 of `a-z`, `0-9`, `-`. Envelopes cite it; the file is named after it. |
| `doc` | One line: who agreed, and for what. |
| `packs` | Pack files, relative to the agreement file. Core and code are always loaded. |
| `glyphs` | Optional. Intent name → the glyph it carries here. Any intent can be given one, core and code included. |
| `pictures` | Optional. Intent name → a picture for its key (`.svg`, `.png` or `.gif`), relative to the agreement file. Display only: the glyph text stays the glyph. |
| `patterns` | Optional. Agreed glyph sequences that stand for a rune stream. |

## Patterns

A pattern is a glyph sequence that stands for a whole rune stream:

```json
{"glyphs": "👁✅", "means": "look at it, then check it",
 "stream": "[REFLECT:subject=build:question=green]\n[VERIFY:claim=green:evidence0=tests]"}
```

A line that is exactly a pattern, after trimming and ignoring U+FE0F (so
`👁✅` and `👁️✅️` are the same), expands to its stream in `unglyph`, `check`,
`explain`, `glyphs`, the prompt hook, and the keyboard's decode. Other lines
pass through untouched. Without the agreement the pattern means nothing: it
stays text, like a glyph without its font.

A pattern is checked when the agreement loads, and every failure is an error:

- `glyphs` is a valid glyph sequence: no whitespace, no `:` `[` `]` `=`, at
  most 32 bytes;
- the same pattern (U+FE0F ignored) appears twice;
- the pattern is already an intent's glyph in force: a line would mean two things;
- `means` is one line;
- `stream` parses and lints clean under the agreement's grammar.

## Pictures

`pictures` gives an intent's key a drawing:

```json
"pictures": {"SEARCH": "glyphs/glyphs/search.svg"}
```

The path is relative to the agreement file and must be `.svg`, `.png` or
`.gif`; the intent must exist under the agreement, and the CLI checks the
file exists. It must stay inside the agreement's folder: a URL with a scheme
(`https:`, `data:`), a leading `/` or `\`, a `..` segment or a backslash is
refused, so opening an agreement never fetches from another host. It is display only: the glyph text is still what is copied, and
`alt` is the glyph. A GIF animates where the renderer allows it. The
[runes-glyphs](../agreements/runes-glyphs.json) agreement uses this for its
11 core intents.

## Using one

```text
$ code-runes unglyph --agreement agreements/sales-desk.json '[💰:start=2026-11-01:end=2026-11-30]'
[REVENUE:start=2026-11-01:end=2026-11-30]

$ code-runes unglyph --agreement agreements/darjeeling-cafe.json \
    '[💰:date=2026-12-10:item=first flush darjeeling tea:qty=16:revenue=INR2880]'
[SALESLINE:date=2026-12-10:item=first flush darjeeling tea:qty=16:revenue=INR2880]

$ code-runes check '[💰:start=2026-11-01:end=2026-11-30]'
1: error: unknown intent "💰"
```

`--agreement FILE` works with every command, and `CODE_RUNES_AGREEMENT=FILE`
sets it for every run, the prompt hook and the MCP server included.
`--pack` files still add packs on top.

To check an agreement, alone or with packs you might add to it:

```text
$ code-runes packs check --agreement agreements/darjeeling-cafe.json packs/sales.json
glyph 💰 is used by both SALESLINE and REVENUE; free for REVENUE: 🧾 🪙 💳
1 clash(es): these packs can't load together under agreement darjeeling-cafe
```

## In the keyboard

The [rune keyboard](https://nixpt.github.io/code-runes/keyboard.html) has an
**Agreement** picker with the shipped agreements, and **Load an agreement** for
your own file. Under an agreement the keys, the tape and the copied glyph form
all use its glyphs; the choice is kept across reloads, and *None* (or *Remove
packs*) goes back to the standard glyphs. In a file loaded from disk, pack paths
resolve against the site's `agreements/` folder, so `"../packs/cafe.json"` finds
a shipped pack; a pack can also be written inline, as the object itself. Picture
paths resolve the same way, and the keys and tape rows show the `<img>` with the
glyph as `alt`. An agreement with `patterns` lists them under the picker: tap
one to insert its stream, or type one into **Decode a pattern** to read it.

## Envelopes

An envelope names the agreement its stream was written under:

```json
{"id": "m1", "from": {"name": "till"}, "runes": "[REVENUE:start=2026-11-01:end=2026-11-30]",
 "confidence": 0.9, "agreement": "sales-desk"}
```

`code-runes envelope` refuses an envelope whose agreement isn't the one loaded,
with no agreement counting as one. The runes inside an envelope are always in
their ASCII form, so the names are exact; the agreement still decides which
packs exist and how the reader shows them as glyphs.

## Which glyphs can be used

A glyph is any short symbol: no spaces, no `:` `[` `]` `=`, at most 32 bytes.

- **Emoji.** About 1,400 distinct pictures, of which about 110 are faces. Use
  whole emoji. A skin-tone or gender variant is the same base emoji with a
  modifier and is easy to mistake for it.
- **Platform styles don't count.** Apple's, Samsung's and Google's 😍 are
  different drawings of one code point. The receiver can't tell which drawing
  the sender saw, so they can't carry different meanings.
- **Other scripts and symbols.** Letters and signs from any script (क, ॐ, ☸,
  ⌘, ⚙) work like emoji, as long as the readers' fonts draw them.
- **Your own glyphs.** Unicode's Private Use Areas (U+E000–U+F8FF, and planes
  15 and 16, about 137,000 code points) are left for exactly this: assign
  code points, draw them in your own font, and name them in an agreement.
  Machines and models read them as code points, so meaning works everywhere.
  People see them only where your font is installed; elsewhere they show as
  boxes.
  `agreements/runes-glyphs.json` is a worked example: the 11 core runes drawn
  in one style at `U+EE00`–`U+EE0A`, with the font and its build script in
  `agreements/glyphs/`. The keyboard loads the font for that range only.

## Glyphs and chromatessera's tiles

These glyphs are plain labels: one symbol names one rune, and the agreement
says which. Colour-coded tiles of the chromatessera kind are a different
idea: the picture *encodes* bytes, with error correction, so a camera can read
the data back with no agreement at all. The two can combine, with a whole rune
stream carried as a tile's payload, but a tile is a transport for runes, not a
glyph for one.

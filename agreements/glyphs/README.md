# Runes glyph font

Eleven drawings for the eleven core intents, one style, named in
[`../runes-glyphs.json`](../runes-glyphs.json). The font is the picture; the
agreement is the meaning. Neither is a Unicode assignment.

## What is here

| File | What it is |
|---|---|
| `registry.json` | The source: block, licence, and each intent's name, code point and meaning. |
| `build.py` | Draws the glyphs, writes `glyphs/*.svg`, builds the font, checks it, writes `preview.html` and the agreement. Needs only fontTools. |
| `glyphs/*.svg` | One drawing per intent, generated (see `build.py` for the shapes). |
| `runes-glyphs.ttf` | The built font: family "Code Runes", 1000 units/em. |
| `preview.html` | Every glyph in the font next to its SVG source. |
| `../runes-glyphs.json` | The agreement: intent → the PUA code point it carries. |

Rebuild everything with:

```sh
python3 build.py
```

Open `preview.html` to see the result; `code-runes check` the agreement with:

```sh
code-runes packs check --agreement ../runes-glyphs.json
```

## The block

`U+EE00..U+EE7F` is reserved for code-runes by agreement, not by Unicode.
The reasoning:

- The BMP Private Use Area is the safe place for text that must survive
  terminals, editors and agents. Planes 15 and 16 work too, but UTF-16
  surrogate pairs and some tools make them riskier.
- `U+EE00..U+EEFF` is marked "reserved for hacks and corporate use" by the
  Under-ConScript Unicode Registry, so it is explicitly a free-for-all zone.
- The documented occupants of the BMP PUA are elsewhere: Nerd Fonts,
  Powerline (`E0A0..E0B3`), Font Awesome (`F000..`), Material Design Icons
  (moved to plane 15), and Apple's corporate zone (`F400..F8FF`).

A reservation is social. Another project can still assign `U+EE00`; the only
defence is publishing the agreement and checking other published ones. Never
reuse a code point for a new meaning: add a new one and deprecate the old.

## Use

```bash
# decode a stream written in the glyphs: U+EE00 is SEARCH in this agreement
CODE_RUNES_AGREEMENT=agreements/runes-glyphs.json \
  code-runes unglyph $'[\uee00:target=coffee_shop]'
# -> [SEARCH:target=coffee_shop]
```

`site/build.sh` copies the agreement and its font to `site/agreements/`, so the
rune keyboard's Agreement picker offers `runes-glyphs` too. A person and an
agent share one file. Install `runes-glyphs.ttf` to see the pictures instead
of boxes.

## Limits

- A PUA character has no Unicode name. Screen readers, search and spell
  check cannot describe it; always carry the ASCII intent alongside.
- Some tools strip PUA from input or output, and a missing font shows tofu.
  Keep the ASCII rune stream as the wire format; the glyphs are a display
  layer.
- General category `Co`, East Asian Width `Ambiguous`: width in a terminal is
  not guaranteed.
- The same code point can mean something else in another font or agreement.
  That is why the agreement file, not the code point, is the memory.

## Next steps

- A glyph for the code pack and for gestures, once the core set settles.
- Colour: `COLRv1` for browsers, or `CBDT` for renderers that support it
  (noonoo-ttf reads CBDT) if a desktop on-screen keyboard is built.
- A test that a font's cmap matches the agreement, and that every SVG source
  has a glyph (the build already checks code points, names, em-box bounds and
  cmap round trip).

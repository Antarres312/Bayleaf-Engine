# Fonts

A project's fonts are its `.ttf` and `.otf` files. Game interfaces draw their text in them, Text
Labels draw words in the world with them, and an exported game takes them along. The editor's own
text is not affected: it keeps the Craft apps' font stack (`crates/ui-egui/src/fonts.rs`).

## A font as an asset

The Project panel shows a font with an "Aa" page; the Inspector shows a line of text in it, its
family and style names, weight, slant, glyph count and whether its maker lets a game carry it (its
OS/2 embedding permissions), and its import settings:

- **Characters**: the ranges baked ahead (Digits and Punctuation, Latin, Latin Extended, Greek,
  Cyrillic) and **More Characters**, written out (a title's letters, a language's own).
- **Atlas Size**: 256 to 4096 pixels a side.
- **Atlas Holds**: a **Distance Field** (how far each pixel is from the letters' edge: sharp at
  any size, and outlines grow out of it) or **Coverage** (how much of each pixel the letters cover:
  exact at the size baked, for pixel fonts).

The settings live beside the font, in its `.bimport` file (`{"font": {ranges, text?, atlasSize,
atlas}}`, import settings version 4; older files still read). The engine bakes the chosen
characters into one single-channel picture, the atlas, with our own distance-field code from the
font's outlines (`crates/assets/src/font.rs`, `font/sdf.rs`, `font/pack.rs`); a character outside
them is drawn into a page of its own the first time text needs it, and pages grow as they fill.
Pairs of letters the font moves closer or apart (its `kern` and `GPOS` pair adjustments) are kept
with the atlas.

Text in a script read from right to left, or whose letters join or stack (Hebrew, Arabic, the
scripts of India and South-East Asia, letters with combining marks), is shaped instead: `harfrust`
picks the font's own form of each letter where it meets its neighbours, and the Unicode
bidirectional algorithm (`unicode-bidi`) puts each line in display order, so a Hebrew sentence
starts on the right and a Latin word inside it still reads left to right. Lines of such text wrap
between words in reading order. Shaped glyphs are drawn into the atlas's further pages by their
glyph id the first time they show. Both crates are already in the build through egui's text
(MIT, and MIT or Apache-2.0).

The atlas is kept in the project's `.build/fonts` folder, under the font's own path: the picture
(`<font>.batlas.png`) and a JSON file of our own format (`<font>.batlas`: `format: "bayleaf.fontAtlas"`,
`version: 1`, the key, kind, sizes, line metrics, each glyph's place and the kerning pairs). Its key
is a hash of the font's bytes and its settings, so changing either bakes it again; Bake Atlas Now
(`asset.font.rebuild`) bakes it at once instead of when text first draws in the font.

Fonts are read with `skrifa`, which egui's text already brings into the build (MIT or Apache-2.0).

## Fonts of game text

Project Settings' game text holds the fonts (the Game Text panel's Fonts section, or
`text.font.set`): the **Game Font**, which the game's text draws in, and a font for each language
that needs its own (`settings.text.font` and `settings.text.fonts`, project format 24). While the
game plays in a language, a language's own font takes the game font's place; with neither, text
draws in the built-in face.

An interface style chooses a font with three properties (interface and style format 5; a file
that uses them is written as version 5, and older files still read):

| Property | Values |
|---|---|
| `fontFamily` | `default` (the game's font), or a font file of the project, like `fonts/Title.ttf` |
| `fontWeight` | `normal` (400), `bold` (700), or 100 to 900 |
| `italic` | `true` or `false` |

A weight or slant the named file lacks takes the file of its family beside it that has it (the
nearest weight, the slant asked for). The Game view, the interface preview and the player (native
and in the browser) draw and measure interface text with the same fonts, so a layout wraps where the
game wraps it. A letter a font lacks falls back to the editor's own faces.

The language menu (an element bound to `language:menu`) writes each language's name in that
language's own font, so a menu offering 日本語 shows it in a Japanese face even while the game plays
in English.

### Which faces a game needs

A font covers the scripts it was drawn for. Latin, Greek and Cyrillic faces are common; Chinese,
Japanese and Korean need faces of their own, much larger (several MiB each), and so do Arabic,
Hebrew, Devanagari, Thai and the other scripts of South and South-East Asia. storytold/craft-fonts
holds faces whose licences let a game carry them: for example Noto Sans CJK SC for Chinese, BIZ UD
PGothic for Japanese, Nanum Gothic for Korean, and Noto Sans Arabic, Hebrew, Devanagari or Thai.
Give each such language its own font in the Fonts section. The export check says when a language
has letters (its name, or its game texts) that no font drawing it has.

## Text in the world: Text Label

A **Text Label** (`textLabel`, Add Component > Rendering > Text Label; scene format 70) draws words
in the object's XY plane, the block's middle on the object (its left or right edge when aligned so):

| Field | |
|---|---|
| `text` | the words; `{name}` is filled from the game's values while it plays |
| `key` | a game text key, shown in the language the game plays in instead of `text` |
| `font` | a font file of the project; empty for the game's font for the language, else the built-in face |
| `size` | the height of an em, in scene units |
| `color` | linear RGBA |
| `outline`, `outlineColor` | how far an outline reaches, as a share of the size (0 to 0.1), and its colour |
| `align` | `left`, `center` or `right` |
| `wrap` | lines break at spaces before growing wider than this, in scene units; 0 never |
| `faceCamera` | turns to face the camera instead of staying in the object's plane |

`bayleaf-render` lays the text out from the font's atlas (kerning included) into a quad per
glyph (`crates/render/src/text.rs`), drawn by the text path with `shaders/text.wgsl`: the distance
field's edge is found at any size, softened over about a screen pixel, with the outline grown from
it. Labels draw after the other see-through things, farthest first, hidden by solid shapes in front
of them. The Scene view, the Game view and the player draw them; the Scene view and the Game view
fall back to the editor's face when the label and the game name no font, and pictures drawn
without a window (`scene.render`, the CLI) fall back to the program's built-in face: Inter Regular
from storytold/craft-fonts, embedded when the engine is built with `CRAFT_FONTS_DIR` naming a
craft-fonts checkout (`crates/engine/build.rs`). A build without one has no built-in face, and the
picture's warnings say so and how to get it. Outside play mode a label with a key shows the key's
text in the project's default language, as the game would, read again a second after the text
tables change; a key no table has shows the label's `text`, and with none the key itself.
Dropping a font into the scene (`scene.file.place`)
makes an object with a Text Label in it. A label whose font lacks some letters leaves them out and
the frame says which.

## Export

An export takes the project's fonts along, and beside each its atlas (`<font>.batlas` and
`<font>.batlas.png`), so the game draws its text without baking it first. The export check warns
about a font whose maker does not let a game carry it (embedding restricted, or only for previewing
and printing documents), about fonts Project Settings name that are not there, and about a language
whose letters no font that draws it has.

## Agents

`asset.font.list` lists the project's fonts with their names, weight, slant, glyph count and
embedding; `asset.font.rebuild` (`{path}`) bakes a font's atlas now and says how many glyphs and
kerning pairs it holds; `asset.font.covers` (`{path, text}`) gives the characters of a text a font
lacks. Import settings change with `asset.importSettings.set` (`{path, settings: {font: {...}}}`),
the game's fonts with `text.font.set` (`{language?, font}`), and Text Labels with
`scene.component.*`. Each command reads and writes only inside the automation roots.

## Not yet

- A build without `CRAFT_FONTS_DIR` (and the web player) has no built-in face: Text Labels in its
  headless pictures draw only in a font the label or the game names.
- Text Labels sort among themselves, after the other see-through things, not interleaved with them.

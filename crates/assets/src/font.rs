//! Fonts for games: `.ttf` and `.otf` files in a project. Reading one gives its names, weight,
//! style, glyph count and what its maker allows ([`FontInfo`]). Importing one bakes an atlas: the
//! glyphs of the character ranges its import settings choose, drawn once into one picture, so
//! text in the world draws from a single texture. The atlas holds signed distance fields by
//! default (the edge stays sharp at any size), or plain coverage for one size. Glyphs outside the
//! baked ranges are drawn into further pages when text first needs them ([`FontFace::glyph`]).
//!
//! Text in a right-to-left script or one whose letters join or stack (Arabic, Hebrew with its
//! points, the scripts of India and South-East Asia) is shaped with `harfrust` and put in
//! display order by the Unicode bidirectional algorithm (`unicode-bidi`): its glyphs are the
//! font's own forms of the letters where they meet, drawn by their glyph id. Other text is laid
//! out letter by letter with the kerning baked with the atlas.
//!
//! A baked atlas is kept in two files of our own: its picture (`.batlas.png`) and its glyphs'
//! places, sizes and kerning (`.batlas`, JSON, [`ATLAS_FORMAT`]). They sit in the project's
//! `.build/fonts` folder, or beside the font in an exported game, and carry a key of the font's
//! bytes and its settings: a change to either bakes the atlas again.

pub mod pack;
pub mod sdf;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use read_fonts::TableProvider;
use serde::{Deserialize, Serialize};
use skrifa::MetadataProvider;
use skrifa::instance::{LocationRef, Size};

use crate::import::{AtlasKind, FontImport};

/// File extensions of fonts.
pub const FONT_EXTENSIONS: &[&str] = &["ttf", "otf"];
pub const ATLAS_FORMAT: &str = "bayleaf.fontAtlas";
/// Version of the atlas file.
pub const ATLAS_VERSION: u32 = 1;
/// The atlas file's extension, after the font's own (`title.ttf.batlas`); its picture adds `.png`.
pub const ATLAS_EXTENSION: &str = "batlas";
/// Where a project keeps its baked atlases, relative to the project folder.
pub const CACHE_FOLDER: &str = ".build/fonts";
/// Largest font file read, in bytes.
pub const MAX_FONT_BYTES: u64 = 64 << 20;
/// Largest atlas file read, in bytes.
const MAX_ATLAS_BYTES: u64 = 32 << 20;
/// Most glyphs drawn on demand into one face's further pages.
const MAX_EXTRA_GLYPHS: usize = 20_000;
/// The atlas sides import settings may choose.
pub const ATLAS_SIZES: [u32; 5] = [256, 512, 1024, 2048, 4096];

/// Whether `path` names a font file.
pub fn is_font(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| FONT_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// What a font's maker allows done with it once it is in a game (the OS/2 table's `fsType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Embedding {
    /// May be packed into a game and installed.
    Installable,
    /// May be packed and used, also for editing text.
    Editable,
    /// May be packed only to show and print documents.
    PreviewAndPrint,
    /// May not be packed into anything without the maker's leave.
    Restricted,
    /// Only its bitmaps may be packed, not its outlines.
    BitmapOnly,
}

impl Embedding {
    pub fn from_fs_type(fs_type: u16) -> Self {
        if fs_type & 0x0200 != 0 {
            Embedding::BitmapOnly
        } else if fs_type & 0x0008 != 0 {
            Embedding::Editable
        } else if fs_type & 0x0004 != 0 {
            Embedding::PreviewAndPrint
        } else if fs_type & 0x0002 != 0 {
            Embedding::Restricted
        } else {
            Embedding::Installable
        }
    }

    /// Whether a game may carry the font as it is.
    pub fn allows_games(self) -> bool {
        matches!(self, Embedding::Installable | Embedding::Editable)
    }
}

/// The OS/2 table's `fsType` of a font file, read straight from its table directory; `None`
/// when the file has no OS/2 table or is not a font.
pub fn fs_type(bytes: &[u8]) -> Option<u16> {
    let read16 = |at: usize| bytes.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    let read32 = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    // A collection: its first font's directory.
    let start = if bytes.get(0..4) == Some(b"ttcf") { read32(12)? as usize } else { 0 };
    let tables = read16(start + 4)? as usize;
    (0..tables.min(512)).find_map(|i| {
        let record = start + 12 + i * 16;
        (bytes.get(record..record + 4)? == b"OS/2").then_some(())?;
        read16(read32(record + 8)? as usize + 8)
    })
}

/// What a font file says about itself.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontInfo {
    /// Its family's name (`Source Sans 3`).
    pub family: String,
    /// Its face in the family (`Bold Italic`).
    pub style: String,
    /// 100 (thin) to 900 (black); 400 is regular, 700 bold.
    pub weight: u16,
    pub italic: bool,
    /// How many glyphs it has.
    pub glyphs: u32,
    pub fs_type: u16,
    pub embedding: Embedding,
}

fn face(bytes: &[u8]) -> Result<skrifa::FontRef<'_>, String> {
    skrifa::FontRef::from_index(bytes, 0).map_err(|e| format!("not a font this engine reads: {e}"))
}

fn name(font: &skrifa::FontRef<'_>, ids: &[skrifa::string::StringId]) -> String {
    ids.iter().find_map(|id| font.localized_strings(*id).english_or_first().map(|s| s.to_string()).filter(|s| !s.trim().is_empty())).unwrap_or_default()
}

/// Reads what `bytes`, a font file, says about itself.
pub fn font_info(bytes: &[u8]) -> Result<FontInfo, String> {
    use skrifa::string::StringId;
    let font = face(bytes)?;
    let attributes = font.attributes();
    let glyphs = font.maxp().map(|m| u32::from(m.num_glyphs())).map_err(|e| format!("not a font this engine reads: {e}"))?;
    let fs_type = fs_type(bytes).unwrap_or(0);
    Ok(FontInfo {
        family: name(&font, &[StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME]),
        style: name(&font, &[StringId::TYPOGRAPHIC_SUBFAMILY_NAME, StringId::SUBFAMILY_NAME]),
        weight: attributes.weight.value().round().clamp(1.0, 1000.0) as u16,
        italic: attributes.style != skrifa::attribute::Style::Normal,
        glyphs,
        fs_type,
        embedding: Embedding::from_fs_type(fs_type),
    })
}

/// The characters of `text` that `bytes`, a font file, has no glyph for (each once, spaces and
/// line breaks aside).
pub fn missing(bytes: &[u8], text: &str) -> Result<Vec<char>, String> {
    let font = face(bytes)?;
    let charmap = font.charmap();
    let mut seen = HashSet::new();
    Ok(text.chars().filter(|c| !c.is_whitespace() && !c.is_control() && seen.insert(*c) && charmap.map(*c).is_none_or(|g| g.to_u32() == 0)).collect())
}

/// Ranges of characters an atlas may bake ahead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CharRange {
    /// Digits, the space and punctuation.
    Digits,
    /// Basic Latin and Latin-1 letters (English, French, German, Spanish ...).
    Latin,
    /// Latin Extended-A and B (Polish, Czech, Turkish, Vietnamese's base letters ...).
    LatinExtended,
    Greek,
    Cyrillic,
}

impl CharRange {
    pub const ALL: [CharRange; 5] = [CharRange::Digits, CharRange::Latin, CharRange::LatinExtended, CharRange::Greek, CharRange::Cyrillic];

    /// Its characters.
    pub fn chars(self) -> Vec<char> {
        // First and last code point of each run.
        let ranges: &[(u32, u32)] = match self {
            CharRange::Digits => &[(0x20, 0x40), (0x5B, 0x60), (0x7B, 0x7E)],
            CharRange::Latin => &[(0x20, 0x7E), (0xA0, 0xFF)],
            CharRange::LatinExtended => &[(0x100, 0x24F)],
            CharRange::Greek => &[(0x370, 0x3FF)],
            CharRange::Cyrillic => &[(0x400, 0x4FF)],
        };
        ranges.iter().flat_map(|(first, last)| *first..=*last).filter_map(char::from_u32).collect()
    }
}

/// One glyph of an atlas: where it is in its page and how it sits on the line.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GlyphPlace {
    /// The character, as its code point.
    pub ch: u32,
    /// Its box in the page, in pixels from the page's top left; 0 wide for a glyph without ink.
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    /// From the pen to the box's left edge, and from the line's baseline up to its top edge, in ems.
    pub left: f32,
    pub top: f32,
    /// How far the pen moves on after it, in ems.
    pub advance: f32,
}

/// A pair of characters set closer together (or further apart) than their advances say.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kerning {
    pub left: u32,
    pub right: u32,
    /// Added to the left one's advance, in ems.
    pub amount: f32,
}

/// The atlas file (`.batlas`): everything of a baked atlas but its picture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AtlasFile {
    pub format: String,
    pub version: u32,
    /// The font's bytes and its import settings, hashed: the atlas is baked again when it differs.
    pub key: String,
    pub kind: AtlasKind,
    /// Pixels per em the glyphs were drawn at.
    pub em: f32,
    /// Pixels the distance field reaches either side of the edge; 0 for coverage.
    pub spread: f32,
    pub width: u32,
    pub height: u32,
    /// Above and below the baseline (below is negative) and between lines, in ems.
    pub ascent: f32,
    pub descent: f32,
    pub line_gap: f32,
    pub glyphs: Vec<GlyphPlace>,
    #[serde(default)]
    pub kerning: Vec<Kerning>,
}

impl AtlasFile {
    pub fn from_text(text: &str) -> Result<Self, String> {
        let file: Self = serde_json::from_str(text).map_err(|e| format!("broken font atlas: {e}"))?;
        if file.format != ATLAS_FORMAT {
            return Err(format!("not a font atlas: the format is {:?}", file.format));
        }
        if file.version > ATLAS_VERSION {
            return Err(format!("font atlas version {} is newer than this engine reads ({ATLAS_VERSION})", file.version));
        }
        if !ATLAS_SIZES.contains(&file.width) || file.height == 0 || file.height > file.width || !(file.em.is_finite() && file.em > 0.0) {
            return Err("a font atlas's size is not one the engine makes".to_owned());
        }
        if file.glyphs.iter().any(|g| g.x.saturating_add(g.w) > file.width || g.y.saturating_add(g.h) > file.height) {
            return Err("a glyph of the font atlas lies outside its picture".to_owned());
        }
        Ok(file)
    }

    pub fn to_text(&self) -> String {
        let mut text = serde_json::to_string(self).unwrap_or_default();
        text.push('\n');
        text
    }
}

/// A baked atlas: its file and its picture, one byte a pixel (rows top first).
#[derive(Clone, Debug, PartialEq)]
pub struct FontAtlas {
    pub file: AtlasFile,
    pub pixels: Vec<u8>,
}

impl FontAtlas {
    /// Its picture as a PNG, the value in every channel's alpha over white.
    pub fn png(&self) -> Result<Vec<u8>, String> {
        crate::encode_png(self.file.width, self.file.height, &white_with_alpha(&self.pixels))
    }

    /// An atlas from its two files; refused when the picture does not match the file.
    pub fn from_files(text: &str, png: &[u8]) -> Result<Self, String> {
        let file = AtlasFile::from_text(text)?;
        let image = crate::decode_png(png)?;
        if (image.width, image.height) != (file.width, file.height) {
            return Err("the font atlas's picture is not the size its file says".to_owned());
        }
        let pixels = image.rgba.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
        Ok(Self { file, pixels })
    }
}

fn white_with_alpha(values: &[u8]) -> Vec<u8> {
    values.iter().flat_map(|v| [255, 255, 255, *v]).collect()
}

/// A stable 64-bit hash (FNV-1a), the same on every system and build.
fn fnv(parts: &[&[u8]]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for part in parts {
        for byte in *part {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// The key an atlas of `bytes` baked with `settings` carries.
pub fn atlas_key(bytes: &[u8], settings: &FontImport) -> String {
    let settings = serde_json::to_string(settings).unwrap_or_default();
    format!("{:016x}-{ATLAS_VERSION}", fnv(&[bytes, settings.as_bytes()]))
}

/// A glyph drawn: its picture and where it sits, in pixels at the drawn size.
struct Drawn {
    w: u32,
    h: u32,
    pixels: Vec<u8>,
    left: f32,
    top: f32,
    advance: f32,
}

/// How glyphs are drawn: kind, pixels per em and the field's reach.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drawing {
    kind: AtlasKind,
    em: f32,
    spread: f32,
}

impl Drawing {
    /// Empty pixels round a glyph's ink: the field's reach, or one for coverage.
    fn pad(&self) -> f32 {
        match self.kind {
            AtlasKind::Distance => self.spread.ceil() + 1.0,
            AtlasKind::Coverage => 1.0,
        }
    }
}

/// Draws one glyph; `None` when the font has no outline for it (it may still advance the pen).
fn draw_glyph(font: &skrifa::FontRef<'_>, glyph: skrifa::GlyphId, how: Drawing) -> Drawn {
    let advance = font.glyph_metrics(Size::new(how.em), LocationRef::default()).advance_width(glyph).unwrap_or(0.0);
    let mut pen = sdf::Flattener::default();
    let drawn = font
        .outline_glyphs()
        .get(glyph)
        .and_then(|outline| outline.draw(skrifa::outline::DrawSettings::unhinted(Size::new(how.em), LocationRef::default()), &mut pen).ok());
    let outline = pen.finish();
    let empty = Drawn { w: 0, h: 0, pixels: Vec::new(), left: 0.0, top: 0.0, advance };
    let (Some(_), Some((lo, hi))) = (drawn, outline.bounds()) else { return empty };
    let pad = how.pad();
    let (left, top) = (lo[0].floor() - pad, hi[1].ceil() + pad);
    let (w, h) = ((hi[0].ceil() + pad - left).max(1.0) as u32, (top - (lo[1].floor() - pad)).max(1.0) as u32);
    // A broken outline far out of its box is not drawn at a size that would fill the memory.
    if w > 1024 || h > 1024 {
        return empty;
    }
    let frame = sdf::Frame { left, top, width: w, height: h };
    let pixels = match how.kind {
        AtlasKind::Distance => sdf::distance_field(&outline, frame, how.spread),
        AtlasKind::Coverage => sdf::coverage(&outline, frame),
    };
    Drawn { w, h, pixels, left, top, advance }
}

/// The glyph `ch` maps to, or `None` when the font has none (glyph 0).
fn glyph_of(font: &skrifa::FontRef<'_>, ch: char) -> Option<skrifa::GlyphId> {
    font.charmap().map(ch).filter(|g| g.to_u32() != 0)
}

/// The characters `settings` bake ahead, each once, in code order.
pub fn baked_chars(settings: &FontImport) -> Vec<char> {
    let mut chars: Vec<char> = settings.ranges.iter().flat_map(|r| r.chars()).chain(settings.text.chars().filter(|c| !c.is_control())).collect();
    chars.sort_unstable();
    chars.dedup();
    chars
}

/// Bakes an atlas of `bytes`, a font file, as `settings` say: the glyphs of their ranges and text
/// that the font has, as large as fit in one page of the chosen size.
pub fn bake(bytes: &[u8], settings: &FontImport) -> Result<FontAtlas, String> {
    settings.validate()?;
    let font = face(bytes)?;
    let size = settings.atlas_size;
    let glyphs: Vec<(char, skrifa::GlyphId)> = baked_chars(settings).into_iter().filter_map(|c| glyph_of(&font, c).map(|g| (c, g))).collect();
    // The largest size that fits, from a size that keeps the field smooth down from there.
    let mut em = match settings.atlas {
        AtlasKind::Distance => 48.0f32,
        AtlasKind::Coverage => 32.0,
    };
    loop {
        let how = Drawing { kind: settings.atlas, em, spread: (em / 8.0).max(2.0) };
        if let Some(atlas) = try_bake(&font, &glyphs, how, size, settings.clone(), bytes)? {
            return Ok(atlas);
        }
        if em <= 8.0 {
            return Err(format!("the chosen characters do not fit an atlas of {size} x {size} pixels; choose fewer, or a larger atlas"));
        }
        em = (em * 0.8).floor().max(8.0);
    }
}

fn try_bake(
    font: &skrifa::FontRef<'_>,
    glyphs: &[(char, skrifa::GlyphId)],
    how: Drawing,
    size: u32,
    settings: FontImport,
    bytes: &[u8],
) -> Result<Option<FontAtlas>, String> {
    let mut shelves = pack::Shelves::new(size, size, 1);
    let mut pixels = vec![0u8; (size * size) as usize];
    let mut places = Vec::with_capacity(glyphs.len());
    for (ch, glyph) in glyphs {
        let drawn = draw_glyph(font, *glyph, how);
        let (x, y) = if drawn.w == 0 {
            (0, 0)
        } else {
            let Some(at) = shelves.place(drawn.w, drawn.h) else { return Ok(None) };
            blit(&mut pixels, size, at, &drawn);
            at
        };
        places.push(GlyphPlace {
            ch: u32::from(*ch),
            x,
            y,
            w: drawn.w,
            h: drawn.h,
            left: drawn.left / how.em,
            top: drawn.top / how.em,
            advance: drawn.advance / how.em,
        });
    }
    let metrics = font.metrics(Size::new(1.0), LocationRef::default());
    let kerning = kerning_pairs(font, glyphs);
    let file = AtlasFile {
        format: ATLAS_FORMAT.to_owned(),
        version: ATLAS_VERSION,
        key: atlas_key(bytes, &settings),
        kind: how.kind,
        em: how.em,
        spread: if how.kind == AtlasKind::Distance { how.spread } else { 0.0 },
        width: size,
        height: size,
        ascent: metrics.ascent,
        descent: metrics.descent,
        line_gap: metrics.leading,
        glyphs: places,
        kerning,
    };
    Ok(Some(FontAtlas { file, pixels }))
}

fn blit(pixels: &mut [u8], width: u32, (x, y): (u32, u32), drawn: &Drawn) {
    for row in 0..drawn.h {
        let from = (row * drawn.w) as usize;
        let to = ((y + row) * width + x) as usize;
        if let (Some(target), Some(source)) = (pixels.get_mut(to..to + drawn.w as usize), drawn.pixels.get(from..from + drawn.w as usize)) {
            target.copy_from_slice(source);
        }
    }
}

/// The kerning between `glyphs`, from the font's positioning table (pair adjustments), else its
/// older kerning table, in ems.
fn kerning_pairs(font: &skrifa::FontRef<'_>, glyphs: &[(char, skrifa::GlyphId)]) -> Vec<Kerning> {
    let units = font.head().map(|h| f32::from(h.units_per_em().max(1))).unwrap_or(1000.0);
    let mut found: HashMap<(u32, u32), f32> = HashMap::new();
    gpos_kerning(font, glyphs, &mut found);
    if found.is_empty() {
        kern_table(font, glyphs, &mut found);
    }
    let mut pairs: Vec<Kerning> =
        found.into_iter().filter(|(_, amount)| *amount != 0.0).map(|((left, right), amount)| Kerning { left, right, amount: amount / units }).collect();
    pairs.sort_by_key(|k| (k.left, k.right));
    pairs
}

fn gpos_kerning(font: &skrifa::FontRef<'_>, glyphs: &[(char, skrifa::GlyphId)], found: &mut HashMap<(u32, u32), f32>) {
    use read_fonts::tables::gpos::{PairPos, PositionSubtables, ValueContext};
    let Ok(lookups) = font.gpos().and_then(|g| g.lookup_list()) else { return };
    let by_glyph: HashMap<u32, Vec<char>> = glyphs.iter().fold(HashMap::new(), |mut map, (c, g)| {
        map.entry(g.to_u32()).or_default().push(*c);
        map
    });
    let mut add = |first: skrifa::GlyphId, second: u32, amount: i16| {
        if amount == 0 {
            return;
        }
        for left in by_glyph.get(&first.to_u32()).into_iter().flatten() {
            for right in by_glyph.get(&second).into_iter().flatten() {
                // The first lookup to set a pair wins, as a shaper applies them.
                found.entry((u32::from(*left), u32::from(*right))).or_insert(f32::from(amount));
            }
        }
    };
    for lookup in lookups.lookups().iter().flatten() {
        let Ok(PositionSubtables::Pair(subtables)) = lookup.subtables() else { continue };
        for subtable in subtables.iter().flatten() {
            match subtable {
                PairPos::Format1(table) => {
                    let Ok(coverage) = table.coverage() else { continue };
                    for (_, first) in glyphs {
                        let Some(index) = coverage.get(*first) else { continue };
                        let Ok(set) = table.pair_sets().get(usize::from(index)) else { continue };
                        for record in set.pair_value_records().iter().flatten() {
                            add(*first, u32::from(record.second_glyph().to_u16()), record.value_record1().x_advance().unwrap_or(0));
                        }
                    }
                }
                PairPos::Format2(table) => {
                    let (Ok(coverage), Ok(class1), Ok(class2)) = (table.coverage(), table.class_def1(), table.class_def2()) else { continue };
                    let context = ValueContext::default();
                    for (_, first) in glyphs {
                        if coverage.get(*first).is_none() {
                            continue;
                        }
                        let c1 = class1.get(*first);
                        for (_, second) in glyphs {
                            if let Ok([value, _]) = table.values(c1, class2.get(*second), &context) {
                                add(*first, second.to_u32(), value.x_advance);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn kern_table(font: &skrifa::FontRef<'_>, glyphs: &[(char, skrifa::GlyphId)], found: &mut HashMap<(u32, u32), f32>) {
    use read_fonts::tables::kern::SubtableKind;
    let Ok(kern) = font.kern() else { return };
    for subtable in kern.subtables().flatten().filter(|s| s.is_horizontal() && !s.is_cross_stream()) {
        let Ok(SubtableKind::Format0(table)) = subtable.kind() else { continue };
        for (left, first) in glyphs {
            for (right, second) in glyphs {
                if let Some(amount) = table.kerning(*first, *second).filter(|a| *a != 0) {
                    found.entry((u32::from(*left), u32::from(*right))).or_insert(amount as f32);
                }
            }
        }
    }
}

/// A glyph of a face, ready to draw: its page and box there, and how it sits on the line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub page: usize,
    /// Its box in the page, in pixels; 0 wide for a glyph without ink.
    pub rect: [u32; 4],
    /// In ems: from the pen to the box's left, from the baseline up to its top, the box's width
    /// and height, and how far the pen moves on.
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub advance: f32,
}

/// A page of a face's atlas: one byte a pixel, rows top first.
#[derive(Clone, Debug)]
pub struct Page {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    /// Changes whenever a glyph is drawn into it.
    pub version: u64,
    shelves: pack::Shelves,
}

/// Where text lines up across its box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// One glyph of laid-out text: its quad (left, bottom, right, top; y up, the text block's middle
/// at 0) and the page and texture coordinates (left, top, right, bottom) it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaidGlyph {
    pub page: usize,
    pub quad: [f32; 4],
    pub uv: [f32; 4],
}

/// Laid-out text: its glyphs and the size of its block.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LaidText {
    pub glyphs: Vec<LaidGlyph>,
    pub size: [f32; 2],
    /// Characters the face has no glyph for, each once.
    pub missing: Vec<char>,
}

/// A glyph placed on a line: its pen place along the line and how far it is raised, in ems.
#[derive(Clone, Copy, Debug)]
struct Pen {
    glyph: Glyph,
    x: f32,
    y: f32,
}

/// Whether a paragraph needs shaping: it has right-to-left letters (Hebrew, Arabic and the
/// others), marks set on letters, or letters of the scripts of India and South-East Asia, whose
/// forms depend on their neighbours.
fn needs_shaping(text: &str) -> bool {
    use unicode_bidi::BidiClass;
    text.chars().any(|ch| {
        let code = u32::from(ch);
        matches!(unicode_bidi::bidi_class(ch), BidiClass::R | BidiClass::AL | BidiClass::AN | BidiClass::NSM)
            || (0x0900..=0x109F).contains(&code)
            || (0x1780..=0x17FF).contains(&code)
    })
}

/// A font ready to draw text from: its file, its baked atlas and the pages glyphs drawn later went
/// into.
pub struct FontFace {
    /// Changes when the font or its settings change.
    pub id: u64,
    bytes: Arc<Vec<u8>>,
    pub info: FontInfo,
    pub kind: AtlasKind,
    em: f32,
    spread: f32,
    ascent: f32,
    descent: f32,
    line_gap: f32,
    glyphs: HashMap<char, Glyph>,
    kerning: HashMap<(char, char), f32>,
    pages: Vec<Page>,
    /// Characters it has no glyph for.
    absent: HashSet<char>,
    /// Glyphs of shaped text, by their id in the font, drawn into further pages when needed.
    by_id: HashMap<u32, Glyph>,
    /// Glyphs drawn after baking.
    extra: usize,
}

impl std::fmt::Debug for FontFace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FontFace").field("id", &self.id).field("info", &self.info).field("pages", &self.pages.len()).finish_non_exhaustive()
    }
}

impl FontFace {
    /// A face of `bytes`, a font file, drawing from `atlas` (baked from these bytes).
    pub fn new(bytes: Arc<Vec<u8>>, atlas: FontAtlas) -> Result<Self, String> {
        let info = font_info(&bytes)?;
        let file = atlas.file;
        let id = fnv(&[file.key.as_bytes()]) | 1;
        let glyphs = file
            .glyphs
            .iter()
            .filter_map(|g| {
                let place = Glyph {
                    page: 0,
                    rect: [g.x, g.y, g.w, g.h],
                    left: g.left,
                    top: g.top,
                    width: g.w as f32 / file.em,
                    height: g.h as f32 / file.em,
                    advance: g.advance,
                };
                Some((char::from_u32(g.ch)?, place))
            })
            .collect();
        let kerning = file.kerning.iter().filter_map(|k| Some(((char::from_u32(k.left)?, char::from_u32(k.right)?), k.amount))).collect();
        let page = Page { width: file.width, height: file.height, pixels: atlas.pixels, version: 1, shelves: pack::Shelves::new(file.width, file.height, 1) };
        Ok(Self {
            id,
            bytes,
            info,
            kind: file.kind,
            em: file.em,
            spread: file.spread,
            ascent: file.ascent,
            descent: file.descent,
            line_gap: file.line_gap,
            glyphs,
            kerning,
            pages: vec![page],
            absent: HashSet::new(),
            by_id: HashMap::new(),
            extra: 0,
        })
    }

    /// The font file's bytes.
    pub fn bytes(&self) -> &Arc<Vec<u8>> {
        &self.bytes
    }

    pub fn pages(&self) -> &[Page] {
        &self.pages
    }

    /// How far the field reaches either side of the edge, in pixels of the atlas; 0 for coverage.
    pub fn spread(&self) -> f32 {
        self.spread
    }

    /// Pixels per em the glyphs were drawn at.
    pub fn em(&self) -> f32 {
        self.em
    }

    /// From one baseline to the next, in ems.
    pub fn line_height(&self) -> f32 {
        (self.ascent - self.descent + self.line_gap).max(0.5)
    }

    /// `ch`'s glyph: from the atlas, else drawn now into a further page (which grows, then a new
    /// one starts). `None` when the font has none.
    pub fn glyph(&mut self, ch: char) -> Option<Glyph> {
        if let Some(glyph) = self.glyphs.get(&ch) {
            return Some(*glyph);
        }
        if self.absent.contains(&ch) || self.extra >= MAX_EXTRA_GLYPHS {
            return None;
        }
        let bytes = self.bytes.clone();
        let Ok(font) = face(&bytes) else { return None };
        let Some(id) = glyph_of(&font, ch) else {
            self.absent.insert(ch);
            return None;
        };
        let glyph = self.draw_more(&font, id)?;
        self.glyphs.insert(ch, glyph);
        Some(glyph)
    }

    /// The glyph with id `id` in the font, for shaped text: drawn into a further page the first
    /// time. `None` when no more glyphs may be drawn.
    pub fn glyph_by_id(&mut self, id: u32) -> Option<Glyph> {
        if let Some(glyph) = self.by_id.get(&id) {
            return Some(*glyph);
        }
        if self.extra >= MAX_EXTRA_GLYPHS {
            return None;
        }
        let bytes = self.bytes.clone();
        let Ok(font) = face(&bytes) else { return None };
        let glyph = self.draw_more(&font, skrifa::GlyphId::new(id))?;
        self.by_id.insert(id, glyph);
        Some(glyph)
    }

    /// Draws glyph `id` into a further page and counts it.
    fn draw_more(&mut self, font: &skrifa::FontRef<'_>, id: skrifa::GlyphId) -> Option<Glyph> {
        let how = Drawing { kind: self.kind, em: self.em, spread: self.spread.max(1.0) };
        let drawn = draw_glyph(font, id, how);
        let (page, rect) = if drawn.w == 0 { (0, [0, 0, 0, 0]) } else { self.place_extra(&drawn)? };
        self.extra += 1;
        Some(Glyph {
            page,
            rect,
            left: drawn.left / self.em,
            top: drawn.top / self.em,
            width: drawn.w as f32 / self.em,
            height: drawn.h as f32 / self.em,
            advance: drawn.advance / self.em,
        })
    }

    /// Puts a glyph drawn after baking in the last further page, growing it or starting another.
    fn place_extra(&mut self, drawn: &Drawn) -> Option<(usize, [u32; 4])> {
        let width = self.pages.first().map_or(512, |p| p.width);
        if drawn.w > width || drawn.h > width {
            return None;
        }
        loop {
            let last = self.pages.len() - 1;
            if last > 0 {
                let page = &mut self.pages[last];
                if let Some(at) = page.shelves.place(drawn.w, drawn.h) {
                    if page.shelves.height > page.height {
                        page.pixels.resize((page.width * page.shelves.height) as usize, 0);
                        page.height = page.shelves.height;
                    }
                    blit(&mut page.pixels, page.width, at, drawn);
                    page.version += 1;
                    return Some((last, [at.0, at.1, drawn.w, drawn.h]));
                }
                if page.shelves.grow(page.width) {
                    continue;
                }
            }
            if self.pages.len() >= 16 {
                return None;
            }
            // A new page starts small and grows as glyphs come.
            let height = 64.min(width);
            self.pages.push(Page { width, height, pixels: vec![0; (width * height) as usize], version: 1, shelves: pack::Shelves::new(width, height, 1) });
        }
    }

    /// The kerning between two characters, in ems.
    pub fn kerning(&self, left: char, right: char) -> f32 {
        self.kerning.get(&(left, right)).copied().unwrap_or(0.0)
    }

    /// Lays out `text` at `size` units per em: lines broken at line breaks and, with `wrap`, at
    /// spaces before a line grows wider than it; each line placed by `align`; the block's middle at
    /// 0 (its left edge for [`Align::Left`], its right edge for [`Align::Right`]). A paragraph with
    /// right-to-left or joined letters is shaped, and each line put in display order.
    pub fn layout(&mut self, text: &str, size: f32, wrap: Option<f32>, align: Align) -> LaidText {
        let size = if size.is_finite() && size > 0.0 { size } else { 1.0 };
        let wrap = wrap.filter(|w| w.is_finite() && *w > 0.0).map(|w| w / size);
        let mut missing = Vec::new();
        // Lines of glyphs at their pen place in ems, and each line's width.
        let mut lines: Vec<(Vec<Pen>, f32)> = Vec::new();
        for paragraph in text.split('\n') {
            let paragraph: String = paragraph.chars().filter(|c| !c.is_control()).collect();
            if needs_shaping(&paragraph) {
                lines.extend(self.shaped_lines(&paragraph, wrap, &mut missing));
            } else {
                let plain = self.plain_lines(&paragraph, wrap, &mut missing);
                lines.extend(plain.into_iter().map(|(line, width)| (self.pens(&line), width)));
            }
        }
        self.place(&lines, size, align, missing)
    }

    /// `line`'s characters as glyphs at their pen places.
    fn pens(&self, line: &[(char, f32)]) -> Vec<Pen> {
        line.iter().filter_map(|(ch, x)| self.glyphs.get(ch).map(|glyph| Pen { glyph: *glyph, x: *x, y: 0.0 })).collect()
    }

    /// A paragraph laid out letter by letter: lines of (character, pen x) in ems, and their widths.
    fn plain_lines(&mut self, paragraph: &str, wrap: Option<f32>, missing: &mut Vec<char>) -> Vec<(Vec<(char, f32)>, f32)> {
        let mut lines: Vec<(Vec<(char, f32)>, f32)> = Vec::new();
        {
            let mut line: Vec<(char, f32)> = Vec::new();
            let mut pen = 0.0f32;
            // Where the last space on the line is: its place in `line` and the pen after it.
            let mut space: Option<usize> = None;
            let mut before: Option<char> = None;
            for ch in paragraph.chars() {
                let Some(glyph) = self.glyph(ch) else {
                    if !ch.is_whitespace() && !missing.contains(&ch) {
                        missing.push(ch);
                    }
                    continue;
                };
                let kern = before.map_or(0.0, |b| self.kerning(b, ch));
                let at = pen + kern;
                if let Some(limit) = wrap
                    && !ch.is_whitespace()
                    && at + glyph.left + glyph.width > limit
                    && let Some(cut) = space
                {
                    // The words after the last space go to the next line.
                    let rest: Vec<char> = line.drain(cut + 1..).map(|(c, _)| c).collect();
                    line.truncate(cut);
                    let width = self.width_of(&line);
                    lines.push((std::mem::take(&mut line), width));
                    pen = 0.0;
                    before = None;
                    space = None;
                    for c in rest {
                        let advance = self.glyphs.get(&c).map_or(0.0, |g| g.advance);
                        let kern = before.map_or(0.0, |b| self.kerning(b, c));
                        line.push((c, pen + kern));
                        pen += kern + advance;
                        before = Some(c);
                    }
                    let kern = before.map_or(0.0, |b| self.kerning(b, ch));
                    line.push((ch, pen + kern));
                    pen += kern + glyph.advance;
                    before = Some(ch);
                    continue;
                }
                if ch.is_whitespace() {
                    space = Some(line.len());
                }
                line.push((ch, at));
                pen = at + glyph.advance;
                before = Some(ch);
            }
            let width = self.width_of(&line);
            lines.push((line, width));
        }
        lines
    }

    /// A paragraph shaped: broken into lines in reading order at spaces (with `wrap`), each line
    /// put in display order by the bidirectional algorithm and each of its runs shaped in its own
    /// direction. Glyph 0 (the font has no glyph) marks its character missing.
    fn shaped_lines(&mut self, paragraph: &str, wrap: Option<f32>, missing: &mut Vec<char>) -> Vec<(Vec<Pen>, f32)> {
        let bytes = self.bytes.clone();
        let Ok(font) = face(&bytes) else { return vec![(Vec::new(), 0.0)] };
        let data = harfrust::ShaperData::new(&font);
        let shaper = data.shaper(&font).build();
        let unit = 1.0 / shaper.units_per_em().max(1) as f32;
        let bidi = unicode_bidi::BidiInfo::new(paragraph, None);
        let Some(para) = bidi.paragraphs.first() else { return vec![(Vec::new(), 0.0)] };
        // A line's glyphs left to right: (glyph id, pen x, y offset, byte of its character), and its width.
        let shape = |line: std::ops::Range<usize>| -> (Vec<(u32, f32, f32, usize)>, f32) {
            let mut placed = Vec::new();
            let mut pen = 0.0f32;
            if line.is_empty() {
                return (placed, pen);
            }
            let (levels, runs) = bidi.visual_runs(para, line);
            for run in runs {
                let rtl = levels.get(run.start).is_some_and(|l| l.is_rtl());
                let mut buffer = harfrust::UnicodeBuffer::new();
                buffer.push_str(&paragraph[run.clone()]);
                buffer.set_direction(if rtl { harfrust::Direction::RightToLeft } else { harfrust::Direction::LeftToRight });
                buffer.guess_segment_properties();
                let shaped = shaper.shape(buffer, harfrust::ShapeOptions::new());
                for (info, at) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
                    placed.push((info.glyph_id, pen + at.x_offset as f32 * unit, at.y_offset as f32 * unit, run.start + info.cluster as usize));
                    pen += at.x_advance as f32 * unit;
                }
            }
            (placed, pen)
        };
        // Words in reading order: where each starts and where its letters end.
        let mut words: Vec<(usize, usize)> = Vec::new();
        let mut start: Option<usize> = None;
        for (at, ch) in paragraph.char_indices() {
            match (ch.is_whitespace(), start) {
                (false, None) => start = Some(at),
                (true, Some(from)) => {
                    words.push((from, at));
                    start = None;
                }
                _ => {}
            }
        }
        if let Some(from) = start {
            words.push((from, paragraph.len()));
        }
        let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
        let (mut line_start, mut line_end) = (0usize, 0usize);
        for (from, to) in words {
            if let Some(limit) = wrap
                && line_end > line_start
                && shape(line_start..to).1 > limit
            {
                ranges.push(line_start..line_end);
                line_start = from;
            }
            line_end = to;
        }
        ranges.push(line_start..line_end.max(line_start));
        let mut lines = Vec::new();
        for range in ranges {
            let (placed, width) = shape(range);
            let mut pens = Vec::with_capacity(placed.len());
            for (id, x, y, byte) in placed {
                let ch = paragraph.get(byte..).and_then(|rest| rest.chars().next());
                if id == 0 {
                    if let Some(ch) = ch
                        && !ch.is_whitespace()
                        && !missing.contains(&ch)
                    {
                        missing.push(ch);
                    }
                    continue;
                }
                // A character's own glyph is the one baked for it; other forms are drawn by id.
                let glyph = match ch.filter(|c| glyph_of(&font, *c).is_some_and(|g| g.to_u32() == id)) {
                    Some(ch) => self.glyph(ch),
                    None => self.glyph_by_id(id),
                };
                if let Some(glyph) = glyph {
                    pens.push(Pen { glyph, x, y });
                }
            }
            lines.push((pens, width));
        }
        lines
    }

    /// Lines of placed glyphs as quads, each line placed by `align`, the block's middle at 0.
    fn place(&self, lines: &[(Vec<Pen>, f32)], size: f32, align: Align, missing: Vec<char>) -> LaidText {
        let line_height = self.line_height();
        let block_width = lines.iter().map(|(_, w)| *w).fold(0.0f32, f32::max);
        let block_height = line_height * lines.len() as f32;
        let mut glyphs = Vec::new();
        for (row, (line, width)) in lines.iter().enumerate() {
            let shift = match align {
                Align::Left => 0.0,
                Align::Center => -width / 2.0,
                Align::Right => -width,
            };
            let baseline = block_height / 2.0 - self.ascent - line_height * row as f32;
            for pen in line {
                let glyph = pen.glyph;
                if glyph.rect[2] == 0 {
                    continue;
                }
                let Some(page) = self.pages.get(glyph.page) else { continue };
                let left = shift + pen.x + glyph.left;
                let top = baseline + pen.y + glyph.top;
                let [px, py, pw, ph] = glyph.rect.map(|v| v as f32);
                let (w, h) = (page.width as f32, page.height as f32);
                glyphs.push(LaidGlyph {
                    page: glyph.page,
                    quad: [left * size, (top - glyph.height) * size, (left + glyph.width) * size, top * size],
                    uv: [px / w, py / h, (px + pw) / w, (py + ph) / h],
                });
            }
        }
        LaidText { glyphs, size: [block_width * size, block_height * size], missing }
    }

    fn width_of(&self, line: &[(char, f32)]) -> f32 {
        line.iter().rev().find(|(c, _)| !c.is_whitespace()).and_then(|(c, x)| self.glyphs.get(c).map(|g| x + g.advance.max(g.left + g.width))).unwrap_or(0.0)
    }

    /// Page `page` as an image for the GPU: white with the field (or coverage) as alpha, plain
    /// numbers, no smaller copies. Its id changes when glyphs are drawn into the page.
    pub fn page_image(&self, page: usize) -> Option<crate::Image> {
        let p = self.pages.get(page)?;
        let id = fnv(&[&self.id.to_le_bytes(), &(page as u64).to_le_bytes(), &p.version.to_le_bytes()]) | 1;
        let mut image = crate::Image::new(id, p.width, p.height, white_with_alpha(&p.pixels));
        image.mipmaps = false;
        image.data = true;
        Some(image)
    }
}

/// Where the atlas of the font at `font` is kept: beside it (an exported game's), and in
/// `cache` when given, under the font's path relative to `base`.
pub fn atlas_paths(font: &Path, base: &Path, cache: Option<&Path>) -> Vec<(PathBuf, PathBuf)> {
    let with = |path: &Path| {
        let mut json = path.as_os_str().to_os_string();
        json.push(".");
        json.push(ATLAS_EXTENSION);
        let mut png = json.clone();
        png.push(".png");
        (PathBuf::from(json), PathBuf::from(png))
    };
    let mut paths = vec![with(font)];
    if let Some(cache) = cache {
        let relative = font.strip_prefix(base).map(Path::to_path_buf).unwrap_or_else(|_| PathBuf::from(font.file_name().unwrap_or_default()));
        paths.push(with(&cache.join(relative)));
    }
    paths
}

/// Reads a font file, at most [`MAX_FONT_BYTES`].
pub fn read_font(path: &Path) -> Result<Vec<u8>, String> {
    let size = bayleaf_core::files::len(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if size > MAX_FONT_BYTES {
        return Err(format!("{} is larger than {} MiB", path.display(), MAX_FONT_BYTES >> 20));
    }
    bayleaf_core::files::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

fn read_atlas(json: &Path, png: &Path, key: &str) -> Option<FontAtlas> {
    if bayleaf_core::files::len(json).ok()? > MAX_ATLAS_BYTES || bayleaf_core::files::len(png).ok()? > MAX_ATLAS_BYTES {
        return None;
    }
    let text = bayleaf_core::files::read_to_string(json).ok()?;
    let atlas = FontAtlas::from_files(&text, &bayleaf_core::files::read(png).ok()?).ok()?;
    (atlas.file.key == key).then_some(atlas)
}

/// How a face was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Baked {
    /// Its atlas was read as kept.
    Kept,
    /// Its atlas was baked now (and kept, when it could be written).
    Now,
}

/// The atlas of the font at `path` with its import settings: read where it is kept (see
/// [`atlas_paths`]) when its key matches, else baked now and written to the last of those places
/// (the cache, when given). A failed write still returns the baked atlas.
pub fn atlas_for(path: &Path, bytes: &[u8], base: &Path, cache: Option<&Path>) -> Result<(FontAtlas, Baked), String> {
    let settings = crate::import::ImportSettings::read_for(path)?.and_then(|s| s.font).unwrap_or_default();
    let key = atlas_key(bytes, &settings);
    let places = atlas_paths(path, base, cache);
    if let Some(atlas) = places.iter().find_map(|(json, png)| read_atlas(json, png, &key)) {
        return Ok((atlas, Baked::Kept));
    }
    let atlas = bake(bytes, &settings).map_err(|e| format!("{}: {e}", path.display()))?;
    if cache.is_some()
        && let Some((json, png)) = places.last()
        && let Ok(picture) = atlas.png()
    {
        if let Some(folder) = json.parent() {
            let _ = bayleaf_core::files::create_dir_all(folder);
        }
        let _ = bayleaf_core::files::write(png, picture).and_then(|()| bayleaf_core::files::write(json, atlas.file.to_text()));
    }
    Ok((atlas, Baked::Now))
}

/// Most font files [`variant`] looks through beside the one named.
pub const MAX_VARIANTS: usize = 64;

/// The file of `named`'s family that has `weight` (100 to 900) and is `italic` or not: among the
/// font files in `named`'s folder of the same family, the one with the slant asked for and the
/// nearest weight; `named` itself when none is nearer (or it does not read).
pub fn variant(named: &Path, weight: u16, italic: bool) -> PathBuf {
    let Ok(info) = read_font(named).and_then(|bytes| font_info(&bytes)) else {
        return named.to_path_buf();
    };
    let distance = |i: &FontInfo| (u32::from(i.italic != italic), i.weight.abs_diff(weight));
    if distance(&info) == (0, 0) {
        return named.to_path_buf();
    }
    let Some(folder) = named.parent() else { return named.to_path_buf() };
    let mut siblings: Vec<PathBuf> =
        std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| is_font(p) && p.as_path() != named).collect();
    siblings.sort();
    siblings
        .into_iter()
        .take(MAX_VARIANTS)
        .filter_map(|path| read_font(&path).and_then(|bytes| font_info(&bytes)).ok().map(|i| (path, i)))
        .filter(|(_, i)| i.family.eq_ignore_ascii_case(&info.family))
        .map(|(path, i)| (distance(&i), path))
        .filter(|(d, _)| *d < distance(&info))
        .min()
        .map(|(_, path)| path)
        .unwrap_or_else(|| named.to_path_buf())
}

/// The face of the font at `path` (see [`atlas_for`]).
pub fn load_face(path: &Path, base: &Path, cache: Option<&Path>) -> Result<FontFace, String> {
    let bytes = read_font(path)?;
    let (atlas, _) = atlas_for(path, &bytes, base, cache)?;
    FontFace::new(Arc::new(bytes), atlas).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests;

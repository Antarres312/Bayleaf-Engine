use super::*;
use crate::import::ImportSettings;

/// A square 8 pixels on a side, from (4, 4) to (12, 12).
fn square() -> sdf::Outline {
    sdf::Outline { contours: vec![vec![[4.0, 4.0], [12.0, 4.0], [12.0, 12.0], [4.0, 12.0]]] }
}

/// The frame 16 x 16 pixels from (0, 0) to (16, 16).
const WHOLE: sdf::Frame = sdf::Frame { left: 0.0, top: 16.0, width: 16, height: 16 };

fn at(field: &[u8], x: usize, y_up: usize) -> u8 {
    field[(15 - y_up) * 16 + x]
}

#[test]
fn a_distance_field_rises_inside_the_outline_and_falls_outside() {
    let field = sdf::distance_field(&square(), WHOLE, 3.0);
    let (centre, inner_edge, outer_edge, far) = (at(&field, 8, 8), at(&field, 4, 8), at(&field, 3, 8), at(&field, 0, 8));
    assert!(centre > inner_edge && inner_edge > 128, "deeper inside is higher: {centre} > {inner_edge} > 128");
    assert!(outer_edge < 128 && far < outer_edge, "farther outside is lower: {far} < {outer_edge} < 128");
    assert_eq!(far, 0, "beyond the spread it stays at its lowest");
}

#[test]
fn a_distance_field_follows_the_winding_so_a_hole_is_outside() {
    // A square with a square hole turned the other way round.
    let mut ring = square();
    ring.contours.push(vec![[6.0, 6.0], [6.0, 10.0], [10.0, 10.0], [10.0, 6.0]]);
    let field = sdf::distance_field(&ring, WHOLE, 4.0);
    assert!(at(&field, 8, 8) < 128, "the hole's middle is outside");
    assert!(at(&field, 5, 8) > 128, "the ring itself is inside");
}

#[test]
fn coverage_is_partial_on_a_pixel_the_edge_cuts() {
    let half = sdf::Outline { contours: vec![vec![[4.5, 4.0], [12.0, 4.0], [12.0, 12.0], [4.5, 12.0]]] };
    let field = sdf::coverage(&half, WHOLE);
    let (cut, full, empty) = (at(&field, 4, 8), at(&field, 6, 8), at(&field, 2, 8));
    assert!(empty < cut && cut < full, "the cut pixel lies between: {empty} < {cut} < {full}");
}

#[test]
fn curves_are_cut_into_lines_and_each_contour_closes() {
    use skrifa::outline::OutlinePen;
    let mut pen = sdf::Flattener::default();
    pen.move_to(0.0, 0.0);
    pen.quad_to(10.0, 20.0, 20.0, 0.0);
    pen.close();
    pen.move_to(30.0, 0.0);
    pen.curve_to(30.0, 10.0, 40.0, 10.0, 40.0, 0.0);
    let outline = pen.finish();
    assert_eq!(outline.contours.len(), 2, "both contours, the open last one closed");
    assert!(outline.contours.iter().all(|c| c.len() > 4), "the curves are many short lines");
    let (_, hi) = outline.bounds().unwrap();
    assert!(hi[1] > 5.0 && hi[1] < 20.0, "the curve stays inside its control points: {hi:?}");
}

#[test]
fn shelves_place_rectangles_apart_and_inside_until_full_then_grow() {
    let mut shelves = pack::Shelves::new(64, 32, 1);
    let mut placed: Vec<[u32; 4]> = Vec::new();
    while let Some((x, y)) = shelves.place(10, 7) {
        placed.push([x, y, 10, 7]);
    }
    assert!(placed.len() > 4, "several fit: {}", placed.len());
    for (i, a) in placed.iter().enumerate() {
        assert!(a[0] + a[2] <= 64 && a[1] + a[3] <= 32, "{a:?} inside");
        for b in &placed[i + 1..] {
            let apart = a[0] + a[2] <= b[0] || b[0] + b[2] <= a[0] || a[1] + a[3] <= b[1] || b[1] + b[3] <= a[1];
            assert!(apart, "{a:?} and {b:?} do not overlap");
        }
    }
    assert!(shelves.grow(64), "it grows up to its width");
    assert!(shelves.place(10, 7).is_some(), "and then has room again");
    assert!(shelves.grow(64) || shelves.height == 64);
    assert!(!shelves.grow(64), "not past its width");
}

/// A font file with only a table directory and an OS/2 table whose fsType is `fs_type`.
fn minimal_font(fs_type: u16) -> Vec<u8> {
    let mut bytes = vec![0, 1, 0, 0, 0, 1, 0, 16, 0, 0, 0, 0];
    bytes.extend_from_slice(b"OS/2");
    bytes.extend_from_slice(&[0, 0, 0, 0]);
    bytes.extend_from_slice(&28u32.to_be_bytes());
    bytes.extend_from_slice(&10u32.to_be_bytes());
    bytes.extend_from_slice(&[0, 4, 0, 0, 0, 0, 0, 0]);
    bytes.extend_from_slice(&fs_type.to_be_bytes());
    bytes
}

#[test]
fn the_embedding_rule_is_read_from_the_os2_table() {
    assert_eq!(fs_type(&minimal_font(0x0002)), Some(0x0002));
    assert!(!Embedding::from_fs_type(fs_type(&minimal_font(0x0002)).unwrap()).allows_games(), "restricted");
    assert!(!Embedding::from_fs_type(0x0200).allows_games(), "bitmaps only");
    assert!(!Embedding::from_fs_type(0x0004).allows_games(), "preview and print only");
    assert!(Embedding::from_fs_type(0x0000).allows_games(), "installable");
    assert!(Embedding::from_fs_type(0x0008).allows_games(), "editable");
    assert_eq!(fs_type(b"not a font at all"), None);
    assert_eq!(fs_type(&minimal_font(0)[..20]), None, "a cut-off file has none");
}

fn small_atlas() -> FontAtlas {
    let file = AtlasFile {
        format: ATLAS_FORMAT.to_owned(),
        version: ATLAS_VERSION,
        key: "k".to_owned(),
        kind: AtlasKind::Distance,
        em: 32.0,
        spread: 4.0,
        width: 256,
        height: 256,
        ascent: 0.9,
        descent: -0.2,
        line_gap: 0.1,
        glyphs: vec![GlyphPlace { ch: 'A' as u32, x: 3, y: 5, w: 20, h: 24, left: 0.01, top: 0.8, advance: 0.6 }],
        kerning: vec![Kerning { left: 'A' as u32, right: 'V' as u32, amount: -0.05 }],
    };
    let pixels = (0..256 * 256).map(|i| (i % 251) as u8).collect();
    FontAtlas { file, pixels }
}

#[test]
fn an_atlas_comes_back_the_same_from_its_two_files() {
    let atlas = small_atlas();
    let back = FontAtlas::from_files(&atlas.file.to_text(), &atlas.png().unwrap()).unwrap();
    assert_eq!(back, atlas);
}

#[test]
fn a_broken_or_newer_atlas_is_refused() {
    let atlas = small_atlas();
    let mut newer = atlas.file.clone();
    newer.version = ATLAS_VERSION + 1;
    assert!(AtlasFile::from_text(&newer.to_text()).is_err());
    let mut outside = atlas.file.clone();
    outside.glyphs[0].x = 250;
    assert!(AtlasFile::from_text(&outside.to_text()).is_err(), "a glyph past the picture's edge");
    let mut smaller = atlas.clone();
    smaller.file.height = 128;
    assert!(FontAtlas::from_files(&smaller.file.to_text(), &atlas.png().unwrap()).is_err(), "a picture of another size");
}

#[test]
fn font_settings_read_with_defaults_and_older_settings_still_load() {
    let older = r#"{"format": "bayleaf.import", "version": 3, "image": {"mipmaps": false}}"#;
    assert!(ImportSettings::from_text(older).unwrap().font.is_none());
    let bare = r#"{"format": "bayleaf.import", "version": 4, "font": {}}"#;
    assert_eq!(ImportSettings::from_text(bare).unwrap().font, Some(FontImport::default()));
    let settings = ImportSettings::defaults_for(Path::new("fonts/Title.OTF")).unwrap();
    assert!(settings.font.is_some() && settings.image.is_none(), "a font gets font settings");
    assert_eq!(ImportSettings::from_text(&settings.to_text()).unwrap(), settings);
    let odd = r#"{"format": "bayleaf.import", "version": 4, "font": {"atlasSize": 300}}"#;
    assert!(ImportSettings::from_text(odd).is_err(), "an atlas side the engine does not make");
    let none = r#"{"format": "bayleaf.import", "version": 4, "font": {"ranges": []}}"#;
    assert!(ImportSettings::from_text(none).is_err(), "nothing to bake");
}

#[test]
fn the_key_changes_with_the_font_and_its_settings() {
    let settings = FontImport::default();
    let other = FontImport { ranges: vec![CharRange::Cyrillic], ..FontImport::default() };
    assert_ne!(atlas_key(b"one", &settings), atlas_key(b"two", &settings));
    assert_ne!(atlas_key(b"one", &settings), atlas_key(b"one", &other));
    assert_eq!(atlas_key(b"one", &settings), atlas_key(b"one", &settings.clone()));
}

#[test]
fn the_baked_characters_are_the_ranges_and_the_text_each_once() {
    let settings = FontImport { ranges: vec![CharRange::Digits, CharRange::Latin], text: "ŁódźA".to_owned(), ..FontImport::default() };
    let chars = baked_chars(&settings);
    assert!(chars.contains(&'Ł') && chars.contains(&'7') && chars.contains(&'z'));
    let mut sorted = chars.clone();
    sorted.dedup();
    assert_eq!(sorted.len(), chars.len(), "each once");
}

/// A face from craft-fonts (`CRAFT_FONTS_DIR`), or `None` with a note when there is no checkout.
fn craft_face(relative: &str) -> Option<PathBuf> {
    let Some(dir) = std::env::var_os("CRAFT_FONTS_DIR").filter(|d| !d.is_empty()) else {
        eprintln!("skipped: set CRAFT_FONTS_DIR to a craft-fonts checkout to test with a real font");
        return None;
    };
    let path = PathBuf::from(dir).join("fonts").join(relative);
    if path.is_file() {
        Some(path)
    } else {
        eprintln!("skipped: {} is not in the craft-fonts checkout", path.display());
        None
    }
}

#[test]
fn a_real_font_bakes_lays_out_and_draws_missing_glyphs_on_demand() {
    let Some(path) = craft_face("source-sans-3/SourceSans3-Regular.ttf") else { return };
    let bytes = std::fs::read(&path).unwrap();
    let info = font_info(&bytes).unwrap();
    assert!(info.family.contains("Source Sans") && info.glyphs > 100 && !info.italic, "{info:?}");
    let settings = FontImport { atlas_size: 512, ..FontImport::default() };
    let atlas = bake(&bytes, &settings).unwrap();
    assert!(atlas.file.glyphs.iter().any(|g| g.ch == 'A' as u32 && g.w > 0), "A is baked");
    assert!(atlas.pixels.iter().any(|p| *p > 200) && atlas.pixels.contains(&0), "the picture has ink and space");
    let mut face = FontFace::new(Arc::new(bytes), atlas).unwrap();
    let one = face.layout("W", 1.0, None, Align::Left);
    let two = face.layout("WW", 1.0, None, Align::Left);
    assert!(two.size[0] > one.size[0] * 1.5, "two letters are wider: {:?} {:?}", one.size, two.size);
    let wrapped = face.layout("many words in a row", 1.0, Some(3.0), Align::Center);
    let single = face.layout("many words in a row", 1.0, None, Align::Center);
    assert!(wrapped.size[1] > single.size[1] && wrapped.size[0] < single.size[0], "wrapping makes it taller and narrower");
    assert_eq!(face.pages().len(), 1);
    let cyrillic = face.layout("Ж", 1.0, None, Align::Left);
    assert_eq!(cyrillic.glyphs.len(), 1, "drawn on demand");
    assert_eq!((face.pages().len(), cyrillic.glyphs[0].page), (2, 1), "into a further page");
    assert!(face.layout("\u{10FFFD}", 1.0, None, Align::Left).missing.len() == 1, "a character it has not is said");
}

#[test]
fn a_kept_atlas_is_read_back_until_the_settings_change() {
    let Some(path) = craft_face("inter/Inter-Regular.ttf") else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-font-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("fonts")).unwrap();
    let font = dir.join("fonts").join("Inter.ttf");
    std::fs::copy(&path, &font).unwrap();
    let cache = dir.join(CACHE_FOLDER);
    let digits = ImportSettings {
        font: Some(FontImport { ranges: vec![CharRange::Digits], atlas_size: 256, ..FontImport::default() }),
        ..ImportSettings::defaults_for(&font).unwrap()
    };
    std::fs::write(crate::import::settings_path(&font), digits.to_text()).unwrap();
    let bytes = std::fs::read(&font).unwrap();
    let (_, first) = atlas_for(&font, &bytes, &dir, Some(&cache)).unwrap();
    let (kept, second) = atlas_for(&font, &bytes, &dir, Some(&cache)).unwrap();
    assert_eq!((first, second), (Baked::Now, Baked::Kept));
    assert!(cache.join("fonts").join("Inter.ttf.batlas").is_file() && cache.join("fonts").join("Inter.ttf.batlas.png").is_file());
    assert!(kept.file.glyphs.iter().all(|g| char::from_u32(g.ch).is_some_and(|c| !c.is_alphabetic())), "only what the settings chose");
    let letters = ImportSettings { font: Some(FontImport { ranges: vec![CharRange::Latin], atlas_size: 256, ..FontImport::default() }), ..digits };
    std::fs::write(crate::import::settings_path(&font), letters.to_text()).unwrap();
    let (again, third) = atlas_for(&font, &bytes, &dir, Some(&cache)).unwrap();
    assert_eq!(third, Baked::Now, "new settings bake it again");
    assert!(again.file.glyphs.iter().any(|g| g.ch == 'a' as u32));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn kerning_brings_a_pair_closer() {
    let Some(path) = craft_face("inter/Inter-Regular.ttf") else { return };
    let bytes = std::fs::read(&path).unwrap();
    let atlas = bake(&bytes, &FontImport { ranges: vec![CharRange::Latin], atlas_size: 512, ..FontImport::default() }).unwrap();
    assert!(!atlas.file.kerning.is_empty(), "the font's pair adjustments are read");
    let face = FontFace::new(Arc::new(bytes), atlas).unwrap();
    assert!(face.kerning('A', 'V') < 0.0 || face.kerning('T', 'o') < 0.0, "a well-known pair sits closer");
}

#[test]
fn a_weight_or_slant_picks_the_family_file_beside_the_named_one() {
    let Some(regular) = craft_face("source-sans-3/SourceSans3-Regular.ttf") else { return };
    let bold = variant(&regular, 700, false);
    assert!(bold.ends_with("SourceSans3-Bold.ttf"), "{}", bold.display());
    let semibold = variant(&regular, 600, false);
    assert!(semibold.ends_with("SourceSans3-Semibold.ttf"), "the nearest weight: {}", semibold.display());
    let italic = variant(&regular, 400, true);
    assert!(italic.ends_with("SourceSans3-It.ttf"), "{}", italic.display());
    assert_eq!(variant(&regular, 400, false), regular, "already the one asked for");
    // Another family's bold in the same folder is never taken.
    let Some(other) = craft_face("lato/Lato-Bold.ttf") else { return };
    let dir = std::env::temp_dir().join(format!("bayleaf-font-variant-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let alone = dir.join("Body.ttf");
    std::fs::copy(&regular, &alone).unwrap();
    std::fs::copy(other, dir.join("Other-Bold.ttf")).unwrap();
    assert_eq!(variant(&alone, 700, false), alone, "no bold of its family: the named file");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn right_to_left_and_joined_scripts_are_shaped_and_latin_is_not() {
    assert!(!needs_shaping("Hello, world! Zażółć 123"), "Latin with its accents is laid out letter by letter");
    for text in ["שלום", "سلام", "नमस्ते", "abc שלום", "e\u{301}"] {
        assert!(needs_shaping(text), "{text} is shaped");
    }
}

/// A face of a craft-fonts file, baked small.
fn baked_face(relative: &str) -> Option<FontFace> {
    let path = craft_face(relative)?;
    let bytes = std::fs::read(&path).unwrap();
    let atlas = bake(&bytes, &FontImport { atlas_size: 512, ..FontImport::default() }).unwrap();
    Some(FontFace::new(Arc::new(bytes), atlas).unwrap())
}

#[test]
fn hebrew_reads_from_the_right_and_mixed_runs_keep_their_own_order() {
    let Some(mut face) = baked_face("noto-sans-hebrew/NotoSansHebrew-Regular.ttf") else { return };
    let alef = face.layout("א", 1.0, None, Align::Left);
    let word = face.layout("אב", 1.0, None, Align::Left);
    assert!(alef.missing.is_empty() && word.glyphs.len() == 2, "{word:?}");
    let first = word.glyphs.iter().position(|g| g.uv == alef.glyphs[0].uv).expect("alef is drawn");
    let other = 1 - first;
    assert!(word.glyphs[first].quad[0] > word.glyphs[other].quad[0], "the first letter written stands on the right");
    // Latin inside Hebrew keeps its own left-to-right order: "ab" reads a then b, left to right.
    let a = face.layout("a", 1.0, None, Align::Left).glyphs[0].uv;
    let b = face.layout("b", 1.0, None, Align::Left).glyphs[0].uv;
    let mixed = face.layout("א ab ב", 1.0, None, Align::Left);
    let x = |uv: [f32; 4]| mixed.glyphs.iter().find(|g| g.uv == uv).map(|g| g.quad[0]).unwrap();
    assert!(x(a) < x(b), "the Latin run inside reads left to right");
    assert!(x(alef.glyphs[0].uv) > x(b), "and the Hebrew paragraph begins on the right");
    // Wrapped, a long line breaks between words into more, narrower lines.
    let long = "שלום עולם שלום עולם שלום עולם";
    let (one, wrapped) = (face.layout(long, 1.0, None, Align::Right), face.layout(long, 1.0, Some(4.0), Align::Right));
    assert!(wrapped.size[1] > one.size[1] && wrapped.size[0] < one.size[0], "{:?} {:?}", one.size, wrapped.size);
}

#[test]
fn arabic_letters_take_their_joined_forms() {
    let Some(mut face) = baked_face("noto-sans-arabic/NotoSansArabic.ttf") else { return };
    let distinct = |laid: &LaidText| laid.glyphs.iter().map(|g| g.uv.map(f32::to_bits)).collect::<HashSet<_>>().len();
    // Seen, a letter without dots (which some fonts draw as marks of their own).
    let apart = face.layout("س س س", 1.0, None, Align::Left);
    let joined = face.layout("سسس", 1.0, None, Align::Left);
    assert!(apart.missing.is_empty() && joined.missing.is_empty());
    assert_eq!((apart.glyphs.len(), distinct(&apart)), (3, 1), "three letters alone take the same form");
    assert_eq!((joined.glyphs.len(), distinct(&joined)), (3, 3), "joined, the first, middle and last forms differ");
    assert!(joined.size[0] < apart.size[0], "and the word is narrower than the letters apart");
}

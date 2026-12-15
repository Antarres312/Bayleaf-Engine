//! Sprites' images packed into sheets when a game is exported: the images sprites in the game's
//! scenes and prefabs show, packed side by side into a few larger images (`sheets/`), and each
//! sprite turned to its sheet and the part of it that holds its image (`sprite.region`). So the
//! game draws many sprites from one image, in fewer calls, and looks as it did.
//!
//! Images with the same import settings share sheets, so each keeps how it is read (sharp pixels,
//! smaller copies, compression). Each image is ringed by copies of its edge pixels, so smooth reads
//! and smaller copies near its edge take its own colours and not a neighbour's. Left as they are:
//! sprites with a normal map or a Sprite Animation (their sheets are their own), images larger
//! than [`MAX_PACKED_SIDE`], images that do not decode, and an image that would be alone in its
//! sheet. The images themselves still go along, for whatever else names them.
//!
//! An index beside the sheets ([`INDEX_FILE`]) says where each packed image went, so a script that
//! shows another image on a sprite while the game plays ([`show_image`]) shows it from its sheet.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The folder of the game the sheets are written to.
pub const SHEETS_FOLDER: &str = "sheets";
/// The index of the packed images, in the game's files.
pub const INDEX_FILE: &str = "sheets/index.json";
const INDEX_FORMAT: &str = "bayleaf.sheets";
const INDEX_VERSION: u32 = 1;
/// Widest and highest a sheet grows.
const SHEET_SIDE: u32 = 2048;
/// Images wider or higher than this stay as they are.
pub const MAX_PACKED_SIDE: u32 = 512;
/// Pixels of copied edge round each image in a sheet.
const PADDING: u32 = 2;

/// Files of the game with their bytes, by their path relative to it.
type Files = Vec<(String, Vec<u8>)>;

/// What packing did: the sheets written and the images packed into them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Packed {
    pub sheets: usize,
    pub images: usize,
}

/// A sprite in a scene or prefab file: the file, and the object's place in its `objects`.
struct Use {
    file: usize,
    object: usize,
}

/// Where an image went: its sheet and its top left corner there.
#[derive(Clone, Debug)]
struct Placed {
    sheet: String,
    x: u32,
    y: u32,
}

/// Where a packed image lies: its sheet, and its part of it in pixels from the sheet's top left.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackedImage {
    pub sheet: String,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// The packed images by their own paths (relative to the game's folder, `/` between folders).
pub type Index = HashMap<String, PackedImage>;

/// The file [`INDEX_FILE`] holds.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct IndexFile {
    format: String,
    version: u32,
    images: BTreeMap<String, PackedImage>,
}

/// The index of the packed images of the game in `base`; empty when it has none (a project, or a
/// game exported without sheets) or it does not read.
pub fn read_index(base: &std::path::Path) -> Index {
    let Ok(bytes) = bayleaf_core::files::read(base.join(INDEX_FILE)) else { return Index::new() };
    match serde_json::from_slice::<IndexFile>(&bytes) {
        Ok(file) if file.format == INDEX_FORMAT && file.version <= INDEX_VERSION => file.images.into_iter().collect(),
        _ => Index::new(),
    }
}

/// Shows `image` (relative to the project folder; empty for none) on object `object`'s Sprite, all
/// of it: in a game whose images went into sheets, a packed image's sheet and its part of it, else
/// the image itself. While playing; the scene's file does not change.
pub(crate) fn show_image(session: &mut crate::Session, object: bayleaf_core::StableId, image: &str) -> Result<(), String> {
    let image = image.replace('\\', "/");
    let base = session.script_dir();
    let packed = session.play.as_mut().and_then(|play| play.sheet_index.get_or_insert_with(|| read_index(&base)).get(&image).cloned());
    let mut sprite = session.scene.component(object, "sprite").map_err(|_| "it has no Sprite".to_owned())?;
    let (shown, region) = match packed {
        Some(p) => (p.sheet, serde_json::json!({"x": p.x, "y": p.y, "width": p.width, "height": p.height})),
        None => (image, serde_json::json!({"x": 0, "y": 0, "width": 0, "height": 0})),
    };
    sprite["image"] = Value::from(shown);
    sprite["region"] = region;
    session.scene.set_component(object, "sprite", sprite).map(|_| ()).map_err(|e| e.to_string())
}

/// Whether a path is a file that lists objects: a scene or a prefab.
fn lists_objects(path: &str) -> bool {
    [bayleaf_scene::doc::EXTENSION, crate::prefab_cmds::PREFAB_EXTENSION].iter().any(|e| path.ends_with(&format!(".{e}")))
}

/// Whether a sprite's image may go into a sheet: it names an image, has no normal map and its
/// object no Sprite Animation.
fn packable(components: &Value) -> Option<String> {
    let sprite = components.get("sprite")?;
    if components.get("spriteAnimation").is_some() || sprite.get("normal").and_then(Value::as_str).is_some_and(|n| !n.is_empty()) {
        return None;
    }
    let image = sprite.get("image")?.as_str()?.replace('\\', "/");
    let lower = image.to_ascii_lowercase();
    ([".png", ".jpg", ".jpeg"].iter().any(|e| lower.ends_with(e))).then_some(image)
}

/// Packs the images of the sprites in `files` into sheets, adds the sheets to `files` and turns
/// the sprites to them. Files it cannot read are left as they are, and so are the images in `kept`
/// (pictures with a stand-in per language, which the game reads by their own path).
pub fn pack_sprite_images(files: &mut Files, kept: &std::collections::BTreeSet<String>) -> Packed {
    let index: HashMap<String, usize> = files.iter().enumerate().map(|(n, (path, _))| (path.clone(), n)).collect();
    // The scenes and prefabs, read, and their sprites by image.
    let mut documents: BTreeMap<usize, Value> = BTreeMap::new();
    let mut uses: BTreeMap<String, Vec<Use>> = BTreeMap::new();
    for (n, (path, bytes)) in files.iter().enumerate() {
        if !lists_objects(path) {
            continue;
        }
        let Ok(document) = serde_json::from_slice::<Value>(bytes) else { continue };
        let Some(objects) = document.get("objects").and_then(Value::as_array) else { continue };
        let mut any = false;
        for (object, entry) in objects.iter().enumerate() {
            if let Some(image) = entry.get("components").and_then(packable) {
                uses.entry(image).or_default().push(Use { file: n, object });
                any = true;
            }
        }
        if any {
            documents.insert(n, document);
        }
    }
    // The images that can go, grouped by their import settings.
    let mut groups: BTreeMap<Vec<u8>, Vec<(String, bayleaf_render::assets::Image)>> = BTreeMap::new();
    let mut sizes: HashMap<String, (f64, f64)> = HashMap::new();
    for path in uses.keys().filter(|path| !kept.contains(*path)) {
        let Some(&n) = index.get(path) else { continue };
        let Ok(image) = bayleaf_render::assets::decode_image(&files[n].1) else { continue };
        if image.light.is_some() || image.width == 0 || image.height == 0 || image.width > MAX_PACKED_SIDE || image.height > MAX_PACKED_SIDE {
            continue;
        }
        sizes.insert(path.clone(), (f64::from(image.width), f64::from(image.height)));
        let settings = format!("{path}.{}", bayleaf_render::assets::import::SETTINGS_EXTENSION);
        let key = index.get(&settings).map(|&s| files[s].1.clone()).unwrap_or_default();
        groups.entry(key).or_default().push((path.clone(), image));
    }
    let mut placed: HashMap<String, Placed> = HashMap::new();
    let mut index: BTreeMap<String, PackedImage> = BTreeMap::new();
    let mut packed = Packed::default();
    let mut added: Files = Vec::new();
    for (settings, mut images) in groups {
        if images.len() < 2 {
            continue;
        }
        // Tallest first, along shelves.
        images.sort_by(|a, b| b.1.height.cmp(&a.1.height).then(a.0.cmp(&b.0)));
        for sheet in shelves(&images) {
            // A name no file of the game has.
            let mut number = packed.sheets + 1;
            while index.contains_key(&format!("{SHEETS_FOLDER}/sheet-{number}.png")) {
                number += 1;
            }
            let name = format!("{SHEETS_FOLDER}/sheet-{number}.png");
            let (width, height) = sheet.iter().fold((0, 0), |(w, h), (n, x, y)| {
                let image = &images[*n].1;
                (w.max(x + image.width + PADDING), h.max(y + image.height + PADDING))
            });
            // Whole blocks of 4, for images kept block-compressed.
            let (width, height) = (width.div_ceil(4) * 4, height.div_ceil(4) * 4);
            let mut rgba = vec![0u8; (width * height * 4) as usize];
            for &(n, x, y) in &sheet {
                blit(&mut rgba, width, &images[n].1, x, y);
            }
            let Ok(bytes) = bayleaf_render::assets::encode_png(width, height, &rgba) else { continue };
            for &(n, x, y) in &sheet {
                let (path, image) = &images[n];
                placed.insert(path.clone(), Placed { sheet: name.clone(), x, y });
                index.insert(path.clone(), PackedImage { sheet: name.clone(), x, y, width: image.width, height: image.height });
                packed.images += 1;
            }
            added.push((name.clone(), bytes));
            if !settings.is_empty() {
                added.push((format!("{name}.{}", bayleaf_render::assets::import::SETTINGS_EXTENSION), settings.clone()));
            }
            packed.sheets += 1;
        }
    }
    // Each sprite turned to its sheet, showing the same part of its image as before.
    for (image, users) in &uses {
        let (Some(place), Some(&(iw, ih))) = (placed.get(image), sizes.get(image)) else { continue };
        for user in users {
            let Some(sprite) = documents.get_mut(&user.file).and_then(|d| d["objects"][user.object]["components"].get_mut("sprite")) else { continue };
            let region = sprite.get("region").cloned().unwrap_or(Value::Null);
            let number = |key: &str| region.get(key).and_then(Value::as_f64).unwrap_or(0.0);
            let (w, h) = (number("width"), number("height"));
            let whole = w <= 0.0 || h <= 0.0;
            // Kept inside its own image, so it never shows a neighbour's pixels.
            let (rx, ry) = if whole { (0.0, 0.0) } else { (number("x").clamp(0.0, iw - 1.0), number("y").clamp(0.0, ih - 1.0)) };
            let (rw, rh) = if whole { (iw, ih) } else { (w.min(iw - rx), h.min(ih - ry)) };
            sprite["image"] = Value::from(place.sheet.clone());
            sprite["region"] = serde_json::json!({
                "x": f64::from(place.x) + rx,
                "y": f64::from(place.y) + ry,
                "width": rw,
                "height": rh,
            });
        }
    }
    for (n, document) in documents {
        if let Ok(bytes) = serde_json::to_vec_pretty(&document) {
            files[n].1 = bytes;
        }
    }
    // Where each image went, for scripts that show another image on a sprite.
    if !index.is_empty()
        && let Ok(bytes) = serde_json::to_vec_pretty(&IndexFile { format: INDEX_FORMAT.to_owned(), version: INDEX_VERSION, images: index })
    {
        files.retain(|(path, _)| path != INDEX_FILE);
        added.push((INDEX_FILE.to_owned(), bytes));
    }
    files.extend(added);
    packed
}

/// The images (by their place in `images`, tallest first) laid in rows across sheets
/// [`SHEET_SIDE`] wide and high, each with its top left corner inside its ring of copied edge.
fn shelves(images: &[(String, bayleaf_render::assets::Image)]) -> Vec<Vec<(usize, u32, u32)>> {
    let mut sheets: Vec<Vec<(usize, u32, u32)>> = vec![Vec::new()];
    let (mut x, mut y, mut row) = (0u32, 0u32, 0u32);
    for (n, (_, image)) in images.iter().enumerate() {
        let (w, h) = (image.width + 2 * PADDING, image.height + 2 * PADDING);
        if x + w > SHEET_SIDE {
            (x, y, row) = (0, y + row, 0);
        }
        if y + h > SHEET_SIDE {
            sheets.push(Vec::new());
            (x, y, row) = (0, 0, 0);
        }
        if let Some(sheet) = sheets.last_mut() {
            sheet.push((n, x + PADDING, y + PADDING));
        }
        x += w;
        row = row.max(h);
    }
    sheets.retain(|s| !s.is_empty());
    sheets
}

/// Copies `image` into a sheet `width` pixels wide with its top left corner at (`x`, `y`), and
/// rings it with copies of its edge pixels [`PADDING`] wide.
fn blit(sheet: &mut [u8], width: u32, image: &bayleaf_render::assets::Image, x: u32, y: u32) {
    let pad = PADDING as i64;
    for row in -pad..i64::from(image.height) + pad {
        for column in -pad..i64::from(image.width) + pad {
            let from_x = column.clamp(0, i64::from(image.width) - 1) as usize;
            let from_y = row.clamp(0, i64::from(image.height) - 1) as usize;
            let from = (from_y * image.width as usize + from_x) * 4;
            let to_x = (i64::from(x) + column) as usize;
            let to_y = (i64::from(y) + row) as usize;
            let to = (to_y * width as usize + to_x) * 4;
            if let (Some(source), Some(target)) = (image.rgba.get(from..from + 4), sheet.get_mut(to..to + 4)) {
                target.copy_from_slice(source);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Packed, pack_sprite_images};
    use serde_json::{Value, json};
    use std::collections::BTreeSet;

    /// A PNG `width` by `height` whose pixels differ from each other and from other seeds', and its pixels.
    fn png(width: u32, height: u32, seed: u8) -> (Vec<u8>, Vec<u8>) {
        let rgba: Vec<u8> =
            (0..width * height).flat_map(|i| [seed.wrapping_mul(70), (i as u8).wrapping_mul(13), seed.wrapping_add((i as u8).wrapping_mul(3)), 255]).collect();
        (bayleaf_render::assets::encode_png(width, height, &rgba).unwrap(), rgba)
    }

    fn object(n: u32, sprite: Value) -> Value {
        json!({"id": format!("{n:032x}"), "parent": null, "components": {"sprite": sprite}})
    }

    fn sprite(image: &str, extra: Value) -> Value {
        let mut sprite = json!({"color": [1, 1, 1, 1], "size": [1, 1], "image": image});
        sprite.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        sprite
    }

    /// The pixels of `image` inside a region of it.
    fn crop(image: &bayleaf_render::assets::Image, region: &Value) -> Vec<u8> {
        let n = |key: &str| region[key].as_f64().unwrap() as usize;
        let (x, y, w, h) = (n("x"), n("y"), n("width"), n("height"));
        let row_start = |row: usize| (row * image.width as usize + x) * 4;
        (y..y + h).flat_map(|row| image.rgba[row_start(row)..row_start(row) + w * 4].to_vec()).collect()
    }

    fn file<'a>(files: &'a [(String, Vec<u8>)], path: &str) -> &'a [u8] {
        &files.iter().find(|(p, _)| p == path).unwrap_or_else(|| panic!("{path} is there")).1
    }

    #[test]
    fn sprites_images_go_into_one_sheet_where_each_sprite_shows_the_pixels_it_showed() {
        let (a, a_pixels) = png(4, 4, 1);
        let (b, b_pixels) = png(3, 5, 2);
        let (n, _) = png(2, 2, 3);
        let scene = json!({"format": "bayleaf.scene", "version": 57, "objects": [
            object(1, sprite("art/a.png", json!({}))),
            object(2, sprite("art/b.png", json!({"region": {"x": 1, "y": 2, "width": 2, "height": 3}}))),
            object(3, sprite("art/n.png", json!({"normal": "art/n.png"}))),
            object(4, sprite("art/a.png", json!({}))),
        ]});
        let mut files = vec![
            ("scenes/s.bscene".to_owned(), serde_json::to_vec(&scene).unwrap()),
            ("art/a.png".to_owned(), a),
            ("art/b.png".to_owned(), b),
            ("art/n.png".to_owned(), n),
        ];
        assert_eq!(pack_sprite_images(&mut files, &BTreeSet::new()), Packed { sheets: 1, images: 2 }, "a normal-mapped sprite keeps its image");
        let scene: Value = serde_json::from_slice(file(&files, "scenes/s.bscene")).unwrap();
        let sheet = bayleaf_render::assets::decode_image(file(&files, "sheets/sheet-1.png")).unwrap();
        let shown = |object: usize| scene["objects"][object]["components"]["sprite"].clone();
        for object in [0, 3] {
            assert_eq!(shown(object)["image"], "sheets/sheet-1.png");
            assert_eq!(crop(&sheet, &shown(object)["region"]), a_pixels, "the whole of a.png");
        }
        let b_part: Vec<u8> = (2..5).flat_map(|row| b_pixels[(row * 3 + 1) * 4..(row * 3 + 3) * 4].to_vec()).collect();
        assert_eq!(crop(&sheet, &shown(1)["region"]), b_part, "the part of b.png it showed");
        assert_eq!(shown(2)["image"], "art/n.png");
        assert!(shown(2).get("region").is_none(), "left as it was");
        assert!(files.iter().any(|(p, _)| p == "art/a.png"), "the images still go along");
        // The index says where each packed image went, all of it, and only those.
        let index: Value = serde_json::from_slice(file(&files, super::INDEX_FILE)).unwrap();
        let place = &index["images"]["art/b.png"];
        assert_eq!(place["sheet"], "sheets/sheet-1.png");
        let whole = json!({"x": place["x"], "y": place["y"], "width": place["width"], "height": place["height"]});
        assert_eq!(crop(&sheet, &whole), b_pixels, "all of b.png");
        assert!(index["images"].get("art/n.png").is_none());
        let doc: bayleaf_scene::doc::SceneDoc = serde_json::from_value(scene).unwrap();
        assert!(bayleaf_scene::Scene::from_doc(&doc).is_ok(), "the scene still loads");
    }

    #[test]
    fn images_read_another_way_share_sheets_only_with_their_own_kind() {
        let images = ["art/a.png", "art/b.png", "art/sharp.png"];
        let objects: Vec<Value> = images.iter().enumerate().map(|(n, i)| object(n as u32 + 1, sprite(i, json!({})))).collect();
        let scene = json!({"format": "bayleaf.scene", "version": 57, "objects": objects});
        let mut files: Vec<(String, Vec<u8>)> = images.iter().enumerate().map(|(n, i)| ((*i).to_owned(), png(2, 2, n as u8).0)).collect();
        files.push(("scenes/s.bscene".to_owned(), serde_json::to_vec(&scene).unwrap()));
        let sharp = json!({"format": "bayleaf.import", "version": 3, "image": {"mipmaps": false, "sharp": true}});
        files.push(("art/sharp.png.bimport".to_owned(), serde_json::to_vec(&sharp).unwrap()));
        assert_eq!(pack_sprite_images(&mut files, &BTreeSet::new()), Packed { sheets: 1, images: 2 }, "the sharp image would be alone in its sheet");
        let scene: Value = serde_json::from_slice(file(&files, "scenes/s.bscene")).unwrap();
        let named: Vec<&str> = (0..3).map(|n| scene["objects"][n]["components"]["sprite"]["image"].as_str().unwrap()).collect();
        assert_eq!(named, ["sheets/sheet-1.png", "sheets/sheet-1.png", "art/sharp.png"]);
    }

    /// A picture with a stand-in per language stays out of the sheets: the game reads it by its own
    /// path, and so shows its stand-in in the language it plays in.
    #[test]
    fn a_picture_with_stand_ins_per_language_stays_out_of_the_sheets() {
        let images = ["art/a.png", "art/b.png", "art/sign.png"];
        let objects: Vec<Value> = images.iter().enumerate().map(|(n, i)| object(n as u32 + 1, sprite(i, json!({})))).collect();
        let scene = json!({"format": "bayleaf.scene", "version": 57, "objects": objects});
        let mut files: Vec<(String, Vec<u8>)> = images.iter().enumerate().map(|(n, i)| ((*i).to_owned(), png(2, 2, n as u8).0)).collect();
        files.push(("scenes/s.bscene".to_owned(), serde_json::to_vec(&scene).unwrap()));
        let kept: BTreeSet<String> = ["art/sign.png".to_owned()].into();
        assert_eq!(pack_sprite_images(&mut files, &kept), Packed { sheets: 1, images: 2 });
        let scene: Value = serde_json::from_slice(file(&files, "scenes/s.bscene")).unwrap();
        let sign = &scene["objects"][2]["components"]["sprite"];
        assert_eq!(sign["image"], "art/sign.png", "it keeps its own path");
        assert!(sign.get("region").is_none());
    }

    #[test]
    fn an_exported_game_shows_its_sprites_from_a_sheet_as_the_project_did() {
        use crate::{CommandRegistry, Session};
        let registry = CommandRegistry::with_builtins();
        let mut session = Session::default();
        let base = std::env::temp_dir().join(format!("bayleaf-sheets-export-{}", std::process::id()));
        std::fs::remove_dir_all(&base).ok();
        let project = base.join("Sheets");
        registry.execute(&mut session, "project.new", &json!({"path": project})).unwrap();
        std::fs::create_dir_all(project.join("art")).unwrap();
        std::fs::write(project.join("art/a.png"), png(4, 4, 1).0).unwrap();
        std::fs::write(project.join("art/b.png"), png(3, 5, 2).0).unwrap();
        // Two sprites side by side, and a camera looking at them along -Z.
        let placed = |n: u32, image: &str, x: f32| {
            let mut entry = object(n, sprite(image, json!({"size": [2, 2]})));
            entry["components"]["transform"] = json!({"position": [x, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]});
            entry
        };
        let mut camera = object(3, json!(null));
        camera["components"] = json!({"camera": {"projection": "orthographic", "fov": 60, "size": 2, "near": 0.1, "far": 100},
            "transform": {"position": [0, 0, 10], "rotation": [0, 0, 0], "scale": [1, 1, 1]}});
        let scene = json!({"format": "bayleaf.scene", "version": bayleaf_scene::doc::VERSION, "objects": [placed(1, "art/a.png", -1.0), placed(2, "art/b.png", 1.0), camera]});
        std::fs::write(project.join("scenes/sprites.bscene"), serde_json::to_vec_pretty(&scene).unwrap()).unwrap();
        let player = base.join("player-program");
        std::fs::write(&player, [b"the player".as_slice(), &crate::export::FORMATS].concat()).unwrap();
        let out = base.join("out");
        registry.execute(&mut session, "project.export", &json!({"folder": out, "player": player})).unwrap();
        let program = out.join("Sheets").join(format!("Sheets{}", std::env::consts::EXE_SUFFIX));
        let packed = crate::pack::unpack(&std::fs::read(out.join("Sheets").join(crate::pack::PACK_FILE)).unwrap()).unwrap();
        assert!(packed.iter().any(|(p, _)| p == "sheets/sheet-1.png"), "the sprites' images are in a sheet");
        let exported: Value = serde_json::from_slice(file(&packed, "scenes/sprites.bscene")).unwrap();
        assert_eq!(exported["objects"][1]["components"]["sprite"]["image"], "sheets/sheet-1.png", "and the sprites show it");

        // The game draws them as the project did, where there is a GPU to draw with.
        let render = |session: &mut Session, path: &std::path::Path| {
            registry
                .execute(session, "scene.render", &json!({"path": path, "width": 64, "height": 32}))
                .map(|_| bayleaf_render::assets::load_image(path).unwrap())
        };
        registry.execute(&mut session, "scene.open", &json!({"path": project.join("scenes/sprites.bscene")})).unwrap();
        let before = render(&mut session, &base.join("before.png"));
        let found = crate::export::packaged_game(&program, None).unwrap();
        let mut game = Session::default();
        registry.execute(&mut game, "project.open", &json!({"path": found})).unwrap();
        registry.execute(&mut game, "scene.open", &json!({"path": found.parent().unwrap().join("scenes/sprites.bscene")})).unwrap();
        let after = render(&mut game, &base.join("after.png"));
        match (before, after) {
            (Ok(before), Ok(after)) => {
                let colours: std::collections::HashSet<&[u8]> = before.rgba.chunks(4).collect();
                assert!(colours.len() > 8, "the sprites' pixels show");
                let most = before.rgba.iter().zip(&after.rgba).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
                assert!(most <= 2, "the exported game looks the same: pixels differ by up to {most}");
            }
            (Err(e), _) | (_, Err(e)) => assert!(std::env::var_os("BAYLEAF_GPU_REQUIRED").is_none(), "no GPU to draw with: {e:?}"),
        }
        std::fs::remove_dir_all(&base).ok();
    }

    /// While a game plays, a script's new image for a sprite shows from its sheet when the image
    /// was packed, and as itself otherwise, all of it either way.
    #[test]
    fn a_sprite_shown_another_image_shows_it_from_its_sheet_or_as_itself() {
        use crate::{CommandRegistry, Session};
        let registry = CommandRegistry::with_builtins();
        let mut session = Session::default();
        let base = std::env::temp_dir().join(format!("bayleaf-sheets-show-{}", std::process::id()));
        std::fs::remove_dir_all(&base).ok();
        let project = base.join("Show");
        registry.execute(&mut session, "project.new", &json!({"path": project})).unwrap();
        let scene = json!({"format": "bayleaf.scene", "version": 57, "objects": [
            object(1, sprite("art/a.png", json!({}))),
            object(2, sprite("art/b.png", json!({"region": {"x": 1, "y": 1, "width": 1, "height": 1}}))),
        ]});
        // The game as exported: its scene and images, packed.
        let mut files = vec![
            ("scenes/s.bscene".to_owned(), serde_json::to_vec(&scene).unwrap()),
            ("art/a.png".to_owned(), png(4, 4, 1).0),
            ("art/b.png".to_owned(), png(3, 5, 2).0),
            ("art/c.png".to_owned(), png(2, 2, 3).0),
        ];
        pack_sprite_images(&mut files, &BTreeSet::new());
        for (path, bytes) in &files {
            let at = project.join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, bytes).unwrap();
        }
        let index = super::read_index(&project);
        registry.execute(&mut session, "scene.open", &json!({"path": project.join("scenes/s.bscene")})).unwrap();
        registry.execute(&mut session, "play.start", &Value::Null).unwrap();
        let ids: Vec<_> = (1..=2).map(|n: u32| bayleaf_core::StableId::parse_hex(&format!("{n:032x}")).unwrap()).collect();
        let sprite_of = |session: &Session, n: usize| session.scene().component(ids[n], "sprite").unwrap();
        super::show_image(&mut session, ids[1], "art/a.png").unwrap();
        let a = &index["art/a.png"];
        assert_eq!(sprite_of(&session, 1)["image"], a.sheet.as_str());
        let region = sprite_of(&session, 1)["region"].clone();
        let at = |key: &str| region[key].as_f64().unwrap();
        assert_eq!([at("x"), at("y"), at("width"), at("height")], [a.x, a.y, a.width, a.height].map(f64::from), "all of a.png, from its sheet");
        // An image that was not packed shows as itself, all of it.
        super::show_image(&mut session, ids[0], "art\\c.png").unwrap();
        assert_eq!(sprite_of(&session, 0)["image"], "art/c.png");
        assert_eq!(sprite_of(&session, 0)["region"]["width"].as_f64(), Some(0.0));
        registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
        assert_eq!(sprite_of(&session, 1)["image"], "sheets/sheet-1.png", "stopping puts the scene back");

        // In the project (no sheets), the sprite just shows the image; an object without a Sprite says so.
        std::fs::remove_file(project.join(super::INDEX_FILE)).unwrap();
        registry.execute(&mut session, "play.start", &Value::Null).unwrap();
        super::show_image(&mut session, ids[1], "art/a.png").unwrap();
        assert_eq!(sprite_of(&session, 1)["image"], "art/a.png");
        let bare = session.scene.create_object(None, "Bare").unwrap();
        assert!(super::show_image(&mut session, bare, "art/a.png").unwrap_err().contains("Sprite"));
        std::fs::remove_dir_all(&base).ok();
    }
}

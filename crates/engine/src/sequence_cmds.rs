//! Sprite sheets made from image sequences (`asset.sequence.import`): the numbered frames an art
//! tool renders, trimmed and packed into one image, with a tile set naming a clip per sequence. Made
//! again from the same frames when they are rendered again.

use std::path::{Path, PathBuf};

use bayleaf_scene::components::SpriteClip;
use bayleaf_scene::tiles::{self, SequenceSource, TileSet};
use serde::Deserialize;
use serde_json::{Value, json};

use bayleaf_render::assets::sequence::{self, Sequence};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

/// Frames a second a clip plays at unless given.
pub const DEFAULT_RATE: f32 = 24.0;

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "asset.sequence.import",
        label: "Make Sprite Sheet",
        menu: "",
        shortcut: "",
        params: "{from?, path?, rate?, pivot?: [x, y], pixelsPerUnit?, viewWidth?}: packs numbered images (walk_0001.png, walk_0002.png, …; relative to the project folder) into one sprite sheet: from is a folder (each sequence in it a clip) or one frame (its sequence). The frames are trimmed of the clear border they share and laid out in a PNG beside the tile set (.btileset) at path (the sequence's or folder's name unless given), with a clip per sequence at rate frames a second (24 unless given); normal images rendered beside the frames (walk_normal_0001.png or walk_0001_normal.png) become its normal map. pivot is where the object stands in a rendered frame (shares of it, x from the left, y up from the bottom; its centre unless given). pixelsPerUnit sets how large a frame is placed (frame pixels to one scene unit), or viewWidth gives the scene units the render's camera saw across (an orthographic camera's scale). A sheet made from frames is made again over itself, keeping its settings unless given, and without from it reads its frames again; any other file there is refused. Returns {path, relative, image, normal, clips, frames, tileSize, columns, rows}",
        prompt: Prompt::None,
        mutates: Mutates::No,
        enabled: always,
        run: sequence_import,
    }]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ImportParams {
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    path: Option<PathBuf>,
    #[serde(default)]
    rate: Option<f32>,
    #[serde(default)]
    pivot: Option<[f32; 2]>,
    #[serde(default)]
    pixels_per_unit: Option<f32>,
    #[serde(default)]
    view_width: Option<f32>,
}

/// `path` relative to the project folder, with forward slashes.
fn relative(session: &Session, path: &Path) -> String {
    path.strip_prefix(session.script_dir()).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

fn sequence_import(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ImportParams = parse(params)?;
    let bad = |m: String| CommandError::BadParams(m);
    if p.rate.is_some_and(|r| !(r.is_finite() && r > 0.0 && r <= bayleaf_scene::components::MAX_FRAME_RATE)) {
        return Err(bad(format!("rate must be more than 0 and at most {} frames a second", bayleaf_scene::components::MAX_FRAME_RATE)));
    }
    if p.pivot.is_some_and(|v| !v.iter().all(|c| c.is_finite() && (-10.0..=10.0).contains(c))) {
        return Err(bad("pivot must be two numbers, shares of the frame from -10 to 10".to_owned()));
    }
    let most = bayleaf_scene::components::MAX_PIXELS_PER_UNIT;
    if p.pixels_per_unit.is_some_and(|v| !(v.is_finite() && v > 0.0 && v <= most)) {
        return Err(bad(format!("pixelsPerUnit must be more than 0 and at most {most}")));
    }
    if p.view_width.is_some_and(|v| !(v.is_finite() && v > 0.0 && v <= 1e6)) {
        return Err(bad("viewWidth must be more than 0 scene units".to_owned()));
    }
    if p.pixels_per_unit.is_some() && p.view_width.is_some() {
        return Err(bad("give pixelsPerUnit or viewWidth, not both".to_owned()));
    }

    // The sheet already there, when it was made from frames: its settings stand unless given.
    let given_path = p.path.clone();
    let earlier_at = |path: &Path| -> Result<Option<TileSet>, CommandError> {
        let full = session.allowed(&session.script_dir().join(path), Access::Write)?;
        if !full.exists() {
            return Ok(None);
        }
        match TileSet::load(&full) {
            Ok(set) if set.sequence.is_some() => Ok(Some(set)),
            _ => Err(bad(format!("{} is already there and was not made from frames", full.display()))),
        }
    };
    let (from, earlier) = match (&p.from, &given_path) {
        (Some(from), _) => (from.replace('\\', "/"), None),
        (None, Some(path)) => {
            let set = earlier_at(path)?.ok_or_else(|| bad(format!("{} is not a sheet made from frames: give from", path.display())))?;
            let from = set.sequence.as_ref().map(|s| s.from.clone()).unwrap_or_default();
            (from, Some(set))
        }
        (None, None) => return Err(bad("give from (a folder or a frame of a sequence), or the path of a sheet made from frames".to_owned())),
    };
    let source = session.allowed(&session.script_dir().join(&from), Access::Read)?;
    let sequences: Vec<Sequence> = if source.is_dir() {
        sequence::in_folder(&source).map_err(bad)?
    } else if source.is_file() {
        vec![sequence::of_image(&source).map_err(bad)?]
    } else {
        return Err(bad(format!("{} is not there", source.display())));
    };

    // Where it goes: the folder's or the sequence's name, inside the folder or beside the frames.
    let target = match &given_path {
        Some(path) => path.clone(),
        None => {
            let folder = if source.is_dir() { source.clone() } else { source.parent().map(Path::to_path_buf).unwrap_or_default() };
            let name =
                if source.is_dir() { folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() } else { sequences[0].name.clone() };
            let name = if name.is_empty() { "sheet".to_owned() } else { name };
            PathBuf::from(relative(session, &folder.join(format!("{name}.{}", tiles::EXTENSION))))
        }
    };
    if !target.to_string_lossy().to_ascii_lowercase().ends_with(&format!(".{}", tiles::EXTENSION)) {
        return Err(bad(format!("give a .{} path", tiles::EXTENSION)));
    }
    let earlier = match earlier {
        Some(set) => Some(set),
        None => earlier_at(&target)?,
    };
    let path = session.allowed(&session.script_dir().join(&target), Access::Write)?;
    let image_path = path.with_extension("png");
    let normal_path = image_path.with_file_name(format!("{}_normal.png", path.file_stem().map(|s| s.to_string_lossy()).unwrap_or_default()));
    for written in [&image_path, &normal_path] {
        session.allowed(written, Access::Write)?;
        if earlier.is_none() && written.exists() {
            return Err(bad(format!("{} is already there", written.display())));
        }
    }

    // Every frame read through the confinement, then packed.
    let mut loaded = Vec::new();
    for found in &sequences {
        let mut frames = Vec::new();
        let mut normals = Vec::new();
        for (frame, normal) in found.frames.iter().zip(&found.normals) {
            let read = |path: &Path| -> Result<bayleaf_render::assets::Image, CommandError> {
                let full = session.allowed(path, Access::Read)?;
                bayleaf_render::assets::load_image(&full).map_err(|e| bad(format!("{}: {e}", full.display())))
            };
            frames.push(read(frame)?);
            normals.push(normal.as_deref().map(read).transpose()?);
        }
        loaded.push((frames, normals));
    }
    let sheet = sequence::pack(&loaded).map_err(bad)?;

    let before = earlier.as_ref().and_then(|e| e.sequence.clone());
    let rate = p.rate.or(before.as_ref().map(|b| b.rate)).unwrap_or(DEFAULT_RATE);
    let pivot = p.pivot.or(before.as_ref().map(|b| b.pivot)).unwrap_or([0.5, 0.5]);
    let pixels_per_unit =
        p.pixels_per_unit.or(p.view_width.map(|w| sheet.frame_size[0] as f32 / w)).or(earlier.as_ref().map(|e| e.pixels_per_unit)).unwrap_or(0.0).min(most);
    let clips: Vec<SpriteClip> = sequences
        .iter()
        .zip(&sheet.clips)
        .map(|(found, frames)| {
            // A clip made again keeps the events marked on its frames that are still there.
            let events = earlier
                .as_ref()
                .and_then(|e| e.clips.iter().find(|c| c.name == found.name))
                .map(|c| c.events.iter().filter(|e| (e.frame as usize) < frames.len()).cloned().collect())
                .unwrap_or_default();
            SpriteClip { name: found.name.clone(), frames: frames.clone(), rate, events }
        })
        .collect();

    let write = |image: &bayleaf_render::assets::Image, to: &Path| {
        bayleaf_render::Image { width: image.width, height: image.height, pixels: image.rgba.clone() }
            .write_png(to)
            .map_err(|e| CommandError::Said(crate::msg!("{problem}", problem = e)))
    };
    write(&sheet.image, &image_path)?;
    let normal = match &sheet.normal {
        Some(normal) => {
            write(normal, &normal_path)?;
            relative(session, &normal_path)
        }
        None => String::new(),
    };
    let count = sheet.columns * sheet.rows;
    let set = TileSet {
        image: relative(session, &image_path),
        normal: normal.clone(),
        tile_size: sheet.tile_size,
        columns: sheet.columns,
        rows: sheet.rows,
        solid: earlier.as_ref().map(|e| e.solid.iter().copied().filter(|t| *t < count).collect()).unwrap_or_default(),
        one_way: earlier.as_ref().map(|e| e.one_way.iter().copied().filter(|o| o.tile < count).collect()).unwrap_or_default(),
        clips,
        pivot: sequence::pivot_in_tile(sheet.frame_size, sheet.trim, pivot),
        pixels_per_unit,
        sequence: Some(SequenceSource { from, rate, pivot }),
        // Joined groups and animated tiles stay while their tiles are still there.
        groups: earlier.as_ref().map(|e| e.groups.iter().filter(|g| g.tiles.iter().all(|[_, t]| *t < count)).cloned().collect()).unwrap_or_default(),
        animated: earlier
            .as_ref()
            .map(|e| e.animated.iter().filter(|a| a.tile < count && a.frames.iter().all(|f| f.tile < count)).cloned().collect())
            .unwrap_or_default(),
    };
    set.save(&path)?;
    Ok(json!({
        "path": path,
        "relative": relative(session, &path),
        "image": set.image,
        "normal": normal,
        "clips": set.clips.iter().map(|c| c.name.clone()).collect::<Vec<_>>(),
        "frames": sheet.clips.iter().map(Vec::len).sum::<usize>(),
        "tileSize": set.tile_size,
        "columns": set.columns,
        "rows": set.rows,
    }))
}

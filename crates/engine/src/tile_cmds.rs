//! Tile sets (`tileset.create`, `tileset.get`, `tileset.solid.set`, `tileset.normal.set`) and painting Tile Maps
//! (`tilemap.paint`, `tilemap.cells`): the Tile Maps module's commands, which the Scene view's
//! painting and the Inspector's tile picker use too.

use std::path::{Path, PathBuf};

use bayleaf_core::StableId;
use bayleaf_scene::components::{SceneComponent, TileMap};
use bayleaf_scene::tiles::{self, TileSet};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

/// Most cells one `tilemap.paint` or `tilemap.cells` call covers.
pub const MAX_CELLS_PER_CALL: i64 = 65_536;

pub(crate) fn commands() -> Vec<CommandSpec> {
    let spec = |id, label, params, mutates, run| CommandSpec { id, label, menu: "", shortcut: "", params, prompt: Prompt::None, mutates, enabled: always, run };
    vec![
        spec(
            "tileset.create",
            "Make Tile Set",
            "{image, tileSize?: [w, h], path?}: writes a tile set (.btileset) cutting a PNG or JPEG image (relative to the project folder) into tiles of tileSize pixels (16 by 16 unless given), numbered across then down from 0; path is where it goes (the image's own name with .btileset unless given), and a file already there is refused. An image of the same size beside it named like it with _normal (walk_normal.png for walk.png) becomes its normal map. Returns {path, relative, columns, rows, normal}",
            Mutates::No,
            tileset_create,
        ),
        spec(
            "tileset.get",
            "Read Tile Set",
            "{path}: a tile set (.btileset); returns {tileSet: {image, normal?, tileSize, columns, rows, solid}}",
            Mutates::No,
            tileset_get,
        ),
        spec(
            "tileset.solid.set",
            "Set Solid Tiles",
            "{path, tiles: [n], solid: bool}: makes the tiles solid (2D Physics gives a Tile Map's solid tiles colliders) or not, and writes the tile set; returns {solid}",
            Mutates::No,
            tileset_solid_set,
        ),
        spec(
            "tileset.normal.set",
            "Set Tile Set Normal Map",
            "{path, normal}: gives the tile set a normal map (a PNG or JPEG the size of its image, relative to the project folder; \"\" for none), which turns its tiles and frames toward point and spot 2D lights, and writes the tile set; returns {normal}",
            Mutates::No,
            tileset_normal_set,
        ),
        spec(
            "tilemap.paint",
            "Paint Tiles",
            "{id, tile: n | null, cells?: [[x, y]], from?: [x, y], to?: [x, y]}: paints tile n (null empties) into the object's Tile Map, at each of cells and in the rectangle from..to (corners included), at most 65536 cells a call; a tile past the tile set's last is refused. Returns {painted}",
            Mutates::Scene,
            tilemap_paint,
        ),
        spec(
            "tilemap.cells",
            "Read Tiles",
            "{id, from?: [x, y], to?: [x, y]}: the object's painted cells as [x, y, tile], all of them or those in the rectangle from..to; returns {cells, tileSet, cellSize}",
            Mutates::No,
            tilemap_cells,
        ),
    ]
}

/// A tile set's path, relative to the project folder or absolute, checked for `access`.
fn tileset_path(session: &Session, path: &Path, access: Access) -> Result<PathBuf, CommandError> {
    if !path.to_string_lossy().to_ascii_lowercase().ends_with(&format!(".{}", tiles::EXTENSION)) {
        return Err(CommandError::BadParams(format!("give a .{} file", tiles::EXTENSION)));
    }
    session.allowed(&session.script_dir().join(path), access)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct CreateParams {
    image: String,
    #[serde(default = "default_tile_size")]
    tile_size: [u32; 2],
    #[serde(default)]
    path: Option<PathBuf>,
}

fn default_tile_size() -> [u32; 2] {
    [16, 16]
}

fn tileset_create(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: CreateParams = parse(params)?;
    let image = p.image.replace('\\', "/");
    let image_path = session.allowed(&session.script_dir().join(&image), Access::Read)?;
    let target = p.path.unwrap_or_else(|| Path::new(&image).with_extension(tiles::EXTENSION));
    let path = tileset_path(session, &target, Access::Write)?;
    if path.exists() {
        return Err(CommandError::BadParams(format!("{} is already there", path.display())));
    }
    let pixels = bayleaf_render::assets::load_image(&image_path).map_err(|e| CommandError::BadParams(format!("{image}: {e}")))?;
    let mut tiles = TileSet::cut(&image, pixels.width, pixels.height, p.tile_size).map_err(CommandError::BadParams)?;
    tiles.normal = paired_normal(session, &image, (pixels.width, pixels.height)).unwrap_or_default();
    tiles.save(&path)?;
    let relative = path.strip_prefix(session.script_dir()).unwrap_or(&path).to_string_lossy().replace('\\', "/");
    Ok(json!({ "path": path, "relative": relative, "columns": tiles.columns, "rows": tiles.rows, "normal": tiles.normal }))
}

/// The normal map beside `image` (relative to the project folder) named like it with `_normal`,
/// when there is one of `size` that loads.
fn paired_normal(session: &Session, image: &str, size: (u32, u32)) -> Option<String> {
    let (stem, _) = image.rsplit_once('.')?;
    ["png", "jpg", "jpeg"].iter().map(|ext| format!("{stem}_normal.{ext}")).find(|candidate| {
        session
            .allowed(&session.script_dir().join(candidate), Access::Read)
            .ok()
            .filter(|full| full.is_file())
            .and_then(|full| bayleaf_render::assets::load_image(&full).ok())
            .is_some_and(|pixels| (pixels.width, pixels.height) == size)
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathParams {
    path: PathBuf,
}

fn tileset_get(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PathParams = parse(params)?;
    let path = tileset_path(session, &p.path, Access::Read)?;
    Ok(json!({ "tileSet": TileSet::load(&path)? }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SolidParams {
    path: PathBuf,
    tiles: Vec<u32>,
    solid: bool,
}

fn tileset_solid_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SolidParams = parse(params)?;
    let path = tileset_path(session, &p.path, Access::Write)?;
    let mut set = TileSet::load(&path)?;
    if let Some(past) = p.tiles.iter().find(|t| **t >= set.count()) {
        return Err(CommandError::BadParams(format!("tile {past} is past the tile set's last ({})", set.count() - 1)));
    }
    if p.solid {
        set.solid.extend(&p.tiles);
    } else {
        set.solid.retain(|t| !p.tiles.contains(t));
    }
    set.solid.sort_unstable();
    set.solid.dedup();
    set.save(&path)?;
    Ok(json!({ "solid": set.solid }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NormalParams {
    path: PathBuf,
    normal: String,
}

fn tileset_normal_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: NormalParams = parse(params)?;
    let path = tileset_path(session, &p.path, Access::Write)?;
    let mut set = TileSet::load(&path)?;
    let normal = p.normal.replace('\\', "/");
    if !normal.is_empty() {
        let size = |relative: &str| -> Result<(u32, u32), CommandError> {
            let full = session.allowed(&session.script_dir().join(relative), Access::Read)?;
            let pixels = bayleaf_render::assets::load_image(&full).map_err(|e| CommandError::BadParams(format!("{relative}: {e}")))?;
            Ok((pixels.width, pixels.height))
        };
        let (want, have) = (size(&set.image)?, size(&normal)?);
        if want != have {
            return Err(CommandError::BadParams(format!("{normal} is {} by {} pixels; the tile set's image is {} by {}", have.0, have.1, want.0, want.1)));
        }
    }
    set.normal = normal;
    set.validate().map_err(CommandError::BadParams)?;
    set.save(&path)?;
    Ok(json!({ "normal": set.normal }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PaintParams {
    id: StableId,
    tile: Option<u32>,
    #[serde(default)]
    cells: Vec<[i32; 2]>,
    #[serde(default)]
    from: Option<[i32; 2]>,
    #[serde(default)]
    to: Option<[i32; 2]>,
}

/// A rectangle of cells by its lowest and highest corners, both included.
type Corners = ([i32; 2], [i32; 2]);

/// The cells of the rectangle between two corners, both included; refused when they are more than
/// [`MAX_CELLS_PER_CALL`] or only one corner is given.
fn rectangle(from: Option<[i32; 2]>, to: Option<[i32; 2]>) -> Result<Option<Corners>, CommandError> {
    match (from, to) {
        (None, None) => Ok(None),
        (Some(a), Some(b)) => {
            let low = [a[0].min(b[0]), a[1].min(b[1])];
            let high = [a[0].max(b[0]), a[1].max(b[1])];
            let count = (i64::from(high[0]) - i64::from(low[0]) + 1) * (i64::from(high[1]) - i64::from(low[1]) + 1);
            if count > MAX_CELLS_PER_CALL {
                return Err(CommandError::BadParams(format!("the rectangle holds {count} cells; a call covers at most {MAX_CELLS_PER_CALL}")));
            }
            Ok(Some((low, high)))
        }
        _ => Err(CommandError::BadParams("give both corners, from and to".to_owned())),
    }
}

/// The object's Tile Map, or why there is none.
fn tile_map(session: &Session, id: StableId) -> Result<TileMap, CommandError> {
    if !session.scene().contains(id) {
        return Err(CommandError::BadParams(format!("there is no object {id}")));
    }
    session.scene().get::<TileMap>(id).cloned().ok_or_else(|| CommandError::BadParams("the object has no Tile Map".to_owned()))
}

fn tilemap_paint(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PaintParams = parse(params)?;
    let mut map = tile_map(session, p.id)?;
    let area = rectangle(p.from, p.to)?;
    let area_count = area.map_or(0, |(low, high)| (i64::from(high[0]) - i64::from(low[0]) + 1) * (i64::from(high[1]) - i64::from(low[1]) + 1));
    if p.cells.len() as i64 + area_count > MAX_CELLS_PER_CALL {
        return Err(CommandError::BadParams(format!("a call paints at most {MAX_CELLS_PER_CALL} cells")));
    }
    if let Some(tile) = p.tile
        && !map.tile_set.is_empty()
        && let Ok(path) = tileset_path(session, Path::new(&map.tile_set), Access::Read)
        && let Ok(set) = TileSet::load(&path)
        && tile >= set.count()
    {
        return Err(CommandError::BadParams(format!("tile {tile} is past the tile set's last ({})", set.count() - 1)));
    }
    let mut painted = 0_u32;
    let mut paint = |x: i32, y: i32| -> Result<(), CommandError> {
        if map.paint(x, y, p.tile) {
            painted += 1;
            Ok(())
        } else {
            Err(CommandError::BadParams(format!(
                "cell ({x}, {y}) is past the {} cells a map reaches either way, or the map is full",
                bayleaf_scene::components::MAX_TILE_REACH
            )))
        }
    };
    for [x, y] in &p.cells {
        paint(*x, *y)?;
    }
    if let Some((low, high)) = area {
        for y in low[1]..=high[1] {
            for x in low[0]..=high[0] {
                paint(x, y)?;
            }
        }
    }
    map.validate().map_err(CommandError::BadParams)?;
    session.scene.set_component(p.id, TileMap::NAME, serde_json::to_value(&map).map_err(|e| CommandError::Failed(e.to_string()))?)?;
    crate::prefab_cmds::note_override(&mut session.scene, p.id, TileMap::NAME);
    Ok(json!({ "painted": painted }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CellsParams {
    id: StableId,
    #[serde(default)]
    from: Option<[i32; 2]>,
    #[serde(default)]
    to: Option<[i32; 2]>,
}

fn tilemap_cells(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: CellsParams = parse(params)?;
    let map = tile_map(session, p.id)?;
    let cells: Vec<[i32; 3]> = match (p.from, p.to) {
        (None, None) => map.cells.clone(),
        (Some(a), Some(b)) => {
            let (low, high) = ([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]);
            map.cells.iter().filter(|[x, y, _]| (low[0]..=high[0]).contains(x) && (low[1]..=high[1]).contains(y)).copied().collect()
        }
        _ => return Err(CommandError::BadParams("give both corners, from and to".to_owned())),
    };
    Ok(json!({ "cells": cells, "tileSet": map.tile_set, "cellSize": map.cell_size }))
}

/// The tile set at `path` (relative to the project folder), read through the confinement.
pub(crate) fn load_tile_set(session: &Session, path: &str) -> Result<TileSet, CommandError> {
    let full = tileset_path(session, Path::new(path), Access::Read)?;
    Ok(TileSet::load(&full)?)
}

/// The tile sets the scene's Tile Maps name that load, for 2D physics and scripts' rays; those that
/// do not are left out, and their maps do not collide.
pub(crate) fn tile_sets(session: &Session) -> std::collections::HashMap<String, std::sync::Arc<TileSet>> {
    let scene = session.scene();
    let mut sets = std::collections::HashMap::new();
    for (id, _) in scene.world_matrices() {
        let Some(map) = scene.get::<TileMap>(id) else { continue };
        if map.tile_set.is_empty() || sets.contains_key(&map.tile_set) {
            continue;
        }
        if let Ok(path) = tileset_path(session, Path::new(&map.tile_set), Access::Read)
            && let Ok(set) = TileSet::load(&path)
        {
            sets.insert(map.tile_set.clone(), std::sync::Arc::new(set));
        }
    }
    sets
}

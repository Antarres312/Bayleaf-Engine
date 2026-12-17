//! Tile sets (`tileset.create`, `tileset.get`, `tileset.solid.set`, `tileset.normal.set`, their
//! joined groups and animated tiles) and Tile Maps (`tilemap.paint`, `tilemap.joined.paint`,
//! `tilemap.cells`, `tilemap.locate`, and their tile layers): the Tile Maps module's commands,
//! which the Scene view's painting and the Inspector's tile picker use too.

use std::path::{Path, PathBuf};

use bayleaf_core::StableId;
use bayleaf_scene::components::{SceneComponent, TileLayer, TileMap};
use bayleaf_scene::tiles::{self, JoinKind, TileAnimation, TileFrame, TileGroup, TileSet, TileVariant};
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
            "tileset.oneWay.set",
            "Set One-Way Tiles",
            "{path, tiles: [n], oneWay: bool, angle?: degrees}: makes the tiles solid from one side only (and solid), as a one-way Collider 2D: bodies land on the side angle turns their top to (counter-clockwise; 0 is the top) and pass through from the others, and a Character 2D drops through on asking; oneWay false makes them solid from every side again. Writes the tile set; returns {oneWay, solid}",
            Mutates::No,
            tileset_one_way_set,
        ),
        spec(
            "tileset.normal.set",
            "Set Tile Set Normal Map",
            "{path, normal}: gives the tile set a normal map (a PNG or JPEG the size of its image, relative to the project folder; \"\" for none), which turns its tiles and frames toward point and spot 2D lights, and writes the tile set; returns {normal}",
            Mutates::No,
            tileset_normal_set,
        ),
        spec(
            "tileset.group.set",
            "Set Joined Group",
            "{path, name, kind: \"sides\" | \"sidesAndCorners\" | \"hex\", first?: n, tiles?: [[pattern, tile]], variants?: [{pattern, tile, weight}], joins?: [name]}: gives the tile set a joined group (or replaces the one of that name), whose tiles a Tile Map picks by which neighbours are of the group: first lays the kind's 16, 47 or 64 patterns out in increasing order on the tiles from first, and tiles sets a pattern's tile (over first's), the pattern's bits being north 1, north-east 2, east 4, south-east 8, south 16, south-west 32, west 64, north-west 128 (a corner counts only between two sides that join); a hex group's six bits go counter-clockwise from the first side right of the middle (pointy top: east 1, north-east 2, north-west 4, west 8, south-west 16, south-east 32; flat top: north-east 1, north 2, north-west 4, south-west 8, south 16, south-east 32) and it paints on hexagonal grids. variants are tiles shown now and then in place of a pattern's own, by weight against its 1, picked the same for a cell each time; joins names other groups whose tiles count as this one's around it. Without variants or joins, a group replaced keeps its own. Writes the tile set; returns {group}",
            Mutates::No,
            tileset_group_set,
        ),
        spec(
            "tileset.group.remove",
            "Remove Joined Group",
            "{path, name}: takes the joined group away from the tile set (the tiles painted stay) and writes it; returns {groups}, the names left",
            Mutates::No,
            tileset_group_remove,
        ),
        spec(
            "tileset.animation.set",
            "Set Tile Animation",
            "{path, tile, frames: [{tile, seconds}]}: wherever tile is painted it shows the frames' tiles in turn, each for its seconds, over and over (no frames: it shows itself again); writes the tile set and returns {animated}, the animated tiles",
            Mutates::No,
            tileset_animation_set,
        ),
        spec(
            "tilemap.paint",
            "Paint Tiles",
            "{id, tile: n | null, cells?: [[x, y]], from?: [x, y], to?: [x, y], tileLayer?: n}: paints tile n (null empties) into the object's Tile Map, on its tile layer tileLayer (from 0, the first unless given), at each of cells and in the rectangle from..to (corners included), at most 65536 cells a call; a tile past the tile set's last is refused. Returns {painted}",
            Mutates::Scene,
            tilemap_paint,
        ),
        spec(
            "tilemap.joined.paint",
            "Paint Joined Tiles",
            "{id, group: name | null, cells?: [[x, y]], from?: [x, y], to?: [x, y], tileLayer?: n}: paints the cells with the tile set's joined group (null empties them), then gives each painted cell and each neighbour whose tile is of a group the tile matching which of its neighbours count as of that group (its own tiles and those of groups it joins), or one of that pattern's variants picked by the cell's place; hex groups on hexagonal grids, the others on square and isometric grids. Returns {changed}, the cells whose tile changed",
            Mutates::Scene,
            tilemap_joined_paint,
        ),
        spec(
            "tilemap.cells",
            "Read Tiles",
            "{id, from?: [x, y], to?: [x, y], tileLayer?: n}: the painted cells of the object's Tile Map's tile layer (the first unless given) as [x, y, tile], all of them or those in the rectangle from..to; returns {cells, tileSet, cellSize, grid, tileLayers}, tileLayers being the layers' names in drawing order",
            Mutates::No,
            tilemap_cells,
        ),
        spec(
            "tilemap.locate",
            "Locate Cell",
            "{id, at?: [x, y, z], cell?: [x, y]}: where the object's Tile Map lies in the world: the cell under the world point at (along the map's facing) and the world middle of cell, for its grid; returns {cell?, centre?}",
            Mutates::No,
            tilemap_locate,
        ),
        spec(
            "tilemap.layer.add",
            "Add Tile Layer",
            "{id, name?, index?}: adds an empty tile layer to the object's Tile Map, drawn over those before it, at index (on top unless given), named name (Layer and a number unless given; a name taken is refused); returns {index, name}",
            Mutates::Scene,
            tilemap_layer_add,
        ),
        spec(
            "tilemap.layer.remove",
            "Remove Tile Layer",
            "{id, tileLayer}: removes the tile layer and its cells from the object's Tile Map; its last layer stays. Returns {tileLayers}, the names left",
            Mutates::Scene,
            tilemap_layer_remove,
        ),
        spec(
            "tilemap.layer.move",
            "Move Tile Layer",
            "{id, tileLayer, to}: moves the tile layer to place to (0 draws first) in the object's Tile Map; returns {tileLayers}, the names in their new order",
            Mutates::Scene,
            tilemap_layer_move,
        ),
        spec(
            "tilemap.layer.set",
            "Set Tile Layer",
            "{id, tileLayer, name?, visible?, color?: [r, g, b, a], collides?, depth?: {layer, order} | null}: renames the tile layer, shows or hides it, tints and fades it (linear, 0 to 1), makes its solid tiles collide or not with 2D Physics, or gives it a draw depth among sprites of its own apart from the map's (null: the map's again); returns {tileLayer}, the layer without its cells",
            Mutates::Scene,
            tilemap_layer_set,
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
        return Err(CommandError::BadParams(format!("tile {past} is past the tile set's last ({})", set.count().saturating_sub(1))));
    }
    if p.solid {
        set.solid.extend(&p.tiles);
    } else {
        set.solid.retain(|t| !p.tiles.contains(t));
    }
    set.solid.sort_unstable();
    set.solid.dedup();
    // A tile no longer solid is no longer one-way either.
    let solid = set.solid.clone();
    set.one_way.retain(|o| solid.binary_search(&o.tile).is_ok());
    set.save(&path)?;
    Ok(json!({ "solid": set.solid }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct OneWayParams {
    path: PathBuf,
    tiles: Vec<u32>,
    one_way: bool,
    #[serde(default)]
    angle: f32,
}

fn tileset_one_way_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: OneWayParams = parse(params)?;
    let path = tileset_path(session, &p.path, Access::Write)?;
    let mut set = TileSet::load(&path)?;
    if let Some(past) = p.tiles.iter().find(|t| **t >= set.count()) {
        return Err(CommandError::BadParams(format!("tile {past} is past the tile set's last ({})", set.count().saturating_sub(1))));
    }
    set.one_way.retain(|o| !p.tiles.contains(&o.tile));
    if p.one_way {
        set.solid.extend(&p.tiles);
        set.solid.sort_unstable();
        set.solid.dedup();
        set.one_way.extend(p.tiles.iter().map(|tile| tiles::OneWayTile { tile: *tile, angle: p.angle }));
        set.one_way.sort_unstable_by_key(|o| o.tile);
        set.one_way.dedup_by_key(|o| o.tile);
    }
    set.validate().map_err(CommandError::BadParams)?;
    set.save(&path)?;
    Ok(json!({ "oneWay": set.one_way, "solid": set.solid }))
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
struct GroupParams {
    path: PathBuf,
    name: String,
    kind: JoinKind,
    #[serde(default)]
    first: Option<u32>,
    #[serde(default)]
    tiles: Vec<[u32; 2]>,
    #[serde(default)]
    variants: Option<Vec<TileVariant>>,
    #[serde(default)]
    joins: Option<Vec<String>>,
}

fn tileset_group_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: GroupParams = parse(params)?;
    let path = tileset_path(session, &p.path, Access::Write)?;
    let mut set = TileSet::load(&path)?;
    let mut group = match p.first {
        Some(first) => TileGroup::laid_out(&p.name, p.kind, first, set.count()).ok_or_else(|| {
            CommandError::BadParams(format!(
                "the {} patterns from tile {first} run past the tile set's last tile ({})",
                p.kind.patterns().len(),
                set.count().saturating_sub(1)
            ))
        })?,
        None => TileGroup { name: p.name.clone(), kind: p.kind, tiles: Vec::new(), variants: Vec::new(), joins: Vec::new() },
    };
    for [pattern, tile] in p.tiles {
        match group.tiles.binary_search_by_key(&pattern, |[p, _]| *p) {
            Ok(i) => group.tiles[i][1] = tile,
            Err(i) => group.tiles.insert(i, [pattern, tile]),
        }
    }
    let old = set.group(&p.name).cloned();
    group.variants = p.variants.unwrap_or_else(|| old.as_ref().map(|g| g.variants.clone()).unwrap_or_default());
    group.variants.sort_by_key(|v| v.pattern);
    group.joins = p.joins.unwrap_or_else(|| old.map(|g| g.joins).unwrap_or_default());
    match set.groups.iter_mut().find(|g| g.name == p.name) {
        Some(old) => *old = group.clone(),
        None => set.groups.push(group.clone()),
    }
    set.validate().map_err(CommandError::BadParams)?;
    set.save(&path)?;
    Ok(json!({ "group": group }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupNameParams {
    path: PathBuf,
    name: String,
}

fn tileset_group_remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: GroupNameParams = parse(params)?;
    let path = tileset_path(session, &p.path, Access::Write)?;
    let mut set = TileSet::load(&path)?;
    let before = set.groups.len();
    set.groups.retain(|g| g.name != p.name);
    if set.groups.len() == before {
        return Err(CommandError::BadParams(format!("the tile set has no group {}", p.name)));
    }
    // Groups that joined it no longer do.
    for group in &mut set.groups {
        group.joins.retain(|name| *name != p.name);
    }
    set.save(&path)?;
    Ok(json!({ "groups": set.groups.iter().map(|g| g.name.clone()).collect::<Vec<_>>() }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnimationParams {
    path: PathBuf,
    tile: u32,
    frames: Vec<TileFrame>,
}

fn tileset_animation_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: AnimationParams = parse(params)?;
    let path = tileset_path(session, &p.path, Access::Write)?;
    let mut set = TileSet::load(&path)?;
    match (set.animated.binary_search_by_key(&p.tile, |a| a.tile), p.frames.is_empty()) {
        (Ok(i), true) => {
            set.animated.remove(i);
        }
        (Ok(i), false) => set.animated[i].frames = p.frames,
        (Err(i), false) => set.animated.insert(i, TileAnimation { tile: p.tile, frames: p.frames }),
        (Err(_), true) => {}
    }
    set.validate().map_err(CommandError::BadParams)?;
    set.save(&path)?;
    Ok(json!({ "animated": set.animated.iter().map(|a| a.tile).collect::<Vec<_>>() }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct PaintParams {
    id: StableId,
    tile: Option<u32>,
    #[serde(default)]
    cells: Vec<[i32; 2]>,
    #[serde(default)]
    from: Option<[i32; 2]>,
    #[serde(default)]
    to: Option<[i32; 2]>,
    #[serde(default)]
    tile_layer: usize,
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

/// The cells listed and those of the rectangle from..to, at most [`MAX_CELLS_PER_CALL`].
fn cells_to_paint(cells: &[[i32; 2]], from: Option<[i32; 2]>, to: Option<[i32; 2]>) -> Result<Vec<[i32; 2]>, CommandError> {
    let area = rectangle(from, to)?;
    let area_count = area.map_or(0, |(low, high)| (i64::from(high[0]) - i64::from(low[0]) + 1) * (i64::from(high[1]) - i64::from(low[1]) + 1));
    if cells.len() as i64 + area_count > MAX_CELLS_PER_CALL {
        return Err(CommandError::BadParams(format!("a call paints at most {MAX_CELLS_PER_CALL} cells")));
    }
    let mut all = cells.to_vec();
    if let Some((low, high)) = area {
        for y in low[1]..=high[1] {
            all.extend((low[0]..=high[0]).map(|x| [x, y]));
        }
    }
    Ok(all)
}

/// The object's Tile Map, or why there is none.
fn tile_map(session: &Session, id: StableId) -> Result<TileMap, CommandError> {
    if !session.scene().contains(id) {
        return Err(CommandError::BadParams(format!("there is no object {id}")));
    }
    session.scene().get::<TileMap>(id).cloned().ok_or_else(|| CommandError::BadParams("the object has no Tile Map".to_owned()))
}

/// Refuses a tile layer the map does not have.
fn has_layer(map: &TileMap, layer: usize) -> Result<(), CommandError> {
    if layer < map.tile_layers.len() {
        Ok(())
    } else {
        Err(CommandError::BadParams(format!("the Tile Map has tile layers 0 to {}; there is no {layer}", map.tile_layers.len() - 1)))
    }
}

/// Writes the object's changed Tile Map back.
fn put_map(session: &mut Session, id: StableId, map: &TileMap) -> Result<(), CommandError> {
    map.validate().map_err(CommandError::BadParams)?;
    session.scene.set_component(id, TileMap::NAME, serde_json::to_value(map).map_err(|e| CommandError::Failed(e.to_string()))?)?;
    crate::prefab_cmds::note_override(&mut session.scene, id, TileMap::NAME);
    Ok(())
}

fn tilemap_paint(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PaintParams = parse(params)?;
    let mut map = tile_map(session, p.id)?;
    has_layer(&map, p.tile_layer)?;
    let cells = cells_to_paint(&p.cells, p.from, p.to)?;
    if let Some(tile) = p.tile
        && !map.tile_set.is_empty()
        && let Ok(path) = tileset_path(session, Path::new(&map.tile_set), Access::Read)
        && let Ok(set) = TileSet::load(&path)
        && tile >= set.count()
    {
        return Err(CommandError::BadParams(format!("tile {tile} is past the tile set's last ({})", set.count().saturating_sub(1))));
    }
    for &[x, y] in &cells {
        if !map.paint(p.tile_layer, x, y, p.tile) {
            return Err(CommandError::BadParams(format!(
                "cell ({x}, {y}) is past the {} cells a map reaches either way, or the map is full",
                bayleaf_scene::components::MAX_TILE_REACH
            )));
        }
    }
    put_map(session, p.id, &map)?;
    Ok(json!({ "painted": cells.len() }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct JoinedParams {
    id: StableId,
    group: Option<String>,
    #[serde(default)]
    cells: Vec<[i32; 2]>,
    #[serde(default)]
    from: Option<[i32; 2]>,
    #[serde(default)]
    to: Option<[i32; 2]>,
    #[serde(default)]
    tile_layer: usize,
}

fn tilemap_joined_paint(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: JoinedParams = parse(params)?;
    let mut map = tile_map(session, p.id)?;
    has_layer(&map, p.tile_layer)?;
    let cells = cells_to_paint(&p.cells, p.from, p.to)?;
    if map.tile_set.is_empty() {
        return Err(CommandError::BadParams("the Tile Map has no tile set, so no joined groups".to_owned()));
    }
    let set = load_tile_set(session, &map.tile_set)?;
    let group = match &p.group {
        Some(name) => Some(set.group(name).ok_or_else(|| CommandError::BadParams(format!("the tile set has no group {name}")))?),
        None => None,
    };
    let changed = bayleaf_scene::tile_grid::paint_joined(&mut map, p.tile_layer, &set, group, &cells).map_err(CommandError::BadParams)?;
    put_map(session, p.id, &map)?;
    Ok(json!({ "changed": changed }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct CellsParams {
    id: StableId,
    #[serde(default)]
    from: Option<[i32; 2]>,
    #[serde(default)]
    to: Option<[i32; 2]>,
    #[serde(default)]
    tile_layer: usize,
}

fn tilemap_cells(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: CellsParams = parse(params)?;
    let map = tile_map(session, p.id)?;
    has_layer(&map, p.tile_layer)?;
    let layer = &map.tile_layers[p.tile_layer];
    let cells: Vec<[i32; 3]> = match (p.from, p.to) {
        (None, None) => layer.cells.clone(),
        (Some(a), Some(b)) => {
            let (low, high) = ([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]);
            layer.cells.iter().filter(|[x, y, _]| (low[0]..=high[0]).contains(x) && (low[1]..=high[1]).contains(y)).copied().collect()
        }
        _ => return Err(CommandError::BadParams("give both corners, from and to".to_owned())),
    };
    let names: Vec<&str> = map.tile_layers.iter().map(|l| l.name.as_str()).collect();
    Ok(json!({ "cells": cells, "tileSet": map.tile_set, "cellSize": map.cell_size, "grid": map.grid, "tileLayers": names }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LocateParams {
    id: StableId,
    #[serde(default)]
    at: Option<[f64; 3]>,
    #[serde(default)]
    cell: Option<[i32; 2]>,
}

fn tilemap_locate(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: LocateParams = parse(params)?;
    let map = tile_map(session, p.id)?;
    if p.at.is_none() && p.cell.is_none() {
        return Err(CommandError::BadParams("give at, a world point, or cell".to_owned()));
    }
    let world = session.scene().world_matrix(p.id).ok_or_else(|| CommandError::Failed("the object has no place in the world".to_owned()))?;
    if world.determinant().abs() < 1e-12 {
        return Err(CommandError::BadParams("the map is scaled flat, so its cells have no size".to_owned()));
    }
    let mut out = serde_json::Map::new();
    if let Some(at) = p.at {
        let local = world.inverse().transform_point3(bayleaf_core::math::DVec3::from(at));
        if !(local.x.is_finite() && local.y.is_finite()) {
            return Err(CommandError::BadParams("at must be a finite point".to_owned()));
        }
        let (x, y) = map.cell_at(local.x as f32, local.y as f32);
        out.insert("cell".to_owned(), json!([x, y]));
    }
    if let Some([x, y]) = p.cell {
        let reach = bayleaf_scene::components::MAX_TILE_REACH;
        if x.abs() > reach || y.abs() > reach {
            return Err(CommandError::BadParams(format!("a cell is at most {reach} from the map's origin either way")));
        }
        let [cx, cy] = map.cell_centre(x, y);
        let centre = world.transform_point3(bayleaf_core::math::DVec3::new(f64::from(cx), f64::from(cy), 0.0));
        out.insert("centre".to_owned(), json!(centre.to_array()));
    }
    Ok(Value::Object(out))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LayerAddParams {
    id: StableId,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    index: Option<usize>,
}

fn tilemap_layer_add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: LayerAddParams = parse(params)?;
    let mut map = tile_map(session, p.id)?;
    if map.tile_layers.len() >= bayleaf_scene::components::MAX_TILE_LAYERS {
        return Err(CommandError::BadParams(format!("a Tile Map has at most {} tile layers", bayleaf_scene::components::MAX_TILE_LAYERS)));
    }
    let name = match p.name {
        Some(name) if map.tile_layers.iter().any(|l| l.name == name) => return Err(CommandError::BadParams(format!("a tile layer is already named {name}"))),
        Some(name) => name,
        None => (1..).map(|n| format!("Layer {n}")).find(|n| map.tile_layers.iter().all(|l| l.name != *n)).unwrap_or_default(),
    };
    let index = p.index.unwrap_or(map.tile_layers.len());
    if index > map.tile_layers.len() {
        return Err(CommandError::BadParams(format!("index must be 0 to {}", map.tile_layers.len())));
    }
    map.tile_layers.insert(index, TileLayer::new(&name, Vec::new()));
    put_map(session, p.id, &map)?;
    Ok(json!({ "index": index, "name": name }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct LayerParams {
    id: StableId,
    tile_layer: usize,
}

fn layer_names(map: &TileMap) -> Vec<String> {
    map.tile_layers.iter().map(|l| l.name.clone()).collect()
}

fn tilemap_layer_remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: LayerParams = parse(params)?;
    let mut map = tile_map(session, p.id)?;
    has_layer(&map, p.tile_layer)?;
    if map.tile_layers.len() == 1 {
        return Err(CommandError::BadParams("a Tile Map keeps at least one tile layer".to_owned()));
    }
    map.tile_layers.remove(p.tile_layer);
    put_map(session, p.id, &map)?;
    Ok(json!({ "tileLayers": layer_names(&map) }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct LayerMoveParams {
    id: StableId,
    tile_layer: usize,
    to: usize,
}

fn tilemap_layer_move(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: LayerMoveParams = parse(params)?;
    let mut map = tile_map(session, p.id)?;
    has_layer(&map, p.tile_layer)?;
    has_layer(&map, p.to)?;
    let layer = map.tile_layers.remove(p.tile_layer);
    map.tile_layers.insert(p.to, layer);
    put_map(session, p.id, &map)?;
    Ok(json!({ "tileLayers": layer_names(&map) }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct LayerSetParams {
    id: StableId,
    tile_layer: usize,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    visible: Option<bool>,
    #[serde(default)]
    color: Option<[f32; 4]>,
    #[serde(default)]
    collides: Option<bool>,
    /// Absent: unchanged; null: the map's depth again; `{layer, order}`: its own.
    #[serde(default)]
    depth: Option<Value>,
}

fn tilemap_layer_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: LayerSetParams = parse(params)?;
    // Serde reads a null as absent, so a null is told apart in the parameters themselves.
    let depth = match (&p.depth, params.get("depth")) {
        (None, Some(Value::Null)) => Some(None),
        (None, _) => None,
        (Some(given), _) => Some(Some(
            serde_json::from_value::<bayleaf_scene::components::TileDepth>(given.clone())
                .map_err(|e| CommandError::BadParams(format!("depth must be {{layer, order}} or null: {e}")))?,
        )),
    };
    let mut map = tile_map(session, p.id)?;
    has_layer(&map, p.tile_layer)?;
    let layer = &mut map.tile_layers[p.tile_layer];
    if let Some(name) = p.name {
        layer.name = name;
    }
    if let Some(visible) = p.visible {
        layer.visible = visible;
    }
    if let Some(color) = p.color {
        layer.color = color;
    }
    if let Some(collides) = p.collides {
        layer.collides = collides;
    }
    if let Some(depth) = depth {
        layer.depth = depth;
    }
    let mut shown = serde_json::to_value(&*layer).map_err(|e| CommandError::Failed(e.to_string()))?;
    if let Some(fields) = shown.as_object_mut() {
        fields.remove("cells");
    }
    put_map(session, p.id, &map)?;
    Ok(json!({ "tileLayer": shown }))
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

//! Terrain and Scattering (`docs/roadmap.md`, M15): the Terrain module's commands, which the
//! Scene view's brushes use too, the height maps the session holds while they are sculpted, and
//! what the views draw of them. Everything here needs the `terrain` feature; without it the
//! commands refuse and Terrains and Scatters draw nothing.
//!
//! A height map is read when first drawn or edited and kept here; brushes change this copy, each
//! stroke one undo step (the map's bytes before it), and saving the scene writes the changed maps
//! to their files.

#[cfg(feature = "terrain")]
use serde_json::Value;

use crate::{CommandError, CommandSpec, Mutates, Prompt, Session};

/// Most stroke points one command takes.
pub const MAX_POINTS: usize = 4096;

/// The Terrain module's commands.
pub const IDS: &[&str] = &["terrain.create", "terrain.sculpt", "terrain.paint", "terrain.get", "terrain.sample", "scatter.paint", "scatter.get"];

pub(crate) fn commands() -> Vec<CommandSpec> {
    let spec = |id, label, params, mutates, run| CommandSpec {
        id,
        label,
        menu: "",
        shortcut: "",
        params,
        prompt: Prompt::None,
        mutates,
        enabled: crate::not_playing,
        run,
    };
    vec![
        spec(
            "terrain.create",
            "Make Terrain",
            "{id?, name?, resolution?: n, size?: [w, d], height?, path?}: gives the object (a new one named name, \"Terrain\" unless given, without id) a Terrain with a new flat height map of resolution samples a side (129 unless given, 2 to 4097), written to path (a .bterrain file relative to the project folder; next to the scene, named after it, unless given; a file already there is refused). The scene must be saved first. Returns {id, heights, resolution}",
            Mutates::Scene,
            imp::create,
        ),
        spec(
            "terrain.sculpt",
            "Sculpt Terrain",
            "{id, tool: \"raise\"|\"lower\"|\"smooth\"|\"flatten\", points: [[x, z]] or [[x, y, z]], radius, strength, falloff?: 0 to 1 (0.5 unless given), height?}: applies the brush at each point in turn (world coordinates, at most 4096 points), one undo step for them all. Raise and lower move the middle of the brush by strength world units a point; smooth and flatten pull toward the neighbours' average or toward height (world Y; the ground at the first point unless given) by strength, 0 to 1. Falloff is how much of the radius fades. Returns {changed} (samples changed)",
            Mutates::Terrain,
            imp::sculpt,
        ),
        spec(
            "terrain.paint",
            "Paint Terrain",
            "{id, layer: n | name, points: [[x, z]] or [[x, y, z]], radius, strength, falloff?}: paints the Terrain's material layer (its index or name) at each point in turn (world coordinates), by strength 0 to 1, the other layers less so each sample's weights still add up to 1; one undo step. Returns {changed}",
            Mutates::Terrain,
            imp::paint,
        ),
        spec(
            "terrain.get",
            "Read Terrain",
            "{id}: the object's Terrain and its height map: {heights, resolution, size, height, layers: [names], modified, lowest, highest} (lowest and highest in world Y)",
            Mutates::No,
            imp::get,
        ),
        spec(
            "terrain.sample",
            "Read Terrain Heights",
            "{id, points: [[x, z]]}: the ground under each point (world X and Z), at most 4096: {samples: [{y, weights}]}, y the world height (null past the terrain's edge) and weights each layer's share there by name",
            Mutates::No,
            imp::sample,
        ),
        spec(
            "scatter.paint",
            "Paint Scatter",
            "{id, layer: n | name, points: [[x, y, z]], radius, count?: n, erase?: bool}: places count (5 unless given, at most 1000) of the Scatter's layer at random within radius of each point (world coordinates), on the object's Terrain when it has one, else at the point's height; with erase, takes away that layer's painted ones within radius instead (layer null: every layer's). Returns {placed} or {erased}",
            Mutates::Scene,
            imp::scatter_paint,
        ),
        spec(
            "scatter.get",
            "Read Scatter",
            "{id}: how many of each of the object's Scatter layers there are: {layers: [{name, scattered, painted}]}",
            Mutates::No,
            imp::scatter_get,
        ),
    ]
}

/// Takes the parts of a point list: [x, z] or [x, y, z], each finite.
#[cfg(feature = "terrain")]
fn points(value: &[Vec<f64>]) -> Result<Vec<[f64; 3]>, CommandError> {
    if value.is_empty() || value.len() > MAX_POINTS {
        return Err(CommandError::BadParams(format!("give 1 to {MAX_POINTS} points")));
    }
    value
        .iter()
        .map(|p| match p.as_slice() {
            [x, z] if x.is_finite() && z.is_finite() => Ok([*x, 0.0, *z]),
            [x, y, z] if x.is_finite() && y.is_finite() && z.is_finite() => Ok([*x, *y, *z]),
            _ => Err(CommandError::BadParams("each point is [x, z] or [x, y, z], finite numbers".to_owned())),
        })
        .collect()
}

/// The full path of the height map a terrain command's `params` name (checked for writing).
#[cfg(feature = "terrain")]
pub(crate) fn target(session: &Session, params: &Value) -> Result<std::path::PathBuf, CommandError> {
    imp::target(session, params)
}

/// The undo step a terrain command on the map at `path` (from [`target`]) makes: its bytes before it.
#[cfg(feature = "terrain")]
pub(crate) fn snapshot(session: &mut Session, path: std::path::PathBuf) -> Result<crate::Snapshot, CommandError> {
    imp::snapshot(session, path)
}

pub(crate) use imp::Kept;

/// Puts back the maps the prefab edit `kept` was taken for changed: prefab.close with discard.
pub(crate) fn discard_kept(session: &mut Session, kept: Kept) {
    imp::discard_kept(session, kept);
}

/// Writes the maps the open prefab edit changed to their files: with prefab.save.
pub(crate) fn save_kept(session: &mut Session) -> Result<usize, CommandError> {
    imp::save_kept(session)
}

/// Puts a map back as `bytes` held it; returns its bytes before, for the opposite step.
#[cfg(feature = "terrain")]
pub(crate) fn put_back(session: &mut Session, path: &std::path::Path, bytes: &[u8]) -> Result<Vec<u8>, CommandError> {
    imp::put_back(session, path, bytes)
}

/// Puts a map a failed command was run on back as `bytes` held it, if the command changed it.
#[cfg(feature = "terrain")]
pub(crate) fn revert_failed(session: &mut Session, path: &std::path::Path, bytes: &[u8]) {
    imp::revert_failed(session, path, bytes);
}

/// Writes the height maps brushes changed; with the scene's saving.
pub(crate) fn save_all(session: &mut Session) -> Result<usize, CommandError> {
    imp::save_all(session)
}

pub(crate) use imp::Terrains;

/// Where a ray from `origin` along `direction` (world space) meets object `id`'s ground: its
/// Terrain's surface, or for a Scatter without one, its XZ plane within its area. For the Scene
/// view's brushes; `None` if it misses or the build has no terrain module.
pub fn ground_hit(session: &Session, id: bayleaf_core::StableId, origin: [f64; 3], direction: [f64; 3]) -> Option<[f64; 3]> {
    imp::ground_hit(session, id, origin, direction)
}

/// The world point of object `id`'s ground straight under (along its own up axis) the world point
/// `at`, for drawing a brush's outline over the ground; `None` past its edge.
pub fn ground_under(session: &Session, id: bayleaf_core::StableId, at: [f64; 3]) -> Option<[f64; 3]> {
    imp::ground_under(session, id, at)
}
#[cfg(feature = "terrain")]
pub(crate) use imp::draw;
#[cfg(all(feature = "terrain", any(feature = "physics", feature = "physics2d")))]
pub(crate) use imp::heightfields_of;

#[cfg(feature = "terrain")]
mod imp {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, MutexGuard};

    use bayleaf_core::StableId;
    use bayleaf_core::math::{DMat4, DVec3};
    use bayleaf_scene::Scene;
    use bayleaf_scene::terrain::{EXTENSION, Scatter, Terrain};
    use bayleaf_terrain::brush::{Brush, Tool};
    use bayleaf_terrain::draw::{DrawCache, MapRef, Out};
    use bayleaf_terrain::scatter::{self as placing, Surface};
    use bayleaf_terrain::{DEFAULT_RESOLUTION, Ground, HeightMap};
    use serde::Deserialize;
    use serde_json::{Value, json};

    use crate::confine::Access;
    use crate::{CommandError, Session, Snapshot, parse};

    /// A height map the session holds.
    struct Held {
        map: HeightMap,
        /// Changes when the map is replaced as a whole.
        generation: u64,
        /// Changed since it was read or written.
        dirty: bool,
    }

    /// The height maps the session holds, by their full path, and what the views drew of them.
    #[derive(Default)]
    pub(crate) struct Terrains {
        maps: Mutex<HashMap<PathBuf, Result<Held, String>>>,
        next_generation: Mutex<u64>,
        draw: Mutex<DrawCache>,
    }

    fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
        m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    impl Terrains {
        fn generation(&self) -> u64 {
            let mut next = lock(&self.next_generation);
            *next += 1;
            *next
        }

        /// Forgets every map and drawing (another scene was opened).
        pub(crate) fn clear(&self) {
            lock(&self.maps).clear();
            *lock(&self.draw) = DrawCache::default();
        }
    }

    fn missing(id: StableId) -> CommandError {
        CommandError::Said(crate::msg!("object {id} has no Terrain", id = id))
    }

    fn no_file(id: StableId) -> CommandError {
        CommandError::Said(crate::msg!("object {id}'s Terrain has no height map yet; make one with terrain.create", id = id))
    }

    /// The full path of a Terrain's height map, checked for `access`.
    fn map_path(session: &Session, terrain: &Terrain, access: Access) -> Result<PathBuf, CommandError> {
        session.allowed(&session.script_dir().join(&terrain.heights), access)
    }

    /// Runs `f` on the map at `path`, read first if the session does not hold it yet.
    fn with_map<R>(session: &Session, path: &Path, f: impl FnOnce(&mut Held) -> R) -> Result<R, CommandError> {
        let mut maps = lock(&session.terrain.maps);
        let entry = maps.entry(path.to_path_buf()).or_insert_with(|| {
            HeightMap::load(path)
                .map(|map| Held { map, generation: session.terrain.generation(), dirty: false })
                .map_err(|e| format!("{}: {e}", path.display()))
        });
        match entry {
            Ok(held) => Ok(f(held)),
            Err(problem) => Err(CommandError::Failed(problem.clone())),
        }
    }

    fn terrain_of(session: &Session, id: StableId) -> Result<Terrain, CommandError> {
        session.scene.get::<Terrain>(id).cloned().ok_or_else(|| missing(id))
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct IdParams {
        id: StableId,
    }

    pub(crate) fn target(session: &Session, params: &Value) -> Result<PathBuf, CommandError> {
        let id = params.get("id").cloned().map(serde_json::from_value::<StableId>).transpose().map_err(|e| CommandError::BadParams(e.to_string()))?;
        let id = id.ok_or_else(|| CommandError::BadParams("give the id of the object with the Terrain".to_owned()))?;
        let terrain = terrain_of(session, id)?;
        if terrain.heights.is_empty() {
            return Err(no_file(id));
        }
        map_path(session, &terrain, Access::Write)
    }

    pub(crate) fn snapshot(session: &mut Session, path: PathBuf) -> Result<Snapshot, CommandError> {
        let bytes = with_map(session, &path, |held| held.map.to_bytes())?;
        Ok(Snapshot::Terrain(path, bytes))
    }

    /// The maps a prefab edit (`prefab.open`) changed, as they were before it: the bytes of one
    /// the session held with unsaved changes, `None` for one that was as its file is.
    #[derive(Default)]
    pub(crate) struct Kept(HashMap<PathBuf, Option<Vec<u8>>>);

    /// Remembers the map at `path` as it is, the first time the open prefab edit changes it.
    fn keep_for_prefab(session: &mut Session, path: &Path) {
        let Some(edit) = session.prefab_edits.last_mut() else { return };
        if edit.terrain.0.contains_key(path) {
            return;
        }
        let before = match lock(&session.terrain.maps).get(path) {
            Some(Ok(held)) if held.dirty => Some(held.map.to_bytes()),
            _ => None,
        };
        edit.terrain.0.insert(path.to_path_buf(), before);
    }

    pub(crate) fn discard_kept(session: &mut Session, kept: Kept) {
        for (path, before) in kept.0 {
            match before.map(|bytes| HeightMap::from_bytes(&bytes)) {
                Some(Ok(map)) => {
                    let generation = session.terrain.generation();
                    lock(&session.terrain.maps).insert(path, Ok(Held { map, generation, dirty: true }));
                }
                // As its file is: read again when next needed.
                _ => {
                    lock(&session.terrain.maps).remove(&path);
                }
            }
        }
    }

    pub(crate) fn save_kept(session: &mut Session) -> Result<usize, CommandError> {
        let Some(edit) = session.prefab_edits.last() else { return Ok(0) };
        let paths: Vec<PathBuf> = edit.terrain.0.keys().cloned().collect();
        let written = save_maps(session, &paths)?;
        // Now as their files are, which is what discarding later goes back to.
        if let Some(edit) = session.prefab_edits.last_mut() {
            edit.terrain.0.values_mut().for_each(|before| *before = None);
        }
        Ok(written)
    }

    pub(crate) fn put_back(session: &mut Session, path: &Path, bytes: &[u8]) -> Result<Vec<u8>, CommandError> {
        let map = HeightMap::from_bytes(bytes).map_err(|e| CommandError::Said(crate::msg!("the undo step cannot be read: {e}", e = e)))?;
        // A map the session let go of (a discarded prefab edit) is as its file is: read it, so the
        // opposite step has it to go back to. One whose file is gone leaves that step empty.
        let before = with_map(session, path, |held| held.map.to_bytes()).unwrap_or_default();
        let generation = session.terrain.generation();
        lock(&session.terrain.maps).insert(path.to_path_buf(), Ok(Held { map, generation, dirty: true }));
        Ok(before)
    }

    /// After a command on the map at `path` failed: puts it back as `bytes` held it only if the
    /// command changed it, so a map it left alone keeps whether it has unsaved changes.
    pub(crate) fn revert_failed(session: &mut Session, path: &Path, bytes: &[u8]) {
        let unchanged = with_map(session, path, |held| held.map.to_bytes() == bytes).unwrap_or(true);
        if !unchanged {
            let _ = put_back(session, path, bytes);
        }
    }

    pub(crate) fn save_all(session: &mut Session) -> Result<usize, CommandError> {
        let held: Vec<PathBuf> = lock(&session.terrain.maps).keys().cloned().collect();
        save_maps(session, &held)
    }

    /// Writes those of the maps at `paths` that changed since read or written; returns how many.
    fn save_maps(session: &mut Session, paths: &[PathBuf]) -> Result<usize, CommandError> {
        let dirty: Vec<PathBuf> = {
            let maps = lock(&session.terrain.maps);
            paths.iter().filter(|p| maps.get(*p).is_some_and(|h| h.as_ref().is_ok_and(|h| h.dirty))).cloned().collect()
        };
        for path in &dirty {
            let path = session.allowed(path, Access::Write)?;
            with_map(session, &path, |held| {
                held.map.save(&path).map(|()| held.dirty = false).map_err(|e| CommandError::Failed(format!("{}: {e}", path.display())))
            })??;
        }
        Ok(dirty.len())
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct CreateParams {
        #[serde(default)]
        id: Option<StableId>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        resolution: Option<u32>,
        #[serde(default)]
        size: Option<[f32; 2]>,
        #[serde(default)]
        height: Option<f32>,
        #[serde(default)]
        path: Option<String>,
    }

    pub(crate) fn create(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: CreateParams = parse(params)?;
        let map = HeightMap::flat(p.resolution.unwrap_or(DEFAULT_RESOLUTION)).map_err(CommandError::BadParams)?;
        let scene_path = session.scene_path.clone().ok_or_else(|| CommandError::Said(crate::msg!("save the scene first: its height map goes next to it")))?;
        let base = session.script_dir();
        let relative = match p.path {
            Some(path) => {
                if !path.to_ascii_lowercase().ends_with(&format!(".{EXTENSION}")) {
                    return Err(CommandError::BadParams(format!("give a .{EXTENSION} file")));
                }
                path
            }
            None => {
                let dir = scene_path.parent().unwrap_or(Path::new("."));
                let stem = scene_path.file_stem().map_or_else(|| "scene".to_owned(), |s| s.to_string_lossy().into_owned());
                let free = (1..1000).map(|n| dir.join(format!("{stem}-terrain{}.{EXTENSION}", if n == 1 { String::new() } else { format!("-{n}") })));
                let full = free
                    .into_iter()
                    .find(|f| !bayleaf_core::files::is_file(f))
                    .ok_or_else(|| CommandError::Failed("no free name for the height map".to_owned()))?;
                let inside = full.strip_prefix(&base).map_err(|_| CommandError::Failed("the scene is outside the project folder".to_owned()))?;
                inside.to_string_lossy().replace('\\', "/")
            }
        };
        let full = session.allowed(&base.join(&relative), Access::Write)?;
        if bayleaf_core::files::is_file(&full) {
            return Err(CommandError::Said(crate::msg!("{path} is already there", path = relative)));
        }
        let id = match p.id {
            Some(id) if session.scene.contains(id) => id,
            Some(id) => return Err(CommandError::Said(crate::msg!("no object with id {id}", id = id))),
            None => session.scene.create_object(None, p.name.as_deref().unwrap_or("Terrain"))?,
        };
        let mut terrain = session.scene.get::<Terrain>(id).cloned().unwrap_or_default();
        terrain.heights = relative.clone();
        if let Some(size) = p.size {
            terrain.size = size;
        }
        if let Some(height) = p.height {
            terrain.height = height;
        }
        session.scene.set(id, terrain).map_err(CommandError::from)?;
        map.save(&full).map_err(|e| CommandError::Failed(format!("{relative}: {e}")))?;
        let resolution = map.resolution();
        let generation = session.terrain.generation();
        lock(&session.terrain.maps).insert(full, Ok(Held { map, generation, dirty: false }));
        Ok(json!({ "id": id, "heights": relative, "resolution": resolution }))
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct SculptParams {
        id: StableId,
        tool: String,
        points: Vec<Vec<f64>>,
        radius: f32,
        strength: f32,
        #[serde(default = "half")]
        falloff: f32,
        #[serde(default)]
        height: Option<f64>,
    }

    fn half() -> f32 {
        0.5
    }

    /// The object's world matrix and its inverse.
    fn placement(scene: &Scene, id: StableId) -> (DMat4, DMat4) {
        let world = scene.world_matrix(id).unwrap_or(DMat4::IDENTITY);
        (world, world.inverse())
    }

    /// World points and a world radius in the object's space (its X and Z, and how its scale
    /// along them stretches the radius). Refused when the object's transform cannot be undone
    /// (a scale of 0 flattens it), as its points would not be numbers.
    fn local(scene: &Scene, id: StableId, points: &[[f64; 3]], radius: f32) -> Result<(Vec<[f32; 3]>, f32), CommandError> {
        let (world, inverse) = placement(scene, id);
        let local: Vec<[f32; 3]> = points.iter().map(|p| inverse.transform_point3(DVec3::from(*p)).as_vec3().to_array()).collect();
        let stretch = ((world.x_axis.truncate().length() + world.z_axis.truncate().length()) * 0.5).max(1e-9);
        let radius = (f64::from(radius) / stretch) as f32;
        if !(world.determinant() != 0.0 && inverse.is_finite() && local.iter().flatten().all(|v| v.is_finite())) {
            return Err(CommandError::Said(crate::msg!("object {id}'s transform flattens it (a scale of 0), so brushes cannot find points on it", id = id)));
        }
        Ok((local, radius))
    }

    fn brush_on(session: &mut Session, id: StableId, tool: Tool, points: &[[f32; 2]], radius: f32, strength: f32, falloff: f32) -> Result<Value, CommandError> {
        use bayleaf_terrain::brush::{MAX_WORK, apply, work};
        let terrain = terrain_of(session, id)?;
        if terrain.heights.is_empty() {
            return Err(no_file(id));
        }
        let brush = Brush { tool, radius, strength, falloff };
        brush.check().map_err(CommandError::BadParams)?;
        let path = map_path(session, &terrain, Access::Write)?;
        keep_for_prefab(session, &path);
        let changed = with_map(session, &path, |held| {
            let cost = work(&held.map, terrain.size, &brush, points);
            if cost > MAX_WORK {
                return Err(CommandError::BadParams(format!(
                    "the brush would reach {cost} samples in all, more than {MAX_WORK}: give fewer points or a smaller radius"
                )));
            }
            let changed = apply(&mut held.map, terrain.size, terrain.height, &brush, points);
            held.dirty |= changed > 0;
            Ok(changed)
        })??;
        Ok(json!({ "changed": changed }))
    }

    pub(crate) fn sculpt(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: SculptParams = parse(params)?;
        let world = super::points(&p.points)?;
        let (local, radius) = local(&session.scene, p.id, &world, p.radius)?;
        let flat: Vec<[f32; 2]> = local.iter().map(|q| [q[0], q[2]]).collect();
        let tool = match p.tool.as_str() {
            "raise" => Tool::Raise,
            "lower" => Tool::Lower,
            "smooth" => Tool::Smooth,
            "flatten" => {
                let target = match p.height {
                    Some(y) if y.is_finite() => {
                        let (_, inverse) = placement(&session.scene, p.id);
                        inverse.transform_point3(DVec3::new(world[0][0], y, world[0][2])).y as f32
                    }
                    Some(_) => return Err(CommandError::BadParams("height must be a finite number".to_owned())),
                    None => ground_height(session, p.id, flat[0])?,
                };
                Tool::Flatten(target)
            }
            other => return Err(CommandError::BadParams(format!("unknown tool \"{other}\": raise, lower, smooth or flatten"))),
        };
        // A raise or lower in world units, through the object's scale along Y.
        let strength = match tool {
            Tool::Raise | Tool::Lower => {
                let (world_matrix, _) = placement(&session.scene, p.id);
                (f64::from(p.strength) / world_matrix.y_axis.truncate().length().max(1e-9)) as f32
            }
            _ => p.strength,
        };
        brush_on(session, p.id, tool, &flat, radius, strength, p.falloff)
    }

    /// The terrain's height (its own space) under the point (`x`, `z`) of its own space.
    fn ground_height(session: &Session, id: StableId, at: [f32; 2]) -> Result<f32, CommandError> {
        let terrain = terrain_of(session, id)?;
        if terrain.heights.is_empty() {
            return Ok(0.0);
        }
        let path = map_path(session, &terrain, Access::Read)?;
        with_map(session, &path, |held| Ground::new(&held.map, &terrain).height_at(at[0], at[1]))
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct PaintParams {
        id: StableId,
        layer: Value,
        points: Vec<Vec<f64>>,
        radius: f32,
        strength: f32,
        #[serde(default = "half")]
        falloff: f32,
    }

    /// A layer by its index or its name among `names`.
    fn layer_of(value: &Value, names: &[&str]) -> Result<usize, CommandError> {
        let found = match value {
            Value::Number(n) => n.as_u64().map(|n| n as usize).filter(|n| *n < names.len()),
            Value::String(name) => names.iter().position(|n| n == name),
            _ => None,
        };
        found.ok_or_else(|| CommandError::BadParams(format!("layer must be one of {} by index or name", names.join(", "))))
    }

    pub(crate) fn paint(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: PaintParams = parse(params)?;
        let terrain = terrain_of(session, p.id)?;
        let names: Vec<&str> = terrain.layers.iter().map(|l| l.name.as_str()).collect();
        let layer = layer_of(&p.layer, &names)?;
        let world = super::points(&p.points)?;
        let (local, radius) = local(&session.scene, p.id, &world, p.radius)?;
        let flat: Vec<[f32; 2]> = local.iter().map(|q| [q[0], q[2]]).collect();
        brush_on(session, p.id, Tool::Paint(layer), &flat, radius, p.strength, p.falloff)
    }

    pub(crate) fn get(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: IdParams = parse(params)?;
        let terrain = terrain_of(session, p.id)?;
        let layers: Vec<&str> = terrain.layers.iter().map(|l| l.name.as_str()).collect();
        if terrain.heights.is_empty() {
            return Ok(
                json!({ "heights": "", "resolution": Value::Null, "size": terrain.size, "height": terrain.height, "layers": layers, "modified": false }),
            );
        }
        let path = map_path(session, &terrain, Access::Read)?;
        let (world, _) = placement(&session.scene, p.id);
        let lift = |h: f32| world.transform_point3(DVec3::new(0.0, f64::from(h * terrain.height), 0.0)).y;
        with_map(session, &path, |held| {
            let (lo, hi) = held.map.heights().iter().fold((f32::MAX, f32::MIN), |(a, b), h| (a.min(*h), b.max(*h)));
            json!({
                "heights": terrain.heights,
                "resolution": held.map.resolution(),
                "size": terrain.size,
                "height": terrain.height,
                "layers": layers,
                "modified": held.dirty,
                "lowest": lift(lo),
                "highest": lift(hi),
            })
        })
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct SampleParams {
        id: StableId,
        points: Vec<Vec<f64>>,
    }

    pub(crate) fn sample(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: SampleParams = parse(params)?;
        let terrain = terrain_of(session, p.id)?;
        let world_points = super::points(&p.points)?;
        let (world, inverse) = placement(&session.scene, p.id);
        let flat_map = HeightMap::flat_default();
        let read = |map: &HeightMap| -> Vec<Value> {
            let ground = Ground::new(map, &terrain);
            world_points
                .iter()
                .map(|q| {
                    let at = inverse.transform_point3(DVec3::from(*q));
                    let (x, z) = (at.x as f32, at.z as f32);
                    if !ground.covers(x, z) {
                        return json!({ "y": Value::Null, "weights": {} });
                    }
                    let y = world.transform_point3(DVec3::new(at.x, f64::from(ground.height_at(x, z)), at.z)).y;
                    let w = ground.weights_at(x, z);
                    let weights: serde_json::Map<String, Value> = terrain.layers.iter().enumerate().map(|(i, l)| (l.name.clone(), json!(w[i]))).collect();
                    json!({ "y": y, "weights": weights })
                })
                .collect()
        };
        let samples = if terrain.heights.is_empty() {
            read(&flat_map)
        } else {
            let path = map_path(session, &terrain, Access::Read)?;
            with_map(session, &path, |held| read(&held.map))?
        };
        Ok(json!({ "samples": samples }))
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct ScatterPaintParams {
        id: StableId,
        layer: Value,
        points: Vec<Vec<f64>>,
        radius: f32,
        #[serde(default = "five")]
        count: usize,
        #[serde(default)]
        erase: bool,
    }

    fn five() -> usize {
        5
    }

    pub(crate) fn scatter_paint(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: ScatterPaintParams = parse(params)?;
        let mut scatter =
            session.scene.get::<Scatter>(p.id).cloned().ok_or_else(|| CommandError::Said(crate::msg!("object {id} has no Scatter", id = p.id)))?;
        if !(p.radius.is_finite() && p.radius > 0.0 && p.radius <= 100_000.0) {
            return Err(CommandError::BadParams("radius must be more than 0 and at most 100000".to_owned()));
        }
        if p.count > 1000 {
            return Err(CommandError::BadParams("count is at most 1000 a point".to_owned()));
        }
        let names: Vec<&str> = scatter.layers.iter().map(|l| l.name.as_str()).collect();
        let layer = if p.erase && p.layer.is_null() { None } else { Some(layer_of(&p.layer, &names)?) };
        let world = super::points(&p.points)?;
        let (local, radius) = local(&session.scene, p.id, &world, p.radius)?;
        let result = if p.erase {
            json!({ "erased": placing::erase(&mut scatter, layer, &local, radius) })
        } else {
            let layer = layer.unwrap_or(0);
            let seed = placing::mix(&[local.len() as u64, scatter.painted.len() as u64, u64::from(local[0][0].to_bits()), u64::from(local[0][2].to_bits())]);
            let terrain = session.scene.get::<Terrain>(p.id).cloned();
            let placed = match terrain {
                Some(terrain) if !terrain.heights.is_empty() => {
                    let path = map_path(session, &terrain, Access::Read)?;
                    with_map(session, &path, |held| {
                        let surface = Surface::Terrain(Ground::new(&held.map, &terrain), &terrain);
                        placing::paint(&mut scatter, Some(&surface), layer, &local, radius, p.count, seed)
                    })?
                }
                Some(terrain) => {
                    let flat = HeightMap::flat_default();
                    let surface = Surface::Terrain(Ground::new(&flat, &terrain), &terrain);
                    placing::paint(&mut scatter, Some(&surface), layer, &local, radius, p.count, seed)
                }
                None => placing::paint(&mut scatter, None, layer, &local, radius, p.count, seed),
            };
            json!({ "placed": placed })
        };
        session.scene.set(p.id, scatter).map_err(CommandError::from)?;
        Ok(result)
    }

    pub(crate) fn scatter_get(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: IdParams = parse(params)?;
        let scatter = session.scene.get::<Scatter>(p.id).cloned().ok_or_else(|| CommandError::Said(crate::msg!("object {id} has no Scatter", id = p.id)))?;
        let terrain = session.scene.get::<Terrain>(p.id).cloned();
        let placed = match &terrain {
            Some(terrain) if !terrain.heights.is_empty() => {
                let path = map_path(session, terrain, Access::Read)?;
                with_map(session, &path, |held| placing::scattered(&scatter, &Surface::Terrain(Ground::new(&held.map, terrain), terrain)))?
            }
            Some(terrain) => placing::scattered(&scatter, &Surface::Terrain(Ground::new(&HeightMap::flat_default(), terrain), terrain)),
            None => placing::scattered(&scatter, &Surface::Flat(scatter.area)),
        };
        let layers: Vec<Value> = scatter
            .layers
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let scattered = placed.iter().filter(|q| q.layer == i).count();
                let painted = scatter.painted.iter().filter(|q| q[0] as usize == i).count();
                json!({ "name": l.name, "scattered": scattered, "painted": painted })
            })
            .collect();
        Ok(json!({ "layers": layers }))
    }

    /// Adds what object `id`'s Terrain and Scatter draw to a frame (see
    /// [`bayleaf_render::AssetSource::module_items`]). Maps that do not read draw flat.
    pub(crate) fn draw(session: &Session, scene: &Scene, id: StableId, out: &mut Out) {
        if !crate::modules::is_on(session, "terrain") {
            return;
        }
        let terrain = scene.get::<Terrain>(id);
        let scatter = scene.get::<Scatter>(id);
        let path = terrain.filter(|t| !t.heights.is_empty()).and_then(|t| map_path(session, t, Access::Read).ok());
        if let Some(path) = &path {
            // Read now if not held yet; a map that does not read is remembered as such.
            let _ = with_map(session, path, |_| ());
        }
        let maps = lock(&session.terrain.maps);
        let held = path.as_ref().and_then(|p| maps.get(p)).and_then(|h| h.as_ref().ok());
        let map = held.map(|h| MapRef { map: &h.map, generation: h.generation });
        let mut cache = lock(&session.terrain.draw);
        if let Some(terrain) = terrain {
            cache.terrain_items(id, terrain, map, out);
        }
        if let Some(scatter) = scatter {
            cache.scatter_items(id, scatter, terrain.map(|t| (t, map)), out);
        }
    }

    /// Runs `f` on object `id`'s ground: its Terrain (flat without a map) or a Scatter's area.
    fn on_surface<R>(session: &Session, id: StableId, f: impl FnOnce(&Surface) -> R) -> Option<R> {
        match session.scene.get::<Terrain>(id) {
            Some(terrain) if !terrain.heights.is_empty() => {
                let path = map_path(session, terrain, Access::Read).ok()?;
                with_map(session, &path, |held| f(&Surface::Terrain(Ground::new(&held.map, terrain), terrain))).ok()
            }
            Some(terrain) => {
                let flat = HeightMap::flat_default();
                Some(f(&Surface::Terrain(Ground::new(&flat, terrain), terrain)))
            }
            None => session.scene.get::<Scatter>(id).map(|scatter| f(&Surface::Flat(scatter.area))),
        }
    }

    pub(crate) fn ground_hit(session: &Session, id: StableId, origin: [f64; 3], direction: [f64; 3]) -> Option<[f64; 3]> {
        if !crate::modules::is_on(session, "terrain") {
            return None;
        }
        let (world, inverse) = placement(&session.scene, id);
        let o = inverse.transform_point3(DVec3::from(origin));
        let d = inverse.transform_vector3(DVec3::from(direction)).normalize_or_zero();
        if !(o.is_finite() && d.length_squared() > 0.5) {
            return None;
        }
        let local = on_surface(session, id, |surface| match surface {
            Surface::Terrain(ground, _) => ground.raycast(o.as_vec3().to_array(), d.as_vec3().to_array(), 1e6).map(|p| DVec3::from(p.map(f64::from))),
            Surface::Flat(_) => {
                let along = -o.y / d.y;
                let p = o + d * along;
                (d.y.abs() > 1e-9 && along > 0.0 && surface.at(p.x as f32, p.z as f32).is_some()).then_some(p)
            }
        })??;
        Some(world.transform_point3(local).to_array())
    }

    pub(crate) fn ground_under(session: &Session, id: StableId, at: [f64; 3]) -> Option<[f64; 3]> {
        if !crate::modules::is_on(session, "terrain") {
            return None;
        }
        let (world, inverse) = placement(&session.scene, id);
        let p = inverse.transform_point3(DVec3::from(at));
        let y = on_surface(session, id, |surface| surface.at(p.x as f32, p.z as f32).map(|(y, _)| y))??;
        Some(world.transform_point3(DVec3::new(p.x, f64::from(y), p.z)).to_array())
    }

    /// The height fields physics gives the scene's Terrains that collide: for each, its samples'
    /// heights in world units (rows along Z of samples along X), the samples along a side, and
    /// its size. A map that does not read is left out.
    #[cfg(any(feature = "physics", feature = "physics2d"))]
    pub(crate) fn heightfields_of(session: &Session) -> Vec<(StableId, Vec<f32>, u32, [f32; 3])> {
        let mut out = Vec::new();
        for (id, _) in session.scene.world_matrices() {
            let Some(terrain) = session.scene.get::<Terrain>(id).filter(|t| t.collision) else { continue };
            let size = [terrain.size[0], terrain.height, terrain.size[1]];
            if terrain.heights.is_empty() {
                out.push((id, vec![0.0; 4], 2, size));
                continue;
            }
            let Ok(path) = map_path(session, terrain, Access::Read) else { continue };
            if let Ok(field) = with_map(session, &path, |held| (held.map.heights().to_vec(), held.map.resolution())) {
                out.push((id, field.0, field.1, size));
            }
        }
        out
    }
}

#[cfg(not(feature = "terrain"))]
mod imp {
    use serde_json::Value;

    use crate::{CommandError, Session};

    /// Without the module the session holds no maps.
    #[derive(Default)]
    pub(crate) struct Terrains;

    impl Terrains {
        pub(crate) fn clear(&self) {}
    }

    fn none() -> CommandError {
        CommandError::Said(crate::msg!("this build has no terrain module"))
    }

    pub(crate) fn save_all(_: &mut Session) -> Result<usize, CommandError> {
        Ok(0)
    }

    /// Without the module no prefab edit changes a map.
    #[derive(Default)]
    pub(crate) struct Kept {}

    pub(crate) fn discard_kept(_: &mut Session, _: Kept) {}

    pub(crate) fn save_kept(_: &mut Session) -> Result<usize, CommandError> {
        Ok(0)
    }

    pub(crate) fn ground_hit(_: &Session, _: bayleaf_core::StableId, _: [f64; 3], _: [f64; 3]) -> Option<[f64; 3]> {
        None
    }

    pub(crate) fn ground_under(_: &Session, _: bayleaf_core::StableId, _: [f64; 3]) -> Option<[f64; 3]> {
        None
    }

    macro_rules! refuse {
        ($($name:ident),*) => {$(
            pub(crate) fn $name(_: &mut Session, _: &Value) -> Result<Value, CommandError> {
                Err(none())
            }
        )*};
    }
    refuse!(create, sculpt, paint, get, sample, scatter_paint, scatter_get);
}

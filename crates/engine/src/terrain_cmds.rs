//! Terrain and Scattering (`docs/roadmap.md`, M15): the Terrain module's commands, which the
//! Scene view's brushes use too, the height maps the session holds while they are sculpted, and
//! what the views draw of them. Everything here needs the `terrain` feature; without it the
//! commands refuse and Terrains and Scatters draw nothing.
//!
//! A height map is read when first drawn or edited and kept here; brushes change this copy, each
//! stroke one undo step (the map's bytes before it), and saving the scene writes the changed maps
//! to their files.
//!
//! Each map held also keeps what its file held when read or written (`docs/automation.md`, "Files
//! changed on disk"): one another program changed is read again when it has no unsaved changes
//! here ([`reload_map`]), its sculpting kept otherwise ([`keep_map`]), and saving refuses to write
//! over it unless forced ([`refuse_changed`]).

#[cfg(feature = "terrain")]
use serde_json::Value;

use crate::{CommandError, CommandSpec, Mutates, Prompt, Session};

/// Most stroke points one command takes.
pub const MAX_POINTS: usize = 4096;

/// The Terrain module's commands.
pub const IDS: &[&str] =
    &["terrain.create", "terrain.sculpt", "terrain.paint", "terrain.import", "terrain.get", "terrain.sample", "scatter.paint", "scatter.get"];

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
            "{id, tool: \"raise\"|\"lower\"|\"smooth\"|\"flatten\"|\"cutHole\"|\"fillHole\", points: [[x, z]] or [[x, y, z]], radius, strength, falloff?: 0 to 1 (0.5 unless given), height?}: applies the brush at each point in turn (world coordinates, at most 4096 points), one undo step for them all. Raise and lower move the middle of the brush by strength world units a point; smooth and flatten pull toward the neighbours' average or toward height (world Y; the ground at the first point unless given) by strength, 0 to 1. cutHole cuts the ground away where the brush reaches at least half way (a hole is not drawn, collided with or scattered on) and fillHole puts it back; strength 0 to 1, unused. Falloff is how much of the radius fades. Returns {changed} (samples changed)",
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
            "terrain.import",
            "Import Terrain Heights",
            "{id, path}: sets the Terrain's heights from a PNG picture (relative to the project folder), its brightness the height: black at the bottom, white at the top (the Terrain's height). Grey pictures of 8 or 16 bits a sample, or a colour picture's red; the picture's top edge is the terrain's far edge (least Z) and its left edge its least X, stretched to the map's samples. The map keeps its resolution, painted layers and holes; one undo step. Returns {resolution, picture: [width, height]}",
            Mutates::Terrain,
            imp::import,
        ),
        spec(
            "terrain.split",
            "Split Terrain into Tiles",
            "{id, tiles: 2 to 16}: cuts the object's Terrain into tiles by tiles along each side, each a Terrain of its own with its own height map (next to the map, named after it with -tile-x-z; none of them may be there yet), placed where its part of the ground was, side by side under the same parent; the object keeps everything but its Terrain. Neighbours share their edge samples, and a brush on one also changes the tiles beside it it reaches, keeping the edges they share the same. The map's samples less one must divide by tiles into tiles of at least 2 samples. To stream the tiles in and out, split the scene with stream.split at the tiles' size. One undo step (the map files stay). Returns {tiles: [{id, heights}]}",
            Mutates::Scene,
            imp::split,
        ),
        spec(
            "terrain.get",
            "Read Terrain",
            "{id}: the object's Terrain and its height map: {heights, resolution, size, height, layers: [names], modified, lowest, highest, holes} (lowest and highest in world Y; holes the samples cut out)",
            Mutates::No,
            imp::get,
        ),
        spec(
            "terrain.sample",
            "Read Terrain Heights",
            "{id, points: [[x, z]]}: the ground under each point (world X and Z), at most 4096: {samples: [{y, weights, hole}]}, y the world height (null past the terrain's edge or over a hole), weights each layer's share there by name, and hole whether the ground is cut away there",
            Mutates::No,
            imp::sample,
        ),
        spec(
            "scatter.paint",
            "Paint Scatter",
            "{id, layer: n | name, points: [[x, y, z]], radius, count?: n, erase?: bool, onto?: \"ground\"|\"surfaces\"}: places count (5 unless given, at most 1000) of the Scatter's layer at random within radius of each point (world coordinates). Onto the ground (unless given): on the object's Terrain when it has one, else at the point's height. Onto surfaces: each dropped along the object's down axis onto whatever is under it within radius above and below the point, a Terrain or any object's Mesh (its model's triangles), and left out where nothing is. With erase, takes away that layer's painted ones within radius instead (layer null: every layer's). Returns {placed} or {erased}",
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

/// The full paths of the height maps a terrain command's `params` change (checked for writing):
/// the one of the Terrain they name first, then those of the tiles beside it a brush reaches.
#[cfg(feature = "terrain")]
pub(crate) fn targets(session: &Session, params: &Value) -> Result<Vec<std::path::PathBuf>, CommandError> {
    imp::targets(session, params)
}

/// The undo step a terrain command on the maps at `paths` (from [`targets`]) makes: their bytes
/// before it.
#[cfg(feature = "terrain")]
pub(crate) fn snapshot(session: &mut Session, paths: Vec<std::path::PathBuf>) -> Result<crate::Snapshot, CommandError> {
    imp::snapshot(session, paths)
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

/// The held maps whose files another program changed since they were read or written: each by its
/// full path, whether it has unsaved changes here, and the file's version.
pub(crate) fn changed_maps(session: &Session) -> Vec<(std::path::PathBuf, bool, u64)> {
    imp::changed_maps(session)
}

/// Refuses saving while a map with unsaved changes (all of them, or those `only` names) changed on
/// disk since it was read or written.
pub(crate) fn refuse_changed(session: &Session, only: Option<&[std::path::PathBuf]>) -> Result<(), CommandError> {
    imp::refuse_changed(session, only)
}

/// Lets go of the held map at `path`, so it is read again from its file when next needed, and
/// drops the undo steps of its sculpting: they were made on the old copy.
pub(crate) fn reload_map(session: &mut Session, path: &std::path::Path) -> Result<(), CommandError> {
    imp::reload_map(session, path)
}

/// Keeps the held map at `path` as it is although its file changed: the file as it is now counts
/// as seen, and the next save writes over it.
pub(crate) fn keep_map(session: &mut Session, path: &std::path::Path) -> Result<(), CommandError> {
    imp::keep_map(session, path)
}

/// The paths of the maps the open prefab edit changed: what prefab.save writes.
pub(crate) fn kept_paths(session: &Session) -> Vec<std::path::PathBuf> {
    imp::kept_paths(session)
}

/// The full paths of the maps the session holds.
pub(crate) fn held_paths(session: &Session) -> Vec<std::path::PathBuf> {
    imp::held_paths(session)
}

/// Whether the map held at `path` has unsaved changes; `None` when none is held there.
pub(crate) fn map_dirty(session: &Session, path: &std::path::Path) -> Option<bool> {
    imp::map_dirty(session, path)
}

pub(crate) use imp::Terrains;

/// Where a ray from `origin` along `direction` (world space) first meets a surface of the scene: a
/// Terrain (through its holes) or an object's Mesh, by its model's triangles; for the Scene view's
/// Paint Scatter onto any surface. `None` if it misses or the build has no terrain module.
pub fn surface_hit(session: &Session, origin: [f64; 3], direction: [f64; 3]) -> Option<[f64; 3]> {
    imp::surface_hit(session, origin, direction)
}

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
pub(crate) use imp::{heightfields_among, scatter_colliders_among};
#[cfg(all(feature = "terrain", any(feature = "physics", feature = "physics2d", feature = "navigation")))]
pub(crate) use imp::{heightfields_of, scatter_colliders_of};

#[cfg(feature = "terrain")]
mod imp {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex, MutexGuard};

    use bayleaf_render::assets::collision::ColliderMesh;

    use bayleaf_core::StableId;
    use bayleaf_core::files::{OnDisk, Since};
    use bayleaf_core::math::{DMat4, DVec3};
    use bayleaf_scene::Scene;
    use bayleaf_scene::components::Transform;
    use bayleaf_scene::terrain::{EXTENSION, Scatter, Terrain};
    use bayleaf_terrain::brush::{Brush, Tool};
    use bayleaf_terrain::draw::{DrawCache, MapRef, Out};
    use bayleaf_terrain::scatter::{self as placing, Surface};
    use bayleaf_terrain::tiles::Placed;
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
        /// What its file held when it was read or written; `None` for one never on disk.
        disk: Option<OnDisk>,
    }

    /// The height maps the session holds, by their full path, and what the views drew of them.
    #[derive(Default)]
    pub(crate) struct Terrains {
        maps: Mutex<HashMap<PathBuf, Result<Held, String>>>,
        next_generation: Mutex<u64>,
        draw: Mutex<DrawCache>,
        /// Models' triangles for painting onto surfaces, by their full path and when the file
        /// last changed; `None` for one that cannot be read.
        surfaces: Mutex<HashMap<PathBuf, ReadTriangles>>,
    }

    /// A model's triangles as last read, with when its file changed; `None` for one that cannot
    /// be read.
    type ReadTriangles = (Option<std::time::SystemTime>, Option<Arc<ColliderMesh>>);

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
            lock(&self.surfaces).clear();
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

    /// Reads the map at `path`, with what its file held.
    fn read_map(path: &Path) -> Result<(HeightMap, OnDisk), String> {
        let len = bayleaf_core::files::len(path).map_err(|e| e.to_string())?;
        if len > bayleaf_terrain::MAX_FILE_BYTES {
            return Err(format!("the file is too large for a height map ({len} bytes, at most {})", bayleaf_terrain::MAX_FILE_BYTES));
        }
        let (bytes, disk) = OnDisk::read(path).map_err(|e| e.to_string())?;
        Ok((HeightMap::from_bytes(&bytes)?, disk))
    }

    /// Writes `map` to `path`; what the file holds now.
    fn write_map(map: &HeightMap, path: &Path) -> Result<OnDisk, String> {
        let bytes = map.to_bytes();
        bayleaf_core::files::write(path, &bytes).map_err(|e| e.to_string())?;
        Ok(OnDisk::written(path, &bytes))
    }

    /// What the file of the map held at `path` held when it was read or written.
    fn disk_of(session: &Session, path: &Path) -> Option<OnDisk> {
        lock(&session.terrain.maps).get(path).and_then(|held| held.as_ref().ok()).and_then(|held| held.disk)
    }

    /// Runs `f` on the map at `path`, read first if the session does not hold it yet.
    fn with_map<R>(session: &Session, path: &Path, f: impl FnOnce(&mut Held) -> R) -> Result<R, CommandError> {
        let mut maps = lock(&session.terrain.maps);
        let entry = maps.entry(path.to_path_buf()).or_insert_with(|| {
            read_map(path)
                .map(|(map, disk)| Held { map, generation: session.terrain.generation(), dirty: false, disk: Some(disk) })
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

    pub(crate) fn targets(session: &Session, params: &Value) -> Result<Vec<PathBuf>, CommandError> {
        let id = params.get("id").cloned().map(serde_json::from_value::<StableId>).transpose().map_err(|e| CommandError::BadParams(e.to_string()))?;
        let id = id.ok_or_else(|| CommandError::BadParams("give the id of the object with the Terrain".to_owned()))?;
        let terrain = terrain_of(session, id)?;
        if terrain.heights.is_empty() {
            return Err(no_file(id));
        }
        let mut paths = vec![map_path(session, &terrain, Access::Write)?];
        // A brush's points and radius: the tiles beside it that it reaches change too. Points the
        // command will refuse reach none.
        let points = params.get("points").cloned().and_then(|p| serde_json::from_value::<Vec<Vec<f64>>>(p).ok());
        let radius = params.get("radius").and_then(Value::as_f64).filter(|r| r.is_finite() && *r > 0.0);
        if let (Some(points), Some(radius)) = (points, radius)
            && let Ok(world) = super::points(&points)
            && let Ok((local, radius)) = local(&session.scene, id, &world, radius as f32)
        {
            let flat: Vec<[f32; 2]> = local.iter().map(|q| [q[0], q[2]]).collect();
            for (other, _) in beside(&session.scene, id, &flat, radius) {
                if let Some(tile) = session.scene.get::<Terrain>(other)
                    && let Ok(path) = map_path(session, tile, Access::Write)
                    && !paths.contains(&path)
                {
                    paths.push(path);
                }
            }
        }
        Ok(paths)
    }

    pub(crate) fn snapshot(session: &mut Session, paths: Vec<PathBuf>) -> Result<Snapshot, CommandError> {
        let mut maps = Vec::with_capacity(paths.len());
        for path in paths {
            let bytes = with_map(session, &path, |held| held.map.to_bytes())?;
            maps.push((path, bytes));
        }
        Ok(Snapshot::Terrain(maps))
    }

    /// The tiles beside Terrain `id` that a brush at `points` (its own X and Z) with `radius` (its
    /// units) reaches: other Terrains with a height map, under the same parent, turned and scaled
    /// as it is, at its level and of its height, whose ground comes within the radius of a point.
    /// Each with where its middle is in `id`'s space.
    fn beside(scene: &Scene, id: StableId, points: &[[f32; 2]], radius: f32) -> Vec<(StableId, [f32; 2])> {
        let (Some(own), Some(terrain)) = (scene.get::<Transform>(id).cloned().or(Some(Transform::default())), scene.get::<Terrain>(id)) else {
            return Vec::new();
        };
        let inverse = own.matrix().inverse();
        if !inverse.is_finite() {
            return Vec::new();
        }
        let mut found = Vec::new();
        for &other in scene.children(scene.parent(id)) {
            let Some(tile) = scene.get::<Terrain>(other).filter(|t| other != id && !t.heights.is_empty() && t.heights != terrain.heights) else { continue };
            let placed = scene.get::<Transform>(other).cloned().unwrap_or_default();
            if placed.rotation != own.rotation || placed.scale != own.scale || tile.height != terrain.height {
                continue;
            }
            let middle = inverse.transform_point3(DVec3::from(placed.position));
            if middle.y.abs() > 1e-4 {
                continue;
            }
            let middle = [middle.x as f32, middle.z as f32];
            let reaches = |p: &[f32; 2]| (p[0] - middle[0]).abs() <= tile.size[0] * 0.5 + radius && (p[1] - middle[1]).abs() <= tile.size[1] * 0.5 + radius;
            if points.iter().any(reaches) {
                found.push((other, middle));
            }
        }
        found
    }

    /// Makes the shared edges of the maps at `a` and `b` agree (see `bayleaf_terrain::tiles::stitch`).
    fn stitch_maps(session: &Session, (a, at_a): (&Path, Placed), (b, at_b): (&Path, Placed)) -> Result<(), CommandError> {
        if a == b {
            return Ok(());
        }
        with_map(session, a, |_| ())?;
        with_map(session, b, |_| ())?;
        let mut maps = lock(&session.terrain.maps);
        let Some(Ok(mut first)) = maps.remove(a) else { return Ok(()) };
        if let Some(Ok(second)) = maps.get_mut(b) {
            let (before_a, before_b) = (first.map.edits(), second.map.edits());
            bayleaf_terrain::tiles::stitch(&mut first.map, at_a, &mut second.map, at_b);
            first.dirty |= first.map.edits() != before_a;
            second.dirty |= second.map.edits() != before_b;
        }
        maps.insert(a.to_path_buf(), Ok(first));
        Ok(())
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
                    let (generation, disk) = (session.terrain.generation(), disk_of(session, &path));
                    lock(&session.terrain.maps).insert(path, Ok(Held { map, generation, dirty: true, disk }));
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
        let (generation, disk) = (session.terrain.generation(), disk_of(session, path));
        lock(&session.terrain.maps).insert(path.to_path_buf(), Ok(Held { map, generation, dirty: true, disk }));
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
                let disk = write_map(&held.map, &path).map_err(|e| CommandError::Failed(format!("{}: {e}", path.display())))?;
                held.dirty = false;
                held.disk = Some(disk);
                Ok::<(), CommandError>(())
            })??;
        }
        Ok(dirty.len())
    }

    pub(crate) fn changed_maps(session: &Session) -> Vec<(PathBuf, bool, u64)> {
        let mut maps = lock(&session.terrain.maps);
        let mut out: Vec<(PathBuf, bool, u64)> = maps
            .iter_mut()
            .filter_map(|(path, held)| {
                let held = held.as_mut().ok()?;
                match held.disk.as_mut()?.check(path) {
                    Since::Changed(version) => Some((path.clone(), held.dirty, version)),
                    _ => None,
                }
            })
            .collect();
        out.sort();
        out
    }

    pub(crate) fn refuse_changed(session: &Session, only: Option<&[PathBuf]>) -> Result<(), CommandError> {
        let changed = changed_maps(session);
        match changed.iter().find(|(path, dirty, _)| *dirty && only.is_none_or(|only| only.contains(path))) {
            Some((path, _, _)) => Err(CommandError::ChangedOnDisk(crate::msg!(
                "the height map {file} changed on disk since it was read or last saved: another program wrote it. Read it again (edit.reloadFromDisk with kind terrain), or save with force to write over it",
                file = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
            ))),
            None => Ok(()),
        }
    }

    pub(crate) fn reload_map(session: &mut Session, path: &Path) -> Result<(), CommandError> {
        if lock(&session.terrain.maps).remove(path).is_none() {
            return Err(CommandError::BadParams(format!("no height map {} is held", path.display())));
        }
        session.forget(|s| matches!(s, Snapshot::Terrain(maps) if maps.iter().any(|(p, _)| p == path)));
        // What a prefab edit would put back on discarding is the file as it is now.
        for edit in &mut session.prefab_edits {
            edit.terrain.0.remove(path);
        }
        // Read again at once, so a map that does not read says so now.
        with_map(session, path, |_| ())
    }

    pub(crate) fn keep_map(session: &mut Session, path: &Path) -> Result<(), CommandError> {
        let (_, disk) = OnDisk::read(path).map_err(|e| CommandError::Said(crate::msg!("cannot read {path}: {e}", path = path.display(), e = e)))?;
        let mut maps = lock(&session.terrain.maps);
        let Some(Ok(held)) = maps.get_mut(path) else { return Err(CommandError::BadParams(format!("no height map {} is held", path.display()))) };
        held.disk = Some(disk);
        // It differs from its file now: the next save writes it.
        held.dirty = true;
        drop(maps);
        session.dirty = true;
        Ok(())
    }

    pub(crate) fn kept_paths(session: &Session) -> Vec<PathBuf> {
        session.prefab_edits.last().map(|edit| edit.terrain.0.keys().cloned().collect()).unwrap_or_default()
    }

    pub(crate) fn held_paths(session: &Session) -> Vec<PathBuf> {
        lock(&session.terrain.maps).keys().cloned().collect()
    }

    pub(crate) fn map_dirty(session: &Session, path: &Path) -> Option<bool> {
        lock(&session.terrain.maps).get(path).and_then(|held| held.as_ref().ok()).map(|held| held.dirty)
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
        let disk = write_map(&map, &full).map_err(|e| CommandError::Failed(format!("{relative}: {e}")))?;
        let resolution = map.resolution();
        let generation = session.terrain.generation();
        lock(&session.terrain.maps).insert(full, Ok(Held { map, generation, dirty: false, disk: Some(disk) }));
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

    /// Object `id`'s Terrain and its map's path, once the brush is known not to reach too many of
    /// its samples at `points`.
    fn brush_ready(session: &Session, id: StableId, brush: &Brush, points: &[[f32; 2]]) -> Result<(Terrain, PathBuf), CommandError> {
        use bayleaf_terrain::brush::{MAX_WORK, work};
        let terrain = terrain_of(session, id)?;
        if terrain.heights.is_empty() {
            return Err(no_file(id));
        }
        let path = map_path(session, &terrain, Access::Write)?;
        let cost = with_map(session, &path, |held| work(&held.map, terrain.size, brush, points))?;
        if cost > MAX_WORK {
            return Err(CommandError::BadParams(format!(
                "the brush would reach {cost} samples in all, more than {MAX_WORK}: give fewer points or a smaller radius"
            )));
        }
        Ok((terrain, path))
    }

    /// The brush on object `id`'s Terrain at `points` (its own X and Z), and on the tiles beside it
    /// the brush reaches (see [`beside`]), whose shared edges are then made to agree so no seam
    /// opens. Every map is checked before any changes.
    fn brush_tiles(
        session: &mut Session,
        id: StableId,
        tool: Tool,
        points: &[[f32; 2]],
        radius: f32,
        strength: f32,
        falloff: f32,
    ) -> Result<Value, CommandError> {
        use bayleaf_terrain::brush::apply;
        let brush = Brush { tool, radius, strength, falloff };
        brush.check().map_err(CommandError::BadParams)?;
        let mut ready = vec![(brush_ready(session, id, &brush, points)?, points.to_vec(), [0.0, 0.0])];
        for (other, middle) in beside(&session.scene, id, points, radius) {
            let moved: Vec<[f32; 2]> = points.iter().map(|p| [p[0] - middle[0], p[1] - middle[1]]).collect();
            ready.push((brush_ready(session, other, &brush, &moved)?, moved, middle));
        }
        let mut changed = 0;
        for ((terrain, path), moved, _) in &ready {
            keep_for_prefab(session, path);
            changed += with_map(session, path, |held| {
                let changed = apply(&mut held.map, terrain.size, terrain.height, &brush, moved);
                held.dirty |= changed > 0;
                changed
            })?;
        }
        for (i, ((a, path_a), _, middle_a)) in ready.iter().enumerate() {
            for ((b, path_b), _, middle_b) in &ready[i + 1..] {
                let (at_a, at_b) = (Placed { middle: *middle_a, size: a.size }, Placed { middle: *middle_b, size: b.size });
                stitch_maps(session, (path_a, at_a), (path_b, at_b))?;
            }
        }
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
            "cutHole" => Tool::Hole(true),
            "fillHole" => Tool::Hole(false),
            other => return Err(CommandError::BadParams(format!("unknown tool \"{other}\": raise, lower, smooth, flatten, cutHole or fillHole"))),
        };
        // A raise or lower in world units, through the object's scale along Y.
        let strength = match tool {
            Tool::Raise | Tool::Lower => {
                let (world_matrix, _) = placement(&session.scene, p.id);
                (f64::from(p.strength) / world_matrix.y_axis.truncate().length().max(1e-9)) as f32
            }
            _ => p.strength,
        };
        brush_tiles(session, p.id, tool, &flat, radius, strength, p.falloff)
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
        brush_tiles(session, p.id, Tool::Paint(layer), &flat, radius, p.strength, p.falloff)
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct ImportParams {
        id: StableId,
        path: String,
    }

    /// Largest picture file `terrain.import` reads.
    const MAX_PICTURE_BYTES: u64 = 256 << 20;

    pub(crate) fn import(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: ImportParams = parse(params)?;
        let terrain = terrain_of(session, p.id)?;
        if terrain.heights.is_empty() {
            return Err(no_file(p.id));
        }
        if !p.path.to_ascii_lowercase().ends_with(".png") {
            return Err(CommandError::BadParams("give a .png picture".to_owned()));
        }
        let picture_path = session.allowed(&session.script_dir().join(&p.path), Access::Read)?;
        let len = bayleaf_core::files::len(&picture_path).map_err(|e| CommandError::Failed(format!("{}: {e}", p.path)))?;
        if len > MAX_PICTURE_BYTES {
            return Err(CommandError::Failed(format!("{}: the picture is too large ({len} bytes, at most {MAX_PICTURE_BYTES})", p.path)));
        }
        let bytes = bayleaf_core::files::read(&picture_path).map_err(|e| CommandError::Failed(format!("{}: {e}", p.path)))?;
        let picture = bayleaf_terrain::import::decode_png(&bytes).map_err(|e| CommandError::Failed(format!("{}: {e}", p.path)))?;
        let path = map_path(session, &terrain, Access::Write)?;
        keep_for_prefab(session, &path);
        let resolution = with_map(session, &path, |held| {
            bayleaf_terrain::import::apply(&mut held.map, &picture).map_err(CommandError::Failed)?;
            held.dirty = true;
            Ok::<_, CommandError>(held.map.resolution())
        })??;
        Ok(json!({ "resolution": resolution, "picture": [picture.width, picture.height] }))
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct SplitParams {
        id: StableId,
        tiles: u32,
    }

    /// Most tiles a Terrain splits into along each side.
    const MAX_TILES: u32 = 16;

    pub(crate) fn split(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
        let p: SplitParams = parse(params)?;
        if !(2..=MAX_TILES).contains(&p.tiles) {
            return Err(CommandError::BadParams(format!("tiles must be 2 to {MAX_TILES}")));
        }
        let terrain = terrain_of(session, p.id)?;
        if terrain.heights.is_empty() {
            return Err(no_file(p.id));
        }
        let path = map_path(session, &terrain, Access::Read)?;
        let maps = with_map(session, &path, |held| bayleaf_terrain::tiles::split(&held.map, p.tiles))?.map_err(CommandError::BadParams)?;
        // Each tile's file next to the map, checked before any is written.
        let stem = terrain.heights.strip_suffix(&format!(".{EXTENSION}")).unwrap_or(&terrain.heights).to_owned();
        let base = session.script_dir();
        let mut planned = Vec::with_capacity(maps.len());
        for (k, map) in maps.into_iter().enumerate() {
            let (x, z) = (k as u32 % p.tiles, k as u32 / p.tiles);
            let relative = format!("{stem}-tile-{x}-{z}.{EXTENSION}");
            let full = session.allowed(&base.join(&relative), Access::Write)?;
            if bayleaf_core::files::is_file(&full) {
                return Err(CommandError::Said(crate::msg!("{path} is already there", path = relative)));
            }
            planned.push((x, z, relative, full, map));
        }
        let mut disks = Vec::with_capacity(planned.len());
        for (_, _, relative, full, map) in &planned {
            disks.push(write_map(map, full).map_err(|e| CommandError::Failed(format!("{relative}: {e}")))?);
        }
        let transform = session.scene.get::<Transform>(p.id).cloned().unwrap_or_default();
        let placing = transform.matrix();
        let parent = session.scene.parent(p.id);
        let name = session.scene.name(p.id).unwrap_or("Terrain").to_owned();
        let count = p.tiles as f32;
        let size = [terrain.size[0] / count, terrain.size[1] / count];
        let mut made = Vec::with_capacity(planned.len());
        for ((x, z, relative, full, map), disk) in planned.into_iter().zip(disks) {
            // The tile's middle in the object's space, then in its parent's.
            let middle =
                DVec3::new(f64::from(-terrain.size[0] * 0.5 + (x as f32 + 0.5) * size[0]), 0.0, f64::from(-terrain.size[1] * 0.5 + (z as f32 + 0.5) * size[1]));
            let tile = session.scene.create_object(parent, &format!("{name} Tile {x}, {z}"))?;
            session.scene.set(tile, Transform { position: placing.transform_point3(middle).to_array(), ..transform.clone() })?;
            session.scene.set(tile, Terrain { heights: relative.clone(), size, ..terrain.clone() })?;
            let generation = session.terrain.generation();
            lock(&session.terrain.maps).insert(full, Ok(Held { map, generation, dirty: false, disk: Some(disk) }));
            made.push(json!({ "id": tile, "heights": relative }));
        }
        session.scene.remove_component(p.id, "terrain")?;
        Ok(json!({ "tiles": made }))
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
                "holes": held.map.holes().iter().filter(|h| **h).count(),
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
                        return json!({ "y": Value::Null, "weights": {}, "hole": false });
                    }
                    let hole = ground.hole_at(x, z);
                    let y = world.transform_point3(DVec3::new(at.x, f64::from(ground.height_at(x, z)), at.z)).y;
                    let w = ground.weights_at(x, z);
                    let weights: serde_json::Map<String, Value> = terrain.layers.iter().enumerate().map(|(i, l)| (l.name.clone(), json!(w[i]))).collect();
                    json!({ "y": if hole { Value::Null } else { json!(y) }, "weights": weights, "hole": hole })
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
        #[serde(default)]
        onto: Option<String>,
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
        let surfaces = match p.onto.as_deref() {
            None | Some("ground") => false,
            Some("surfaces") => true,
            Some(other) => return Err(CommandError::BadParams(format!("onto is \"ground\" or \"surfaces\", not \"{other}\""))),
        };
        let world = super::points(&p.points)?;
        let (local, radius) = local(&session.scene, p.id, &world, p.radius)?;
        let result = if surfaces && !p.erase {
            let layer = layer.unwrap_or(0);
            let seed = placing::mix(&[local.len() as u64, scatter.painted.len() as u64, u64::from(local[0][0].to_bits()), u64::from(local[0][2].to_bits())]);
            let (world_matrix, inverse) = placement(&session.scene, p.id);
            let down = world_matrix.transform_vector3(DVec3::NEG_Y);
            // Each spot is looked for from a radius above the stroke point to a radius below it
            // (the object's own up and down, in world units).
            let reach = f64::from(p.radius);
            let length = down.length().max(1e-12);
            // The way the surface faces, from the world back to the object's space.
            let upward = world_matrix.transpose();
            let drop = |spot: [f32; 3]| -> Option<([f32; 3], [f32; 3])> {
                let from = world_matrix.transform_point3(DVec3::from(spot.map(f64::from))) - down / length * reach;
                let (hit, facing) = surface_hit_facing(session, from.to_array(), (down / length).to_array())?;
                let hit = DVec3::from(hit);
                let up = upward.transform_vector3(DVec3::from(facing)).normalize_or(DVec3::Y);
                (hit.distance(from) <= reach * 2.0).then(|| (inverse.transform_point3(hit).as_vec3().to_array(), up.as_vec3().to_array()))
            };
            json!({ "placed": placing::paint_onto(&mut scatter, layer, &local, radius, p.count, seed, drop) })
        } else if p.erase {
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

    /// The triangles of the model `path` names (relative to the project folder; `node` its node, or
    /// empty for all), read once while its file stays the same; a basic shape's file the project
    /// lacks is the engine's own shape. `None` for one that cannot be read.
    fn surface_of(session: &Session, path: &str, node: &str) -> Option<Arc<ColliderMesh>> {
        use bayleaf_render::assets::shapes;
        let full = session.allowed(&session.script_dir().join(path), Access::Read).ok()?;
        let changed = bayleaf_core::files::modified(&full);
        let key = if node.is_empty() { full.clone() } else { PathBuf::from(format!("{}#{node}", full.display())) };
        if let Some((when, mesh)) = lock(&session.terrain.surfaces).get(&key)
            && *when == changed
        {
            return mesh.clone();
        }
        let model = if bayleaf_core::files::is_file(&full) {
            match node {
                "" => bayleaf_render::assets::load_model(&full).ok(),
                node => bayleaf_render::assets::load_model_node(&full, node).ok(),
            }
        } else {
            None
        };
        let model = model.or_else(|| shapes::name_of(path).and_then(shapes::mesh).map(|m| (*m).clone()));
        let mesh = model.and_then(|m| ColliderMesh::surface(&m.positions, &m.indices).ok());
        lock(&session.terrain.surfaces).insert(key, (changed, mesh.clone()));
        mesh
    }

    pub(crate) fn surface_hit(session: &Session, origin: [f64; 3], direction: [f64; 3]) -> Option<[f64; 3]> {
        surface_hit_facing(session, origin, direction).map(|(point, _)| point)
    }

    /// The nearest point of a Terrain or a Mesh's model along the ray, with the way the surface
    /// faces there (world space, unit length).
    fn surface_hit_facing(session: &Session, origin: [f64; 3], direction: [f64; 3]) -> Option<([f64; 3], [f64; 3])> {
        use bayleaf_scene::components::Mesh;
        if !crate::modules::is_on(session, "terrain") {
            return None;
        }
        let (origin, direction) = (DVec3::from(origin), DVec3::from(direction));
        if !(origin.is_finite() && direction.is_finite() && direction.length_squared() > 0.0) {
            return None;
        }
        // The nearest hit, as a multiple of `direction`, and the way the surface faces there.
        let mut best: Option<(f64, DVec3)> = None;
        let mut take = |t: f64, facing: DVec3| {
            if t.is_finite() && t >= 0.0 && best.is_none_or(|(b, _)| t < b) {
                best = Some((t, facing));
            }
        };
        for (id, world) in session.scene.world_matrices() {
            let inverse = world.inverse();
            if !inverse.is_finite() {
                continue;
            }
            // A direction the surface faces, from the object's space to the world's.
            let facing = |n: DVec3| inverse.transpose().transform_vector3(n).normalize_or(DVec3::Y);
            let (o, d) = (inverse.transform_point3(origin), inverse.transform_vector3(direction));
            if session.scene.get::<Terrain>(id).is_some() {
                let found = on_surface(session, id, |surface| match surface {
                    Surface::Terrain(ground, _) => ground.raycast(o.as_vec3().to_array(), d.as_vec3().to_array(), 1e6).map(|p| {
                        let normal = surface.at(p[0], p[2]).map_or([0.0, 1.0, 0.0], |(_, n)| n);
                        (p, normal)
                    }),
                    Surface::Flat(_) => None,
                });
                if let Some(Some((local, normal))) = found {
                    // Back to a multiple of the world direction: the transform is affine.
                    let hit = world.transform_point3(DVec3::from(local.map(f64::from)));
                    take((hit - origin).dot(direction) / direction.length_squared(), facing(DVec3::from(normal.map(f64::from))));
                }
            }
            if let Some(mesh) = session.scene.get::<Mesh>(id) {
                let model = if mesh.model.is_empty() { mesh.stand_in().model() } else { mesh.model.clone() };
                if let Some(shape) = surface_of(session, &model, &mesh.node)
                    && let Some((t, normal)) = shape.ray_facing(o.to_array(), d.to_array())
                {
                    take(t, facing(DVec3::from(normal)));
                }
            }
        }
        best.map(|(t, facing)| {
            // Facing back along the ray, whichever side of the surface it met.
            let facing = if facing.dot(direction) > 0.0 { -facing } else { facing };
            ((origin + direction * t).to_array(), facing.to_array())
        })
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

    /// A Terrain's ground as physics and navigation take it: its samples' heights (rows along Z of
    /// samples along X, 0 to 1), the samples along a side, its size (width, height and depth) and
    /// the cells its holes leave out (column along X, row along Z).
    #[cfg(any(feature = "physics", feature = "physics2d", feature = "navigation"))]
    pub(crate) struct Field {
        pub heights: Vec<f32>,
        pub samples: u32,
        pub size: [f32; 3],
        pub holes: Vec<[u32; 2]>,
    }

    /// A scattered thing's upright cylinder: its foot in its object's own space, its radius and
    /// its height.
    #[cfg(any(feature = "physics", feature = "physics2d", feature = "navigation"))]
    pub(crate) struct Trunk {
        pub foot: [f32; 3],
        pub radius: f32,
        pub height: f32,
    }

    /// The ground of the scene's Terrains that collide, for physics' height fields and for baking
    /// navigation. A map that does not read is left out.
    #[cfg(any(feature = "physics", feature = "physics2d", feature = "navigation"))]
    pub(crate) fn heightfields_of(session: &Session) -> Vec<(StableId, Field)> {
        let all: Vec<StableId> = session.scene.world_matrices().into_iter().map(|(id, _)| id).collect();
        heightfields_among(session, &all)
    }

    /// As [`heightfields_of`], for the objects `ids` only.
    #[cfg(any(feature = "physics", feature = "physics2d", feature = "navigation"))]
    pub(crate) fn heightfields_among(session: &Session, ids: &[StableId]) -> Vec<(StableId, Field)> {
        let mut out = Vec::new();
        for &id in ids {
            let Some(terrain) = session.scene.get::<Terrain>(id).filter(|t| t.collision) else { continue };
            let size = [terrain.size[0], terrain.height, terrain.size[1]];
            if terrain.heights.is_empty() {
                out.push((id, Field { heights: vec![0.0; 4], samples: 2, size, holes: Vec::new() }));
                continue;
            }
            let Ok(path) = map_path(session, terrain, Access::Read) else { continue };
            let field = with_map(session, &path, |held| {
                let map = &held.map;
                let cells = map.resolution() - 1;
                let holes: Vec<[u32; 2]> = if map.has_holes() {
                    (0..cells).flat_map(|z| (0..cells).map(move |x| [x, z])).filter(|[x, z]| map.cell_is_hole(*x, *z)).collect()
                } else {
                    Vec::new()
                };
                (map.heights().to_vec(), map.resolution(), holes)
            });
            if let Ok((heights, samples, holes)) = field {
                out.push((id, Field { heights, samples, size, holes }));
            }
        }
        out
    }

    /// Most upright colliders scattered things give physics in one scene, all Scatters together.
    #[cfg(any(feature = "physics", feature = "physics2d", feature = "navigation"))]
    pub(crate) const MAX_SCATTER_COLLIDERS: usize = 50_000;

    /// The upright colliders of the scene's scattered things whose layer has a collision radius:
    /// for each Scatter, each thing's foot in the object's own space, its radius and its height (at
    /// its size; as tall as its model's box, or 1 for a basic shape or a model that cannot be
    /// read). At most [`MAX_SCATTER_COLLIDERS`] in all, the painted ones first.
    #[cfg(any(feature = "physics", feature = "physics2d", feature = "navigation"))]
    pub(crate) fn scatter_colliders_of(session: &Session) -> Vec<(StableId, Vec<Trunk>)> {
        let all: Vec<StableId> = session.scene.world_matrices().into_iter().map(|(id, _)| id).collect();
        scatter_colliders_among(session, &all, MAX_SCATTER_COLLIDERS)
    }

    /// As [`scatter_colliders_of`], for the objects `ids` only and at most `left` in all (what
    /// [`MAX_SCATTER_COLLIDERS`] leaves when some are already given).
    #[cfg(any(feature = "physics", feature = "physics2d", feature = "navigation"))]
    pub(crate) fn scatter_colliders_among(session: &Session, ids: &[StableId], mut left: usize) -> Vec<(StableId, Vec<Trunk>)> {
        let mut out = Vec::new();
        for &id in ids {
            let Some(scatter) = session.scene.get::<Scatter>(id) else { continue };
            if left == 0 || scatter.layers.iter().all(|l| l.collision_radius <= 0.0) {
                continue;
            }
            // Each layer's height at size 1: its model's box, or a unit for a basic shape.
            let tall: Vec<f32> = scatter
                .layers
                .iter()
                .map(|l| {
                    if l.collision_radius <= 0.0 || bayleaf_scene::components::Shape::of_model(&l.model).is_some() || l.model.is_empty() {
                        return 1.0;
                    }
                    let full = session.allowed(&session.script_dir().join(&l.model), Access::Read).ok();
                    full.and_then(|f| bayleaf_render::assets::load_model(&f).ok()).map_or(1.0, |m| (m.max[1] - m.min[1].min(0.0)).max(0.01))
                })
                .collect();
            let mut placed: Vec<placing::Placed> = (0..scatter.painted.len()).filter_map(|i| placing::painted(scatter, i, None)).collect();
            placed.extend(on_surface(session, id, |surface| placing::scattered(scatter, surface)).unwrap_or_default());
            let mut uprights = Vec::new();
            for thing in placed {
                let Some(layer) = scatter.layers.get(thing.layer).filter(|l| l.collision_radius > 0.0) else { continue };
                if uprights.len() >= left {
                    break;
                }
                uprights.push(Trunk { foot: thing.position, radius: layer.collision_radius * thing.scale, height: tall[thing.layer] * thing.scale });
            }
            left -= uprights.len();
            if !uprights.is_empty() {
                out.push((id, uprights));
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

    pub(crate) fn changed_maps(_: &Session) -> Vec<(std::path::PathBuf, bool, u64)> {
        Vec::new()
    }

    pub(crate) fn refuse_changed(_: &Session, _: Option<&[std::path::PathBuf]>) -> Result<(), CommandError> {
        Ok(())
    }

    pub(crate) fn reload_map(_: &mut Session, _: &std::path::Path) -> Result<(), CommandError> {
        Err(none())
    }

    pub(crate) fn keep_map(_: &mut Session, _: &std::path::Path) -> Result<(), CommandError> {
        Err(none())
    }

    pub(crate) fn kept_paths(_: &Session) -> Vec<std::path::PathBuf> {
        Vec::new()
    }

    pub(crate) fn held_paths(_: &Session) -> Vec<std::path::PathBuf> {
        Vec::new()
    }

    pub(crate) fn map_dirty(_: &Session, _: &std::path::Path) -> Option<bool> {
        None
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

    pub(crate) fn surface_hit(_: &Session, _: [f64; 3], _: [f64; 3]) -> Option<[f64; 3]> {
        None
    }

    macro_rules! refuse {
        ($($name:ident),*) => {$(
            pub(crate) fn $name(_: &mut Session, _: &Value) -> Result<Value, CommandError> {
                Err(none())
            }
        )*};
    }
    refuse!(create, sculpt, paint, import, split, get, sample, scatter_paint, scatter_get);
}

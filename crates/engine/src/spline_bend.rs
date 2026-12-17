//! Bend Along Spline (`docs/roadmap.md`, M15): a model's vertices moved to follow a spline, for
//! roads, rails, pipes and walls. The bending itself is `bayleaf_spline::bend`; here the bent
//! vertices become a mesh of their own (the model's texture coordinates, colours, triangles and
//! materials repeated for each copy), kept until the spline, either object's placement, the
//! component or the model changes, drawn through the renderer, and given to physics as a fixed
//! surface when the component collides. Needs the `splines` feature.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bayleaf_core::StableId;
use bayleaf_core::math::{DMat4, Mat4, Vec4};
use bayleaf_render::assets::{MeshData, MeshPart};
use bayleaf_render::{AssetSource, CameraView, DrawItem, Look, WHOLE_IMAGE};
use bayleaf_scene::Scene;
use bayleaf_scene::components::Shape;
use bayleaf_scene::spline::{BendAlongSpline, BendFit, MAX_BENT_VERTICES, Spline};
use bayleaf_spline::{Curve, Fit};
use serde_json::{Value, json};

use crate::spline_cmds::{local_curve, named};
use crate::{CommandError, Session};

/// Each bent mesh made gets the next version, so the GPU takes it again.
static MADE: AtomicU64 = AtomicU64::new(1);

/// How long along its curve each piece a bent model is drawn in is at least, in the object's
/// units: a view takes only the pieces in it, so a long road mostly out of view costs little.
pub const PIECE_LENGTH: f32 = 32.0;
/// Most pieces one bent model is drawn in; a longer curve gets longer pieces.
pub const MAX_PIECES: usize = 256;

/// What a Bend Along Spline is bent from: the spline, where its object is, where the bending
/// object is, the component and the model (by its id and version).
type Key = (Spline, DMat4, DMat4, BendAlongSpline, u64, u64);

/// A bent mesh and what it was made from.
pub(crate) struct Held {
    key: Key,
    made: Made,
}

/// The bent meshes the views drew, by object.
#[derive(Default)]
pub(crate) struct Bends(std::sync::Mutex<HashMap<StableId, Held>>);

/// A model bent along a spline.
#[derive(Clone)]
pub(crate) struct Made {
    /// `None` when the spline has no length or the model no vertices.
    pub mesh: Option<Arc<MeshData>>,
    /// The mesh cut by distance along the curve into pieces drawn and culled on their own, each
    /// with its own bounds (empty without a mesh).
    pub pieces: Vec<Arc<MeshData>>,
    pub copies: usize,
    pub wanted: usize,
    pub vertices_each: usize,
}

impl Made {
    /// Said when the vertex limit left copies out.
    fn note(&self) -> Option<crate::Message> {
        (self.copies < self.wanted).then(|| {
            crate::msg!(
                "Bend Along Spline: {wanted} copies of its model would be {vertices} vertices, more than the {limit} it lays; the first {copies} are drawn. Use a simpler model, Stretch, or a shorter spline.",
                wanted = self.wanted,
                vertices = self.wanted.saturating_mul(self.vertices_each),
                limit = MAX_BENT_VERTICES,
                copies = self.copies
            )
        })
    }
}

/// The spline object `id`'s Bend Along Spline follows, where that spline's object is, where `id`
/// is, and the curve in `id`'s own space. `None` without a spline, or when either object is
/// scaled to nothing or out of reach.
fn curve_for(scene: &Scene, id: StableId, bend: &BendAlongSpline) -> Option<(Spline, DMat4, DMat4, Curve)> {
    let target = if bend.spline.trim().is_empty() { Some(id) } else { named(scene, &bend.spline) }?;
    let spline = scene.get::<Spline>(target)?.clone();
    let (there, own) = (scene.world_matrix(target)?, scene.world_matrix(id)?);
    // A determinant that is not a number counts as nothing too.
    if own.determinant().abs().partial_cmp(&1e-18) != Some(std::cmp::Ordering::Greater) {
        return None;
    }
    let curve = local_curve(&spline)?.transformed(own.inverse() * there).ok()?;
    Some((spline, there, own, curve))
}

/// `model` bent along `curve` as `bend` says, as a mesh of its own for object `id`.
fn bent_mesh(id: StableId, model: &MeshData, curve: &Curve, bend: &BendAlongSpline) -> Made {
    let fit = match bend.fit {
        BendFit::Repeat => Fit::Repeat,
        BendFit::Stretch => Fit::Stretch,
    };
    let across = [f64::from(bend.scale[0]), f64::from(bend.scale[1])];
    let bent = bayleaf_spline::bend(curve, &model.positions, &model.normals, fit, across, MAX_BENT_VERTICES);
    let each = model.positions.len();
    let made = |mesh: Option<Arc<MeshData>>| {
        let pieces = mesh.as_ref().map_or_else(Vec::new, |mesh| pieces_of(mesh, &bent.along, curve.length() as f32));
        Made { mesh, pieces, copies: bent.copies, wanted: bent.wanted, vertices_each: each }
    };
    if bent.copies == 0 || bent.positions.len() != bent.copies * each {
        return made(None);
    }
    let repeat = |v: &[[f32; 2]]| if v.len() == each { v.iter().copied().cycle().take(bent.positions.len()).collect() } else { Vec::new() };
    let colors = if model.colors.len() == each { model.colors.iter().copied().cycle().take(bent.positions.len()).collect() } else { Vec::new() };
    // Each part's triangles for every copy together, so a part stays one run of indices.
    let whole = [MeshPart { first: 0, count: model.indices.len() as u32, material: model.material.clone() }];
    let runs = if model.parts.is_empty() { &whole[..] } else { &model.parts[..] };
    let (mut indices, mut parts) = (Vec::with_capacity(model.indices.len() * bent.copies), Vec::with_capacity(runs.len()));
    for run in runs {
        let first = indices.len() as u32;
        let range = run.first as usize..(run.first as usize + run.count as usize).min(model.indices.len());
        for copy in 0..bent.copies {
            let offset = (copy * each) as u32;
            indices.extend(model.indices.get(range.clone()).unwrap_or_default().iter().map(|i| i + offset));
        }
        parts.push(MeshPart { first, count: indices.len() as u32 - first, material: run.material.clone() });
    }
    let (min, max) = bounds(&bent.positions);
    made(Some(Arc::new(MeshData {
        id: mesh_id(id, "bent along a spline"),
        positions: bent.positions.clone(),
        normals: bent.normals.clone(),
        uvs: repeat(&model.uvs),
        uvs2: repeat(&model.uvs2),
        colors,
        indices,
        min,
        max,
        material: model.material.clone(),
        parts,
        warnings: Vec::new(),
        skeleton: None,
        version: MADE.fetch_add(1, Ordering::Relaxed),
        morphs: Vec::new(),
        morph_weights: Vec::new(),
        bound_positions: Vec::new(),
        bound_normals: Vec::new(),
        levels: Vec::new(),
        detail_size: 0.0,
    })))
}

/// The box round `positions`.
fn bounds(positions: &[[f32; 3]]) -> ([f32; 3], [f32; 3]) {
    let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for p in positions {
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    (min, max)
}

/// An id for a mesh made from `from`, told apart by `what`.
fn mesh_id(from: impl std::hash::Hash, what: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (from, what).hash(&mut hasher);
    hasher.finish() | 1
}

/// Picks out `used`'s entries of `values`, a list kept for each vertex of a mesh of `vertices`
/// (empty when it is not).
fn picked<T: Copy>(values: &[T], used: &[u32], vertices: usize) -> Vec<T> {
    if values.len() == vertices { used.iter().filter_map(|&v| values.get(v as usize).copied()).collect() } else { Vec::new() }
}

/// `mesh` (bent along a curve `length` long, its vertex `i` laid `along[i]` along it) cut into
/// pieces of at least [`PIECE_LENGTH`] along the curve, at most [`MAX_PIECES`]: each triangle goes
/// to the piece where its first corner lies, with the vertices it uses, its part kept.
fn pieces_of(mesh: &Arc<MeshData>, along: &[f32], length: f32) -> Vec<Arc<MeshData>> {
    let count = ((length / PIECE_LENGTH).ceil() as usize).clamp(1, MAX_PIECES);
    if count == 1 || along.len() != mesh.positions.len() {
        return vec![Arc::clone(mesh)];
    }
    let each = length / count as f32;
    let piece_of = |vertex: u32| along.get(vertex as usize).map_or(0, |d| ((d / each).max(0.0) as usize).min(count - 1));
    // Each piece's triangles, part by part, as indices into the whole mesh.
    let whole = [MeshPart { first: 0, count: mesh.indices.len() as u32, material: mesh.material.clone() }];
    let runs = if mesh.parts.is_empty() { &whole[..] } else { &mesh.parts[..] };
    let mut sorted: Vec<Vec<Vec<u32>>> = vec![vec![Vec::new(); runs.len()]; count];
    for (r, run) in runs.iter().enumerate() {
        let range = run.first as usize..(run.first as usize + run.count as usize).min(mesh.indices.len());
        for triangle in mesh.indices.get(range).unwrap_or_default().as_chunks::<3>().0 {
            if let Some(piece) = sorted.get_mut(piece_of(triangle[0])) {
                piece[r].extend_from_slice(triangle);
            }
        }
    }
    let (vertices, version) = (mesh.positions.len(), MADE.fetch_add(1, Ordering::Relaxed));
    let mut pieces = Vec::with_capacity(count);
    for (k, runs_here) in sorted.into_iter().enumerate() {
        // The vertices this piece uses, each once, numbered anew.
        let (mut used, mut renumbered) = (Vec::new(), HashMap::new());
        let (mut indices, mut parts) = (Vec::new(), Vec::new());
        for (run, triangles) in runs.iter().zip(runs_here) {
            if triangles.is_empty() {
                continue;
            }
            let first = indices.len() as u32;
            for v in triangles {
                let next = used.len() as u32;
                indices.push(*renumbered.entry(v).or_insert_with(|| {
                    used.push(v);
                    next
                }));
            }
            parts.push(MeshPart { first, count: indices.len() as u32 - first, material: run.material.clone() });
        }
        if indices.is_empty() {
            continue;
        }
        let positions = picked(&mesh.positions, &used, vertices);
        let (min, max) = bounds(&positions);
        pieces.push(Arc::new(MeshData {
            id: mesh_id((mesh.id, k), "a piece of a bent model"),
            normals: picked(&mesh.normals, &used, vertices),
            uvs: picked(&mesh.uvs, &used, vertices),
            uvs2: picked(&mesh.uvs2, &used, vertices),
            colors: picked(&mesh.colors, &used, vertices),
            positions,
            indices,
            min,
            max,
            material: mesh.material.clone(),
            parts,
            warnings: Vec::new(),
            skeleton: None,
            version,
            morphs: Vec::new(),
            morph_weights: Vec::new(),
            bound_positions: Vec::new(),
            bound_normals: Vec::new(),
            levels: Vec::new(),
            detail_size: 0.0,
        }));
    }
    pieces
}

/// Whether the box from `min` to `max`, placed by `world`, is wholly outside the view (all its
/// corners past the same side).
fn outside(view_proj: Mat4, world: Mat4, min: [f32; 3], max: [f32; 3]) -> bool {
    let clip = view_proj * world;
    let mut out = [true; 6];
    for i in 0..8 {
        let corner = bayleaf_core::math::Vec3::new(
            if i & 1 == 0 { min[0] } else { max[0] },
            if i & 2 == 0 { min[1] } else { max[1] },
            if i & 4 == 0 { min[2] } else { max[2] },
        );
        let c = clip * corner.extend(1.0);
        for (side, past) in out.iter_mut().zip([c.x < -c.w, c.x > c.w, c.y < -c.w, c.y > c.w, c.z < 0.0, c.z > c.w]) {
            *side &= past;
        }
    }
    out.contains(&true)
}

/// The model a Bend Along Spline names, from `assets`; a basic shape's file the project lacks is
/// the engine's own copy of the shape.
fn model_of(assets: &mut dyn AssetSource, path: &str) -> Option<Arc<MeshData>> {
    assets.model(path).or_else(|| bayleaf_render::assets::shapes::name_of(path).and_then(bayleaf_render::assets::shapes::mesh))
}

/// Object `id`'s bent mesh as the views draw it, made again only when what it is made from changed.
fn held(session: &Session, scene: &Scene, id: StableId, bend: &BendAlongSpline, assets: &mut dyn AssetSource) -> Option<Made> {
    let (spline, there, own, curve) = curve_for(scene, id, bend)?;
    let model = model_of(assets, &bend.model)?;
    let key = (spline, there, own, bend.clone(), model.id, model.version);
    let mut bends = session.splines.bends.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(kept) = bends.get(&id)
        && kept.key == key
    {
        return Some(kept.made.clone());
    }
    let made = bent_mesh(id, &model, &curve, bend);
    bends.insert(id, Held { key, made: made.clone() });
    Some(made)
}

/// Adds object `id`'s bent model to a frame (see [`AssetSource::module_items`]): `world` is the
/// object in the frame's coordinates.
pub(crate) fn draw(session: &Session, scene: &Scene, id: StableId, world: Mat4, camera: &CameraView, assets: &mut dyn AssetSource, items: &mut Vec<DrawItem>) {
    if !crate::modules::is_on(session, "splines") {
        return;
    }
    let Some(bend) = scene.get::<BendAlongSpline>(id) else { return };
    let Some(Made { pieces, .. }) = held(session, scene, id, bend, assets) else { return };
    let material = if bend.material.is_empty() { None } else { assets.material(&bend.material) };
    let view_proj = camera.view_proj();
    // Each piece on its own, those wholly out of view left out.
    for piece in pieces.iter().filter(|p| !outside(view_proj, world, p.min, p.max)) {
        let detail = bayleaf_render::at_detail(Arc::clone(piece), world, camera);
        let item = DrawItem {
            object: id,
            shape: Shape::of_model(&bend.model).unwrap_or_default(),
            model: world,
            color: Vec4::from(bend.color),
            metallic: 0.0,
            roughness: 0.8,
            unlit: false,
            material: material.clone(),
            mesh: Some(Arc::clone(&detail)),
            textures: Vec::new(),
            part: None,
            additive: false,
            look: Look::PLAIN,
            uv_rect: WHOLE_IMAGE,
            skin: None,
            sprite: None,
            fade: None,
            text: None,
        };
        bayleaf_render::push_parts(items, item, Some(&detail));
    }
}

/// What the views last drew of object `id`'s Bend Along Spline says, when its copies were cut
/// at the vertex limit.
pub fn note(session: &Session, id: StableId) -> Option<String> {
    let bends = session.splines.bends.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    bends.get(&id).and_then(|held| held.made.note()).map(|m| m.to_string())
}

/// Object `id`'s bent model, its model read through the session's confinement (a basic shape's
/// missing file is the engine's own shape).
fn bent_from_files(session: &Session, id: StableId) -> Result<Made, String> {
    let bend = session.scene.get::<BendAlongSpline>(id).ok_or_else(|| format!("object {id} has no Bend Along Spline"))?;
    let (_, _, _, curve) = curve_for(&session.scene, id, bend).ok_or_else(|| "it finds no spline to bend along, or one out of reach".to_owned())?;
    let full = session.allowed(&session.script_dir().join(&bend.model), crate::confine::Access::Read).map_err(|e| e.to_string())?;
    let model = match bayleaf_render::assets::load_model(&full) {
        Ok(model) => Arc::new(model),
        Err(error) => bayleaf_render::assets::shapes::name_of(&bend.model).and_then(bayleaf_render::assets::shapes::mesh).ok_or(error)?,
    };
    Ok(bent_mesh(id, &model, &curve, bend))
}

/// The fixed surfaces of the Bend Along Splines that collide, by object, for physics and for
/// baking navigation; and what kept any from having one.
#[cfg(any(feature = "physics", feature = "navigation"))]
pub(crate) fn surfaces(session: &Session) -> (HashMap<StableId, Arc<bayleaf_render::assets::collision::ColliderMesh>>, Vec<crate::Message>) {
    let (mut surfaces, mut problems) = (HashMap::new(), Vec::new());
    if !crate::modules::is_on(session, "splines") {
        return (surfaces, problems);
    }
    for (id, _) in session.scene.world_matrices() {
        if !session.scene.get::<BendAlongSpline>(id).is_some_and(|b| b.collides) {
            continue;
        }
        let name = session.scene.name(id).unwrap_or_default().to_owned();
        let made = bent_from_files(session, id)
            .and_then(|made| made.mesh.ok_or_else(|| "the spline has no length".to_owned()))
            .and_then(|mesh| bayleaf_render::assets::collision::ColliderMesh::surface(&mesh.positions, &mesh.indices));
        match made {
            Ok(surface) => {
                surfaces.insert(id, surface);
            }
            Err(why) => problems.push(crate::msg!("{name}: its Bend Along Spline does not collide: {why}", name = name, why = why)),
        }
    }
    (surfaces, problems)
}

/// `spline.bend.get`: how object `id`'s Bend Along Spline lays its model.
pub(crate) fn get(session: &mut Session, id: StableId) -> Result<Value, CommandError> {
    let made = bent_from_files(session, id).map_err(|why| CommandError::Said(crate::msg!("{why}", why = why)))?;
    let vertices = made.mesh.as_ref().map_or(0, |m| m.positions.len());
    let triangles = made.mesh.as_ref().map_or(0, |m| m.indices.len() / 3);
    let (min, max) = made.mesh.as_ref().map_or(([0.0; 3], [0.0; 3]), |m| (m.min, m.max));
    let world = session.scene.world_matrix(id).unwrap_or(DMat4::IDENTITY);
    let (low, high) = (
        world.transform_point3(bayleaf_core::math::DVec3::from(min.map(f64::from))),
        world.transform_point3(bayleaf_core::math::DVec3::from(max.map(f64::from))),
    );
    Ok(json!({
        "copies": made.copies,
        "wanted": made.wanted,
        "vertices": vertices,
        "triangles": triangles,
        "limit": MAX_BENT_VERTICES,
        "capped": made.copies < made.wanted,
        "pieces": made.pieces.len(),
        "message": made.note().map(|m| m.to_string()),
        "bounds": made.mesh.as_ref().map(|_| json!({"min": low.min(high).to_array(), "max": low.max(high).to_array()})),
    }))
}

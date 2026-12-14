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
    let made = |mesh| Made { mesh, copies: bent.copies, wanted: bent.wanted, vertices_each: each };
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
    let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for p in &bent.positions {
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    let id = {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (id, "bent along a spline").hash(&mut hasher);
        hasher.finish() | 1
    };
    made(Some(Arc::new(MeshData {
        id,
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
    let Some(Made { mesh: Some(mesh), .. }) = held(session, scene, id, bend, assets) else { return };
    let material = if bend.material.is_empty() { None } else { assets.material(&bend.material) };
    let detail = bayleaf_render::at_detail(mesh, world, camera);
    let item = DrawItem {
        object: id,
        shape: Shape::of_model(&bend.model).unwrap_or_default(),
        model: world,
        color: Vec4::from(bend.color),
        metallic: 0.0,
        roughness: 0.8,
        unlit: false,
        material,
        mesh: Some(Arc::clone(&detail)),
        textures: Vec::new(),
        part: None,
        additive: false,
        look: Look::PLAIN,
        uv_rect: WHOLE_IMAGE,
        skin: None,
        sprite: None,
        fade: None,
    };
    bayleaf_render::push_parts(items, item, Some(&detail));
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
        "message": made.note().map(|m| m.to_string()),
        "bounds": made.mesh.as_ref().map(|_| json!({"min": low.min(high).to_array(), "max": low.max(high).to_array()})),
    }))
}

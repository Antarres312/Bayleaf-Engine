//! Plugins' geometry (`docs/plugins.md`, "Geometry"): the meshes the views draw and the colliders
//! physics uses for objects with a plugin component the plugin makes geometry for
//! (`bayleaf_plugin_api::Plugin::geometry`).
//!
//! The engine keeps what each object's geometry was made from (its component's value) and asks the
//! plugin again only when that changes, when the plugin asks (`Ctx::rebuild`, after it wrote the
//! files the geometry is made from), or when the plugin is loaded again. It asks after each command
//! and each step of play ([`follow`]), the same way isolated and built in, so the render extract
//! ([`meshes`], through `animation::Posed`) and physics (`play`) read what is kept without calling
//! the plugin.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bayleaf_core::StableId;
use bayleaf_core::math::Vec4;
use bayleaf_plugin_api::geometry::{Collider, Geometry, Mesh};
use bayleaf_plugin_api::guest;
use bayleaf_render::GivenMesh;
use bayleaf_render::assets::collision::ColliderMesh;
use bayleaf_render::assets::{MeshData, MeshPart};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{CommandError, Level, Session};

/// A version for each mesh made, so the views draw a mesh made again anew.
static MADE: AtomicU64 = AtomicU64::new(1);

/// A collider a plugin made for an object, ready for physics.
#[derive(Clone, Debug)]
pub enum Shape {
    /// A height field (`Collider::Heights`).
    Heights { heights: Arc<Vec<f32>>, samples: u32, size: [f32; 3], holes: Vec<[u32; 2]> },
    /// Triangles, made into a collider surface.
    Triangles(Arc<ColliderMesh>),
    /// Upright cylinders, many for the object.
    Uprights(Arc<Vec<bayleaf_plugin_api::geometry::Upright>>),
}

/// What one object's plugin component made.
pub struct Built {
    /// The plugin's id.
    pub plugin: String,
    /// The component's value it was made from.
    value: Value,
    /// Asked to be made again.
    stale: bool,
    pub mesh: Option<Arc<GivenMesh>>,
    pub collider: Option<Shape>,
    /// Why it was not made, if it was not.
    pub problem: Option<String>,
}

/// The geometry the open scene's objects have from plugins, by object and component key.
#[derive(Default)]
pub struct Kept {
    built: BTreeMap<(StableId, String), Built>,
}

impl Kept {
    /// Forgets what the plugin `id` made: it is made again by its code as loaded now.
    pub(crate) fn forget(&mut self, id: &str) {
        self.built.retain(|_, b| b.plugin != id);
    }

    /// Forgets everything (the plugins were read again).
    pub(crate) fn clear(&mut self) {
        self.built.clear();
    }

    /// Marks the geometry of `objects` the plugin `id` made to be made again.
    pub(crate) fn stale(&mut self, id: &str, objects: &[StableId]) {
        for ((object, _), built) in &mut self.built {
            if built.plugin == id && objects.contains(object) {
                built.stale = true;
            }
        }
    }

    /// Marks all of it to be made again: files it may be made from changed (an undo step put back
    /// what a plugin's command wrote).
    pub(crate) fn stale_all(&mut self) {
        for built in self.built.values_mut() {
            built.stale = true;
        }
    }

    /// What object `id` has, by component key.
    pub fn of(&self, id: StableId) -> impl Iterator<Item = (&str, &Built)> {
        self.built.range((id, String::new())..).take_while(move |((object, _), _)| *object == id).map(|((_, key), built)| (key.as_str(), built))
    }

    /// Every object with geometry, with its component key.
    pub fn all(&self) -> impl Iterator<Item = (StableId, &str, &Built)> {
        self.built.iter().map(|((id, key), built)| (*id, key.as_str(), built))
    }
}

/// The meshes plugins gave object `id`, for the render extract.
pub fn meshes(session: &Session, id: StableId) -> Vec<Arc<GivenMesh>> {
    session.plugins.geometry.of(id).filter_map(|(_, b)| b.mesh.clone()).collect()
}

/// Makes the geometry that is missing or out of date: for each object with a component a running
/// plugin makes geometry for, when its value changed since, or the plugin asked; forgets that of
/// objects that no longer have one.
pub(crate) fn follow(session: &mut Session) {
    let makers: Vec<(usize, String, String)> = session
        .plugins
        .loaded
        .iter()
        .enumerate()
        .filter(|(_, p)| p.running())
        .flat_map(|(i, p)| {
            p.parts.geometry.iter().map(move |name| {
                let key = p.manifest.as_ref().map_or_else(|_| format!("{}.{name}", p.entry.id), |m| m.key(name));
                (i, key, name.clone())
            })
        })
        .collect();
    if makers.is_empty() && session.plugins.geometry.built.is_empty() {
        return;
    }
    let mut wanted: Vec<(StableId, usize, String, String, Value)> = Vec::new();
    {
        let scene = session.scene();
        let mut ids: Vec<StableId> = scene.world().query::<StableId>().map(|(_, id)| *id).collect();
        ids.sort_unstable();
        for id in ids {
            for (index, key, name) in &makers {
                if scene.has_component(id, key)
                    && let Ok(value) = scene.component(id, key)
                {
                    wanted.push((id, *index, key.clone(), name.clone(), value));
                }
            }
        }
    }
    session.plugins.geometry.built.retain(|(id, key), _| wanted.iter().any(|w| w.0 == *id && w.2 == *key));
    for (id, index, key, name, value) in wanted {
        let current = session.plugins.geometry.built.get(&(id, key.clone()));
        if current.is_some_and(|b| b.value == value && !b.stale) || !session.plugins.loaded[index].running() {
            continue;
        }
        let plugin = session.plugins.loaded[index].entry.id.clone();
        let built = match make(session, index, id, &name) {
            Made::Given(geometry) => keep(&plugin, value, id, &key, &geometry),
            Made::Refused(why) => {
                let object = session.scene.name(id).unwrap_or_default().to_owned();
                let plugin_name = session.plugins.loaded[index].name().to_owned();
                session.say(
                    Level::Error,
                    crate::msg!("[{plugin}] {object}: its {key} has no geometry: {why}", plugin = plugin_name, object = object, key = key, why = why),
                );
                Built { plugin, value, stale: false, mesh: None, collider: None, problem: Some(why) }
            }
            // The plugin stopped; what it made is forgotten with it.
            Made::Stopped => continue,
        };
        session.plugins.geometry.built.insert((id, key), built);
    }
    session.plugins.geometry.built.retain(|_, b| session.plugins.loaded.iter().any(|p| p.entry.id == b.plugin && p.running()));
}

enum Made {
    Given(Geometry),
    /// The plugin's code gave an error, or geometry that does not fit.
    Refused(String),
    /// The plugin failed (it panicked or ran past its limits) and was stopped.
    Stopped,
}

/// Asks the plugin at `index` for object `id`'s geometry of its component `name`.
fn make(session: &mut Session, index: usize, id: StableId, name: &str) -> Made {
    let plugin = &session.plugins.loaded[index];
    let input = json!({
        "call": "geometry", "name": name, "object": id.to_hex(), "delta": 0.0, "time": session.play_time(),
        "granted": plugin.entry.granted.components,
        "objects": super::object_value(session, plugin, id).into_iter().collect::<Vec<_>>(),
    });
    let answer = match super::call(session, index, &input, None) {
        Ok(answer) => answer,
        Err(why) => {
            super::stop(session, index, format!("making the geometry of its {name} failed: {why}"));
            return Made::Stopped;
        }
    };
    let name_of = session.plugins.loaded[index].name().to_owned();
    super::tell(session, &name_of, &answer);
    if let Some(why) = guest::failure(&answer) {
        return Made::Refused(why);
    }
    let changed = ["changes", "made", "removed"].iter().any(|k| answer[*k].as_array().is_some_and(|c| !c.is_empty()));
    if changed {
        return Made::Refused("making geometry may change nothing, and it changed the scene".to_owned());
    }
    match Geometry::from_json(&answer["result"]) {
        Ok(geometry) => Made::Given(geometry),
        Err(why) => Made::Refused(why),
    }
}

/// What is kept of `geometry`, made for object `id`'s component `key` from `value`.
fn keep(plugin: &str, value: Value, id: StableId, key: &str, geometry: &Geometry) -> Built {
    let mut problem = None;
    let collider = match &geometry.collider {
        Some(Collider::Heights { heights, samples, size, holes }) => {
            Some(Shape::Heights { heights: Arc::new(heights.clone()), samples: *samples, size: *size, holes: holes.clone() })
        }
        Some(Collider::Triangles { positions, indices }) => match ColliderMesh::surface(positions, indices) {
            Ok(mesh) => Some(Shape::Triangles(mesh)),
            Err(why) => {
                problem = Some(format!("its collider: {why}"));
                None
            }
        },
        Some(Collider::Uprights(things)) => Some(Shape::Uprights(Arc::new(things.clone()))),
        None => None,
    };
    let mesh = geometry.mesh.as_ref().filter(|m| !m.indices.is_empty()).map(|m| Arc::new(given(m, id, key)));
    Built { plugin: plugin.to_owned(), value, stale: false, mesh, collider, problem }
}

/// The mesh the views draw for a plugin's `mesh`: its normals worked out when it gave none.
fn given(mesh: &Mesh, id: StableId, key: &str) -> GivenMesh {
    let normals = if mesh.normals.len() == mesh.positions.len() { mesh.normals.clone() } else { smooth_normals(&mesh.positions, &mesh.indices) };
    let uvs = if mesh.uvs.len() == mesh.positions.len() { mesh.uvs.clone() } else { vec![[0.0; 2]; mesh.positions.len()] };
    let (min, max) = bayleaf_plugin_api::geometry::bounds(&mesh.positions).unwrap_or(([0.0; 3], [0.0; 3]));
    let data = MeshData {
        id: mesh_id(id, key),
        positions: mesh.positions.clone(),
        normals,
        uvs,
        uvs2: Vec::new(),
        colors: Vec::new(),
        indices: mesh.indices.clone(),
        min,
        max,
        material: None,
        parts: vec![MeshPart { first: 0, count: mesh.indices.len() as u32, material: None }],
        warnings: Vec::new(),
        skeleton: None,
        version: MADE.fetch_add(1, Ordering::Relaxed),
        morphs: Vec::new(),
        morph_weights: Vec::new(),
        bound_positions: Vec::new(),
        bound_normals: Vec::new(),
        levels: Vec::new(),
        detail_size: 0.0,
    };
    GivenMesh {
        mesh: Arc::new(data),
        material: (!mesh.material.is_empty()).then(|| mesh.material.clone()),
        color: Vec4::from(mesh.color),
        metallic: mesh.metallic,
        roughness: mesh.roughness,
    }
}

/// A number for the mesh of object `id`'s component `key`, the same each time.
fn mesh_id(id: StableId, key: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (id, key, "plugin geometry").hash(&mut hasher);
    hasher.finish() | 1
}

/// Each vertex's normal: the sum of its triangles' (weighted by their size), at unit length.
fn smooth_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    use bayleaf_core::math::Vec3;
    let mut sums = vec![Vec3::ZERO; positions.len()];
    for t in indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| Vec3::from(positions.get(i as usize).copied().unwrap_or_default()));
        let across = (b - a).cross(c - a);
        for i in t {
            if let Some(sum) = sums.get_mut(*i as usize) {
                *sum += across;
            }
        }
    }
    sums.into_iter().map(|n| n.normalize_or(Vec3::Y).to_array()).collect()
}

/// `plugin.geometry`: what the plugins made for the scene's objects.
pub(crate) fn list(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct P {
        #[serde(default)]
        id: Option<StableId>,
    }
    let p: P = crate::parse(params)?;
    if let Some(id) = p.id.filter(|id| !session.scene.contains(*id)) {
        return Err(CommandError::Failed(format!("no object {id}")));
    }
    super::follow(session);
    follow(session);
    let objects: Vec<Value> = session
        .plugins
        .geometry
        .all()
        .filter(|(id, _, _)| p.id.is_none_or(|wanted| wanted == *id))
        .map(|(id, key, built)| {
            let mesh = built.mesh.as_ref().map(|m| {
                json!({
                    "vertices": m.mesh.positions.len(), "triangles": m.mesh.indices.len() / 3,
                    "min": m.mesh.min, "max": m.mesh.max, "material": m.material, "color": m.color.to_array(),
                })
            });
            let collider = built.collider.as_ref().map(|c| match c {
                Shape::Heights { heights, samples, size, holes } => {
                    let (low, high) = heights.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), h| (lo.min(*h), hi.max(*h)));
                    json!({"kind": "heights", "samples": samples, "size": size, "holes": holes.len(), "lowest": low, "highest": high})
                }
                Shape::Triangles(mesh) => json!({"kind": "triangles", "triangles": mesh.triangles.len(), "min": mesh.min, "max": mesh.max}),
                Shape::Uprights(things) => json!({"kind": "uprights", "uprights": things.len()}),
            });
            json!({
                "object": id, "name": session.scene.name(id), "plugin": built.plugin, "component": key,
                "mesh": mesh, "collider": collider, "problem": built.problem,
            })
        })
        .collect();
    Ok(json!({ "objects": objects }))
}

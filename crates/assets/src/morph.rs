//! Morph targets (glTF; Blender's shape keys): other shapes of a model's vertices, each moving
//! some of them by its own amount. A model mixes them by its weights, one for each: 0 leaves the
//! vertices where they are, 1 moves them all the way. Targets of different meshes with the same
//! name are one morph, so a face split in parts smiles as one.
//!
//! Each morph keeps only the vertices it moves. Its movement is kept in the model's space (what
//! [`MeshData::positions`] are) and, for a model with a skeleton, in the skeleton's bound pose
//! (what [`crate::skeleton::Skeleton::positions`] are), as each is drawn from.

use glam::{Mat3, Mat4, Vec3};

use crate::MeshData;

/// Most morphs one model has.
pub const MAX_MORPHS: usize = 256;
/// Most vertex movements all of a model's morphs hold together.
pub const MAX_MORPH_VERTICES: usize = 16_000_000;

/// One morph target.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Morph {
    /// Its name, unique in the model: the target's name in the file (Blender's shape key name),
    /// else "Morph <n>" by its place in the mesh.
    pub name: String,
    /// The vertices it moves (indices into the model's positions), rising.
    pub vertices: Vec<u32>,
    /// How far each moves at weight 1, and how its normal changes, in the model's space.
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// The same in the skeleton's bound pose; empty for a model without a skeleton.
    pub bound_positions: Vec<[f32; 3]>,
    pub bound_normals: Vec<[f32; 3]>,
}

/// The morphs of one glTF mesh part as they are read: one target's name and movements.
pub(crate) struct Target {
    pub name: String,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
}

/// The names of a glTF mesh's targets: Blender writes them as the mesh's `targetNames` extra.
pub(crate) fn target_names(mesh: &gltf::Mesh<'_>, count: usize) -> Vec<String> {
    let named: Vec<String> = mesh
        .extras()
        .as_ref()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw.get()).ok())
        .and_then(|v| v.get("targetNames").and_then(|n| n.as_array()).cloned())
        .map(|names| names.iter().map(|n| n.as_str().unwrap_or_default().trim().to_owned()).collect())
        .unwrap_or_default();
    (0..count).map(|i| named.get(i).filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| format!("Morph {}", i + 1))).collect()
}

/// Adds a part's `targets` to `mesh`'s morphs: its vertices start at `base`; `to_model` and
/// `to_bound` turn its movements into the model's space and the skeleton's bound pose.
pub(crate) fn add_targets(mesh: &mut MeshData, base: u32, targets: Vec<Target>, to_model: Mat4, to_bound: Mat4) -> Result<(), String> {
    let (model, model_normals) = (Mat3::from_mat4(to_model), Mat3::from_mat4(to_model).inverse().transpose());
    let (bound, bound_normals) = (Mat3::from_mat4(to_bound), Mat3::from_mat4(to_bound).inverse().transpose());
    let mut total: usize = mesh.morphs.iter().map(|m| m.vertices.len()).sum();
    for target in targets {
        let index = match mesh.morphs.iter().position(|m| m.name == target.name) {
            Some(index) => index,
            None if mesh.morphs.len() < MAX_MORPHS => {
                mesh.morphs.push(Morph { name: target.name.clone(), ..Morph::default() });
                mesh.morph_weights.push(0.0);
                mesh.morphs.len() - 1
            }
            None => return Err(format!("models may have at most {MAX_MORPHS} morph targets")),
        };
        let morph = &mut mesh.morphs[index];
        for (i, p) in target.positions.iter().enumerate() {
            let n = target.normals.get(i).copied().unwrap_or_default();
            let (p, n) = (Vec3::from(*p), Vec3::from(n));
            if p == Vec3::ZERO && n == Vec3::ZERO || !p.is_finite() || !n.is_finite() {
                continue;
            }
            total += 1;
            if total > MAX_MORPH_VERTICES {
                return Err(format!("a model's morph targets may move at most {MAX_MORPH_VERTICES} vertices in all"));
            }
            morph.vertices.push(base + i as u32);
            morph.positions.push((model * p).to_array());
            morph.normals.push((model_normals * n).to_array());
            morph.bound_positions.push((bound * p).to_array());
            morph.bound_normals.push((bound_normals * n).to_array());
        }
    }
    Ok(())
}

/// `mesh` with its morphs mixed by `weights` (one for each morph; missing ones count as 0), under
/// the id `id` and the version `version`. Its morphs are used up: the copy has none. A model with a
/// skeleton gets its moved bound pose in [`MeshData::bound_positions`], which skinning reads.
pub fn morphed(mesh: &MeshData, weights: &[f32], id: u64, version: u64) -> MeshData {
    let mut positions = mesh.positions.clone();
    let mut normals = mesh.normals.clone();
    let skinned = mesh.skeleton.as_ref().filter(|s| s.positions.len() == mesh.positions.len());
    let (mut bound_positions, mut bound_normals) = match skinned {
        Some(s) if mesh.bound_positions.is_empty() => (s.positions.clone(), s.normals.clone()),
        Some(_) => (mesh.bound_positions.clone(), mesh.bound_normals.clone()),
        None => (Vec::new(), Vec::new()),
    };
    let add = |list: &mut Vec<[f32; 3]>, i: u32, d: [f32; 3], w: f32| {
        if let Some(v) = list.get_mut(i as usize) {
            *v = (Vec3::from(*v) + Vec3::from(d) * w).to_array();
        }
    };
    for (morph, w) in mesh.morphs.iter().zip(weights) {
        if *w == 0.0 || !w.is_finite() {
            continue;
        }
        for (k, v) in morph.vertices.iter().enumerate() {
            add(&mut positions, *v, morph.positions[k], *w);
            add(&mut normals, *v, morph.normals[k], *w);
            if !bound_positions.is_empty() {
                add(&mut bound_positions, *v, morph.bound_positions.get(k).copied().unwrap_or_default(), *w);
                add(&mut bound_normals, *v, morph.bound_normals.get(k).copied().unwrap_or_default(), *w);
            }
        }
    }
    for n in normals.iter_mut().chain(bound_normals.iter_mut()) {
        *n = Vec3::from(*n).normalize_or(Vec3::Y).to_array();
    }
    let (mut min, mut max) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
    for p in &positions {
        min = min.min(Vec3::from(*p));
        max = max.max(Vec3::from(*p));
    }
    MeshData {
        id,
        version,
        positions,
        normals,
        bound_positions,
        bound_normals,
        min: min.to_array(),
        max: max.to_array(),
        morphs: Vec::new(),
        ..mesh.clone_without_morphs()
    }
}

/// The id and version a copy of `mesh` morphed by `weights` for one object (`object`, any number
/// that tells objects apart) has: its own id for each object, a version for each mix.
pub fn morphed_id(mesh: &MeshData, object: u64, weights: &[f32]) -> (u64, u64) {
    use std::hash::{Hash, Hasher};
    let mut id = std::collections::hash_map::DefaultHasher::new();
    (mesh.id, object, "morphed").hash(&mut id);
    let mut version = std::collections::hash_map::DefaultHasher::new();
    mesh.version.hash(&mut version);
    for w in weights {
        w.to_bits().hash(&mut version);
    }
    (id.finish() | 1, version.finish())
}

/// The weight each of `mesh`'s morphs has: `animated` (one for each, from an animation or the
/// file's defaults) with `set` written over it by name. A name no morph has is skipped.
pub fn weights(mesh: &MeshData, animated: Option<&[f32]>, set: &std::collections::BTreeMap<String, f32>) -> Vec<f32> {
    let mut weights: Vec<f32> = match animated {
        Some(a) if a.len() == mesh.morphs.len() => a.to_vec(),
        _ => mesh.morph_weights.clone(),
    };
    for (name, value) in set {
        if let Some(i) = mesh.morphs.iter().position(|m| &m.name == name) {
            weights[i] = *value;
        }
    }
    weights
}

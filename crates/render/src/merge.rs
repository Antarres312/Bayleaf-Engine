//! Still shapes drawn merged: the shapes of objects whose Mesh says they never move
//! ([`crate::Frame::still`]) and that look the same (the same material graph or none, the same
//! colour, images and finish), within one cell of [`CELL`] units of the world, are joined into one
//! mesh in world space and drawn in one call, however different their meshes are. A merged mesh is
//! kept while its shapes stay where they are, so it is made again only when one of them changes,
//! not when the camera moves. The frame itself keeps every object's own shapes, for picking.
//!
//! See-through shapes merge too: their shapes are joined farthest from the camera first, as they
//! would be drawn one by one, so each blends over those behind it. Their mesh is made again when the
//! camera's move changes that order.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use bayleaf_assets::{MeshData, MeshPart};
use bayleaf_core::math::{DMat4, DVec3, Mat3, Mat4, Vec3};

use crate::extract::{DrawItem, Frame};

/// Side of the world's cells, in units: shapes in different cells stay apart, so a merged mesh
/// out of view is still left out as a whole.
pub const CELL: f64 = 32.0;

/// Most vertices in one merged mesh; shapes past it draw on their own.
pub const MAX_VERTICES: usize = 1 << 20;

/// The top bits of every merged mesh's id.
const MERGED: u64 = 0x5711_0000_0000_0000;

/// Whether the model `id` is a merged mesh, which the GPU lets go once no frame draws it.
pub(crate) fn is_merged(id: u64) -> bool {
    id >> 48 == MERGED >> 48
}

/// The merged meshes, kept between frames by what they hold.
#[derive(Default)]
pub struct Merger {
    /// By group: the members' signature, and the mesh made of them.
    groups: HashMap<u64, (u64, Arc<MeshData>)>,
}

/// One shape to merge: its item, where it is in the world, and its mesh.
struct Member<'a> {
    item: &'a DrawItem,
    world: DMat4,
    mesh: Arc<MeshData>,
}

impl Merger {
    pub fn new() -> Self {
        Self::default()
    }

    /// `frame` with its still shapes merged, or `None` when none merge (fewer than two alike in a
    /// cell). Meshes of groups no longer drawn are let go.
    pub fn merge(&mut self, frame: &Frame) -> Option<Frame> {
        self.merge_apart(frame, |_| false)
    }

    /// As [`Self::merge`], leaving the shapes of objects `apart` says on their own (those that
    /// reflect pictures of their own, which their shapes carry).
    pub fn merge_apart(&mut self, frame: &Frame, apart: impl Fn(bayleaf_core::StableId) -> bool) -> Option<Frame> {
        if frame.still.is_empty() {
            self.groups.clear();
            return None;
        }
        let mut groups: HashMap<u64, (DVec3, Vec<(usize, Member<'_>)>)> = HashMap::new();
        for (index, item) in frame.items.iter().enumerate() {
            let Some(world) = frame.still.get(&item.object).copied() else { continue };
            if !mergeable(item, frame) || apart(item.object) {
                continue;
            }
            let cell = (world.w_axis.truncate() / CELL).floor();
            let key = group_key(item, cell);
            let mesh = item.mesh.clone().unwrap_or_else(|| crate::mesh::shape_mesh(item.shape));
            let anchor = (cell + DVec3::splat(0.5)) * CELL;
            groups.entry(key).or_insert_with(|| (anchor, Vec::new())).1.push((index, Member { item, world, mesh }));
        }
        let mut merged_away: HashSet<usize> = HashSet::new();
        let mut merged_items = Vec::new();
        let mut kept = HashSet::new();
        for (key, (anchor, members)) in &mut groups {
            if members.len() < 2 {
                continue;
            }
            // Within the most vertices, in a steady order: see-through shapes farthest from the
            // camera first, so each blends over those behind it.
            members.sort_by_key(|(index, _)| *index);
            if members.first().is_some_and(|(_, m)| m.item.is_transparent()) {
                let eye = frame.camera.origin + frame.camera.position.as_dvec3();
                members.sort_by(|(_, a), (_, b)| b.world.w_axis.truncate().distance_squared(eye).total_cmp(&a.world.w_axis.truncate().distance_squared(eye)));
            }
            let mut vertices = 0usize;
            members.retain(|(_, m)| {
                vertices += m.mesh.positions.len();
                vertices <= MAX_VERTICES
            });
            if members.len() < 2 {
                continue;
            }
            let signature = signature(members, *anchor);
            let mesh = match self.groups.get(key) {
                Some((known, mesh)) if *known == signature => mesh.clone(),
                _ => {
                    let mesh = Arc::new(join(members, *anchor, *key, signature));
                    self.groups.insert(*key, (signature, mesh.clone()));
                    mesh
                }
            };
            kept.insert(*key);
            let Some((_, first)) = members.first() else { continue };
            merged_items.push(DrawItem {
                mesh: Some(mesh),
                part: None,
                model: Mat4::from_translation((*anchor - frame.camera.origin).as_vec3()),
                ..first.item.clone()
            });
            merged_away.extend(members.iter().map(|(index, _)| *index));
        }
        self.groups.retain(|key, _| kept.contains(key));
        if merged_items.is_empty() {
            return None;
        }
        let mut merged = frame.clone();
        merged.items = frame.items.iter().enumerate().filter(|(index, _)| !merged_away.contains(index)).map(|(_, item)| item.clone()).collect();
        merged.items.extend(merged_items);
        Some(merged)
    }
}

/// Whether `item` may be merged: a 3D shape (solid or see-through) not posed by a skeleton nor
/// swayed by the wind, not adding its light, not selected (its outline draws from its own shape).
/// A material graph works out its colour from where the point is in the world and its texture
/// coordinates, which merging keeps, so shapes with one merge as those without do.
fn mergeable(item: &DrawItem, frame: &Frame) -> bool {
    item.skin.is_none()
        && item.sprite.is_none()
        && item.text.is_none()
        && !item.additive
        && item.fade.is_none()
        && item.look.wind == 0.0
        && frame.selected != Some(item.object)
        && !frame.highlighted.contains(&item.object)
        && item.mesh.as_ref().is_none_or(|m| m.skeleton.is_none())
}

/// What shapes must share to merge: how they look (their material graph too, and whether they are
/// see-through), and their cell.
fn group_key(item: &DrawItem, cell: DVec3) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    crate::gpu::texture_key(item).hash(&mut h);
    item.material.as_ref().map(|m| (m.key, m.values_key)).hash(&mut h);
    item.is_transparent().hash(&mut h);
    for v in item.color.to_array().into_iter().chain([item.metallic, item.roughness]).chain(item.uv_rect) {
        v.to_bits().hash(&mut h);
    }
    item.unlit.hash(&mut h);
    format!("{:?}", item.look).hash(&mut h);
    for v in cell.to_array() {
        (v as i64).hash(&mut h);
    }
    h.finish()
}

/// What a group's mesh is made of: each member's object, part and mesh. The GPU keeps a merged
/// mesh's triangles by it and writes only the vertices again when the members just move.
fn makeup(members: &[(usize, Member<'_>)]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for (_, m) in members {
        m.item.object.hash(&mut h);
        m.item.part.hash(&mut h);
        (m.mesh.id, m.mesh.positions.len(), m.mesh.indices.len()).hash(&mut h);
    }
    h.finish()
}

/// Where a group's members are and what they hold: changes when any of them moves or changes.
fn signature(members: &[(usize, Member<'_>)], anchor: DVec3) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    makeup(members).hash(&mut h);
    anchor.to_array().map(f64::to_bits).hash(&mut h);
    for (_, m) in members {
        m.mesh.version.hash(&mut h);
        m.world.to_cols_array().map(f64::to_bits).hash(&mut h);
    }
    h.finish()
}

/// The members' triangles in one mesh, measured from `anchor` in the world.
fn join(members: &[(usize, Member<'_>)], anchor: DVec3, key: u64, signature: u64) -> MeshData {
    let second = members.iter().any(|(_, m)| !m.mesh.uvs2.is_empty());
    let (mut positions, mut normals, mut uvs, mut uvs2, mut colors, mut indices) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (_, Member { item, world, mesh }) in members {
        let mut placed = *world;
        placed.w_axis -= anchor.extend(0.0);
        let placed = placed.as_mat4();
        let turn = Mat3::from_mat4(placed).inverse().transpose();
        let base = positions.len() as u32;
        let count = mesh.positions.len();
        positions.extend(mesh.positions.iter().map(|p| placed.transform_point3(Vec3::from(*p)).to_array()));
        normals.extend((0..count).map(|i| mesh.normals.get(i).map_or(Vec3::Y, |n| (turn * Vec3::from(*n)).normalize_or(Vec3::Y)).to_array()));
        uvs.extend((0..count).map(|i| mesh.uvs.get(i).copied().unwrap_or([0.0; 2])));
        if second {
            uvs2.extend((0..count).map(|i| mesh.uvs2.get(i).or(mesh.uvs.get(i)).copied().unwrap_or([0.0; 2])));
        }
        colors.extend((0..count).map(|i| mesh.colors.get(i).copied().unwrap_or([1.0; 4])));
        let own = match item.part {
            Some((first, count)) => mesh.indices.get(first as usize..(first as usize).saturating_add(count as usize)).unwrap_or(&[]),
            None => &mesh.indices,
        };
        indices.extend(own.iter().filter(|i| (**i as usize) < count).map(|i| base + i));
    }
    let (min, max) = positions.iter().fold(([f32::MAX; 3], [f32::MIN; 3]), |(lo, hi), p| {
        ([lo[0].min(p[0]), lo[1].min(p[1]), lo[2].min(p[2])], [hi[0].max(p[0]), hi[1].max(p[1]), hi[2].max(p[2])])
    });
    let (min, max) = if positions.is_empty() { ([0.0; 3], [0.0; 3]) } else { (min, max) };
    let count = indices.len() as u32;
    MeshData {
        id: MERGED | ((key ^ makeup(members)) & 0x0000_ffff_ffff_fffe),
        positions,
        normals,
        uvs,
        uvs2,
        colors,
        indices,
        min,
        max,
        material: None,
        parts: vec![MeshPart { first: 0, count, material: None }],
        warnings: Vec::new(),
        skeleton: None,
        version: signature,
        morphs: Vec::new(),
        morph_weights: Vec::new(),
        bound_positions: Vec::new(),
        bound_normals: Vec::new(),
        levels: Vec::new(),
        detail_size: 0.0,
    }
}

#[cfg(test)]
mod tests {
    use bayleaf_core::StableId;
    use bayleaf_core::math::Vec3;
    use bayleaf_scene::Scene;
    use serde_json::json;

    use super::*;
    use crate::extract::{CameraView, Effects, FrameOptions, ShadowSettings, extract};

    const OPTIONS: FrameOptions = FrameOptions { show_grid: false, selected: None, time: 0.0, shadows: ShadowSettings::DEFAULT, effects: Effects::DEFAULT };

    fn shape(scene: &mut Scene, shape: &str, color: [f32; 4], still: bool, position: [f64; 3]) -> StableId {
        let id = scene.create_object(None, shape).unwrap();
        scene.add_component(id, "mesh").unwrap();
        let model = bayleaf_scene::components::Shape::named(shape).unwrap().model();
        scene.set_component(id, "mesh", json!({"model": model, "color": color, "metallic": 0, "roughness": 0.5, "still": still})).unwrap();
        scene.set_component(id, "transform", json!({"position": position, "rotation": [0, 30, 0], "scale": [1, 2, 1]})).unwrap();
        id
    }

    fn camera(at: Vec3) -> CameraView {
        CameraView::look_at_world(at.as_dvec3(), DVec3::ZERO, 60.0, 1.0)
    }

    fn triangles(items: &[DrawItem]) -> usize {
        items.iter().map(|i| i.mesh.clone().unwrap_or_else(|| crate::mesh::shape_mesh(i.shape)).indices.len() / 3).sum()
    }

    #[test]
    fn still_shapes_that_look_alike_merge_into_one_mesh_and_the_rest_stay_apart() {
        let grey = [0.8, 0.8, 0.8, 1.0];
        let mut scene = Scene::new();
        for (kind, x) in [("cube", 8.0), ("sphere", 10.0), ("plane", 12.0)] {
            shape(&mut scene, kind, grey, true, [x, 0.0, 0.0]);
        }
        let moving = shape(&mut scene, "cube", grey, false, [10.0, 0.0, 3.0]);
        let red = shape(&mut scene, "cube", [1.0, 0.0, 0.0, 1.0], true, [10.0, 0.0, -3.0]);
        let far = shape(&mut scene, "cube", grey, true, [100.0, 0.0, 0.0]);
        let frame = extract(&scene, camera(Vec3::new(0.0, 5.0, 10.0)), OPTIONS);
        let merged = Merger::new().merge(&frame).expect("three alike merge");
        assert_eq!(merged.items.len(), frame.items.len() - 2, "three shapes became one");
        assert_eq!(triangles(&merged.items), triangles(&frame.items), "with every triangle");
        for apart in [moving, red, far] {
            assert!(merged.items.iter().any(|i| i.object == apart && i.part.is_none() && i.mesh.is_none()), "{apart:?} draws on its own");
        }
        // The frame's own items are as they were, for picking.
        assert_eq!(frame.items.len(), 6);
    }

    #[test]
    fn a_merged_mesh_lies_where_its_shapes_are_and_is_kept_while_only_the_camera_moves() {
        let mut scene = Scene::new();
        let cube = shape(&mut scene, "cube", [1.0; 4], true, [11.0, 0.5, 0.0]);
        shape(&mut scene, "sphere", [1.0; 4], true, [9.0, 0.0, 0.0]);
        let mut merger = Merger::new();
        let first = extract(&scene, camera(Vec3::new(0.0, 5.0, 10.0)), OPTIONS);
        let a = merger.merge(&first).unwrap();
        let mesh_of = |frame: &Frame| frame.items.iter().find_map(|i| i.mesh.clone().filter(|m| m.id >> 48 == 0x5711).map(|m| (m, i.model))).unwrap();
        let (mesh, model) = mesh_of(&a);
        // The cube's first corner, where the cube's own item puts it.
        let own = first.items.iter().find(|i| i.object == cube).unwrap();
        let corner = Vec3::from(crate::mesh::shape_mesh(own.shape).positions[0]);
        let expected = own.model.transform_point3(corner);
        let found = mesh.positions.iter().map(|p| model.transform_point3(Vec3::from(*p))).any(|p| p.distance(expected) < 1e-4);
        assert!(found, "the merged mesh holds the cube's corner at {expected}");
        // The camera elsewhere: the same mesh, placed for the new view.
        let b = merger.merge(&extract(&scene, camera(Vec3::new(30.0, 2.0, -7.0)), OPTIONS)).unwrap();
        assert!(Arc::ptr_eq(&mesh, &mesh_of(&b).0), "kept while only the camera moves");
        // A shape moved: made again, under the same id (its triangles are the same), a new version.
        scene.set_component(cube, "transform", json!({"position": [11.5, 0.5, 0.0], "rotation": [0, 0, 0], "scale": [1, 1, 1]})).unwrap();
        let c = merger.merge(&extract(&scene, camera(Vec3::new(0.0, 5.0, 10.0)), OPTIONS)).unwrap();
        let moved = mesh_of(&c).0;
        assert!(!Arc::ptr_eq(&mesh, &moved) && moved.id == mesh.id && moved.version != mesh.version);
    }

    fn material(key: u64, transparent: bool) -> Arc<crate::material::CompiledMaterial> {
        Arc::new(crate::material::CompiledMaterial {
            textures: Vec::new(),
            surface: String::new(),
            key,
            transparent,
            animated: false,
            outline: None,
            lights: false,
            values: Vec::new(),
            values_key: 0,
            roughness: None,
            properties: Vec::new(),
        })
    }

    #[test]
    fn still_shapes_with_one_material_graph_merge_and_those_with_another_stay_apart() {
        let grey = [0.8, 0.8, 0.8, 1.0];
        let mut scene = Scene::new();
        let ids: Vec<StableId> = [8.0, 10.0, 12.0, 14.0].iter().map(|x| shape(&mut scene, "cube", grey, true, [*x, 0.0, 0.0])).collect();
        let mut frame = extract(&scene, camera(Vec3::new(0.0, 5.0, 10.0)), OPTIONS);
        for item in &mut frame.items {
            // The first three share a graph, the last has its own.
            item.material = Some(material(if item.object == ids[3] { 2 } else { 1 }, false));
        }
        let merged = Merger::new().merge(&frame).expect("three with one graph merge");
        assert_eq!(merged.items.len(), 2, "the three became one, the other stays");
        let joined = merged.items.iter().find(|i| i.mesh.as_ref().is_some_and(|m| is_merged(m.id))).unwrap();
        assert_eq!(joined.material.as_ref().map(|m| m.key), Some(1), "drawn with their graph");
        assert!(merged.items.iter().any(|i| i.object == ids[3] && i.mesh.is_none()), "the one with another graph draws on its own");
    }

    #[test]
    fn see_through_shapes_merge_farthest_from_the_camera_first_and_again_when_it_goes_round() {
        let glass = [0.5, 0.7, 1.0, 0.4];
        let mut scene = Scene::new();
        let near_one = shape(&mut scene, "cube", glass, true, [10.0, 0.0, 6.0]);
        shape(&mut scene, "cube", glass, true, [10.0, 0.0, 3.0]);
        let far_one = shape(&mut scene, "cube", glass, true, [10.0, 0.0, 0.0]);
        // A solid shape alike in all else stays apart from the see-through ones.
        let solid = shape(&mut scene, "cube", [0.5, 0.7, 1.0, 1.0], true, [12.0, 0.0, 3.0]);
        let mut merger = Merger::new();
        // The middle of the first and the last triangles of the merged mesh, in the frame.
        let ends = |frame: &Frame| {
            let item = frame.items.iter().find(|i| i.mesh.as_ref().is_some_and(|m| is_merged(m.id))).unwrap();
            let mesh = item.mesh.clone().unwrap();
            let middle = |t: &[u32]| t.iter().map(|i| item.model.transform_point3(Vec3::from(mesh.positions[*i as usize]))).sum::<Vec3>() / 3.0;
            let n = mesh.indices.len();
            (middle(&mesh.indices[..3]), middle(&mesh.indices[n - 3..]), mesh.id)
        };
        let from_front = extract(&scene, camera(Vec3::new(10.0, 2.0, 20.0)), OPTIONS);
        let merged = merger.merge(&from_front).expect("three see-through cubes merge");
        assert!(merged.items.iter().any(|i| i.object == solid && i.mesh.is_none()), "the solid one draws on its own");
        let (first, last, id) = ends(&merged);
        let eye = merged.camera.position;
        assert!(first.distance(eye) > last.distance(eye), "the farthest cube's triangles come first: {first} then {last}");
        let own = |id: StableId| from_front.items.iter().find(|i| i.object == id).unwrap().model.w_axis.truncate();
        assert!(first.distance(own(far_one)) < 1.0 && last.distance(own(near_one)) < 1.0, "far cube first, near cube last");
        // From behind, the other way round, in a mesh of its own.
        let from_back = merger.merge(&extract(&scene, camera(Vec3::new(10.0, 2.0, -20.0)), OPTIONS)).unwrap();
        let (first, last, other) = ends(&from_back);
        let eye = from_back.camera.position;
        assert!(first.distance(eye) > last.distance(eye) && other != id, "seen from behind, the near cube is now first");
    }

    #[test]
    fn the_selected_shape_is_left_out_so_its_outline_draws() {
        let mut scene = Scene::new();
        let picked = shape(&mut scene, "cube", [1.0; 4], true, [10.0, 0.0, 0.0]);
        shape(&mut scene, "sphere", [1.0; 4], true, [12.0, 0.0, 0.0]);
        shape(&mut scene, "plane", [1.0; 4], true, [8.0, 0.0, 0.0]);
        let options = FrameOptions { selected: Some(picked), ..OPTIONS };
        let merged = Merger::new().merge(&extract(&scene, camera(Vec3::new(0.0, 5.0, 10.0)), options)).unwrap();
        assert!(merged.items.iter().any(|i| i.object == picked && i.mesh.is_none()));
        assert_eq!(merged.items.len(), 2);
    }
}

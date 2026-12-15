//! Decals: an image laid onto the surfaces inside a box. The triangles of the still shapes the box
//! holds are cut to it on the CPU and drawn again a hair above themselves, with the decal's image
//! cast onto them along the box's forward (-Z) axis, so they take the light where they lie like
//! any surface, on every renderer.
//!
//! The cut triangles of each decal are kept and made again only when the decal, or a shape it
//! lies on, moves or changes; they keep one model id a decal, so the GPU writes over them in place.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use bayleaf_assets::MeshData;
use bayleaf_core::StableId;
use bayleaf_core::math::{DMat4, Mat3, Mat4, Vec3, Vec4};
use bayleaf_scene::components::{Decal, Shape};

use crate::extract::{AssetSource, CameraView, DrawItem, Look, WHOLE_IMAGE};

/// How far above the surfaces a decal lies, in world units, so it is not hidden in them.
const LIFT: f32 = 0.002;
/// Most triangles one decal cuts; the rest of its box stays bare.
pub const MAX_TRIANGLES: usize = 20_000;
/// Surfaces at least this square to the decal's axis show it fully; it fades out toward
/// [`EDGE_FACING`], past which it is left out.
const FULL_FACING: f32 = 0.4;
const EDGE_FACING: f32 = 0.05;
/// Decals whose cut triangles are kept between frames, at most.
const KEPT: usize = 1024;

/// A decal to lay on the frame's shapes: its object, where it is in the world and the component.
pub struct Placed<'a> {
    pub id: StableId,
    pub world: DMat4,
    pub decal: &'a Decal,
}

/// The cut triangles kept for each decal: what they were cut from (a hash), and them.
type Kept = HashMap<StableId, (u64, Arc<MeshData>)>;

fn kept() -> &'static Mutex<Kept> {
    static KEPT_DECALS: std::sync::OnceLock<Mutex<Kept>> = std::sync::OnceLock::new();
    KEPT_DECALS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The decals as items laid over `items` (the frame's shapes so far), each shape found in `worlds`
/// by its object's place in the world.
pub fn items(decals: &[Placed<'_>], items: &[DrawItem], worlds: &HashMap<StableId, DMat4>, camera: &CameraView, assets: &mut dyn AssetSource) -> Vec<DrawItem> {
    let mut out = Vec::new();
    for placed in decals {
        let (scale, rotation, translation) = placed.world.to_scale_rotation_translation();
        let frame = DMat4::from_rotation_translation(rotation, translation);
        let half = Vec3::from(placed.decal.size) * scale.abs().as_vec3() * 0.5;
        if !half.is_finite() || half.min_element() <= 0.0 {
            continue;
        }
        let to_decal = frame.inverse();
        // The shapes whose bounds meet the box, each in the decal's space.
        let mut targets = Vec::new();
        for item in items.iter().filter(|i| receives(i)) {
            let Some(world) = worlds.get(&item.object) else { continue };
            let relative = (to_decal * *world).as_mat4();
            let mesh = item.mesh.clone().unwrap_or_else(|| crate::mesh::shape_mesh(item.shape));
            if overlaps(&mesh, relative, half) {
                targets.push(Target { relative, mesh, part: item.part });
            }
        }
        let hash = {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            half.to_array().map(f32::to_bits).hash(&mut h);
            for Target { relative, mesh, part } in &targets {
                relative.to_cols_array().map(f32::to_bits).hash(&mut h);
                (mesh.id, mesh.version, part).hash(&mut h);
            }
            h.finish() | 1
        };
        let mesh = {
            let mut kept = kept().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            match kept.get(&placed.id).filter(|(was, _)| *was == hash) {
                Some((_, mesh)) => mesh.clone(),
                None => {
                    let mesh = Arc::new(cut(placed.id, hash, &targets, half));
                    if kept.len() >= KEPT {
                        kept.clear();
                    }
                    kept.insert(placed.id, (hash, mesh.clone()));
                    mesh
                }
            }
        };
        if mesh.indices.is_empty() {
            continue;
        }
        let decal = placed.decal;
        let image = if decal.image.is_empty() { None } else { assets.image(&decal.image) };
        out.push(DrawItem {
            object: placed.id,
            shape: Shape::Quad,
            model: camera.relative(frame),
            color: Vec4::from(decal.color),
            metallic: 0.0,
            roughness: decal.roughness,
            unlit: false,
            material: None,
            mesh: Some(mesh),
            textures: vec![image],
            part: None,
            additive: false,
            look: Look { alpha: Some(bayleaf_assets::AlphaMode::Blend), ..Look::PLAIN },
            uv_rect: WHOLE_IMAGE,
            skin: None,
            sprite: None,
            fade: None,
            text: None,
        });
    }
    out
}

/// Whether a decal lies on `item`: a still, solid 3D shape.
fn receives(item: &DrawItem) -> bool {
    item.sprite.is_none() && item.text.is_none() && item.skin.is_none() && !item.additive && !item.is_transparent()
}

/// Whether `mesh`'s bounds, placed by `relative`, meet the box of half-size `half` about the origin.
fn overlaps(mesh: &MeshData, relative: Mat4, half: Vec3) -> bool {
    let (lo, hi) = (Vec3::from(mesh.min), Vec3::from(mesh.max));
    if !(lo.is_finite() && hi.is_finite()) || lo.cmpgt(hi).any() {
        return false;
    }
    let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for i in 0..8 {
        let corner = Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z });
        let p = relative.transform_point3(corner);
        min = min.min(p);
        max = max.max(p);
    }
    min.cmple(half).all() && max.cmpge(-half).all()
}

/// A shape a decal may lie on: where it is in the decal's space, its triangles, and the part of
/// them it draws (first index, count).
struct Target {
    relative: Mat4,
    mesh: Arc<MeshData>,
    part: Option<(u32, u32)>,
}

/// A corner of a triangle being cut: where it is and which way the surface there faces.
#[derive(Clone, Copy)]
struct Corner {
    position: Vec3,
    normal: Vec3,
}

/// The triangles of `targets` inside the box, lifted off them, with the decal's texture
/// coordinates and how much of it shows (vertex alpha).
fn cut(id: StableId, hash: u64, targets: &[Target], half: Vec3) -> MeshData {
    let (mut positions, mut normals, mut uvs, mut colors) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    'targets: for Target { relative, mesh, part } in targets {
        let turn = Mat3::from_mat4(*relative).inverse().transpose();
        let indices = match part {
            Some((first, count)) => mesh.indices.get(*first as usize..(*first as usize).saturating_add(*count as usize)).unwrap_or(&[]),
            None => &mesh.indices,
        };
        for triangle in indices.as_chunks::<3>().0 {
            let corner = |i: u32| -> Option<Corner> {
                let position = relative.transform_point3(Vec3::from(*mesh.positions.get(i as usize)?));
                let normal = mesh.normals.get(i as usize).map_or(Vec3::Z, |n| (turn * Vec3::from(*n)).normalize_or(Vec3::Z));
                Some(Corner { position, normal })
            };
            let (Some(a), Some(b), Some(c)) = (corner(triangle[0]), corner(triangle[1]), corner(triangle[2])) else { continue };
            // Only the side turned toward the decal (+Z, back toward where it is cast from).
            let face = (b.position - a.position).cross(c.position - a.position).normalize_or_zero();
            let face = if turn.determinant() < 0.0 { -face } else { face };
            if face.z <= EDGE_FACING {
                continue;
            }
            let mut polygon = vec![a, b, c];
            for axis in 0..3 {
                for sign in [1.0f32, -1.0] {
                    polygon = clip(&polygon, axis, sign, half[axis]);
                    if polygon.len() < 3 {
                        break;
                    }
                }
            }
            if polygon.len() < 3 {
                continue;
            }
            for i in 1..polygon.len() - 1 {
                if positions.len() / 3 >= MAX_TRIANGLES {
                    break 'targets;
                }
                for corner in [polygon[0], polygon[i], polygon[i + 1]] {
                    let p = corner.position + face * LIFT;
                    positions.push(p.to_array());
                    normals.push(corner.normal.to_array());
                    uvs.push([p.x / (2.0 * half.x) + 0.5, 0.5 - p.y / (2.0 * half.y)]);
                    let t = ((corner.normal.z.min(face.z) - EDGE_FACING) / (FULL_FACING - EDGE_FACING)).clamp(0.0, 1.0);
                    colors.push([1.0, 1.0, 1.0, t * t * (3.0 - 2.0 * t)]);
                }
            }
        }
    }
    let count = positions.len() as u32;
    let (min, max) = positions.iter().fold(([f32::MAX; 3], [f32::MIN; 3]), |(lo, hi), p| {
        ([lo[0].min(p[0]), lo[1].min(p[1]), lo[2].min(p[2])], [hi[0].max(p[0]), hi[1].max(p[1]), hi[2].max(p[2])])
    });
    let (min, max) = if count == 0 { ([0.0; 3], [0.0; 3]) } else { (min, max) };
    MeshData {
        id: mesh_id(id),
        positions,
        normals,
        uvs,
        uvs2: Vec::new(),
        colors,
        indices: (0..count).collect(),
        min,
        max,
        material: None,
        parts: vec![bayleaf_assets::MeshPart { first: 0, count, material: None }],
        warnings: Vec::new(),
        skeleton: None,
        version: hash,
        morphs: Vec::new(),
        morph_weights: Vec::new(),
        bound_positions: Vec::new(),
        bound_normals: Vec::new(),
        levels: Vec::new(),
        detail_size: 0.0,
    }
}

/// The model id a decal's triangles keep, apart from the ids of model files.
fn mesh_id(id: StableId) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut h);
    0xdeca_0000_0000_0000 | (h.finish() & 0x0000_ffff_ffff_fffe)
}

/// The part of `polygon` on the inner side of the plane where coordinate `axis` is `sign * limit`.
fn clip(polygon: &[Corner], axis: usize, sign: f32, limit: f32) -> Vec<Corner> {
    let inside = |c: &Corner| sign * c.position[axis] <= limit;
    let mut out = Vec::with_capacity(polygon.len() + 1);
    for (i, current) in polygon.iter().enumerate() {
        let previous = &polygon[(i + polygon.len() - 1) % polygon.len()];
        if inside(current) != inside(previous) {
            let (from, to) = (sign * previous.position[axis], sign * current.position[axis]);
            let t = ((limit - from) / (to - from)).clamp(0.0, 1.0);
            out.push(Corner { position: previous.position.lerp(current.position, t), normal: previous.normal.lerp(current.normal, t).normalize_or(Vec3::Z) });
        }
        if inside(current) {
            out.push(*current);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floor_and_decal(decal_at: [f64; 3], turned_down: bool) -> (Vec<DrawItem>, HashMap<StableId, DMat4>, DMat4) {
        let floor = StableId::from_u128(1);
        let world = DMat4::from_scale(bayleaf_core::math::DVec3::new(10.0, 1.0, 10.0));
        let item = DrawItem {
            object: floor,
            shape: Shape::Plane,
            model: world.as_mat4(),
            color: Vec4::ONE,
            metallic: 0.0,
            roughness: 1.0,
            unlit: false,
            material: None,
            mesh: None,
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
        let pitch = if turned_down { -std::f64::consts::FRAC_PI_2 } else { std::f64::consts::FRAC_PI_2 };
        let decal = DMat4::from_rotation_translation(bayleaf_core::math::DQuat::from_rotation_x(pitch), decal_at.into());
        (vec![item], HashMap::from([(floor, world)]), decal)
    }

    fn laid(items: &[DrawItem], worlds: &HashMap<StableId, DMat4>, world: DMat4, id: u128) -> Option<Arc<MeshData>> {
        let decal = Decal { size: [2.0, 2.0, 1.0], ..Decal::default() };
        let placed = [Placed { id: StableId::from_u128(id), world, decal: &decal }];
        let camera = CameraView::look_at(Vec3::new(0.0, 5.0, 5.0), Vec3::ZERO, 60.0, 1.0);
        let mut none = crate::extract::NoAssets;
        super::items(&placed, items, worlds, &camera, &mut none).into_iter().next().and_then(|item| item.mesh)
    }

    #[test]
    fn a_decal_cast_down_onto_a_floor_covers_its_box_there_and_no_more() {
        let (items, worlds, world) = floor_and_decal([1.0, 0.2, 0.0], true);
        let mesh = laid(&items, &worlds, world, 10).expect("the decal lies on the floor");
        let area: f32 = mesh
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .map(|[a, b, c]| (Vec3::from(*b) - Vec3::from(*a)).cross(Vec3::from(*c) - Vec3::from(*a)).length() * 0.5)
            .sum();
        assert!((area - 4.0).abs() < 0.01, "a 2 by 2 decal covers 4 square units of the floor: {area}");
        assert!(mesh.uvs.iter().all(|uv| uv.iter().all(|t| (-1e-4..=1.0001).contains(t))), "its image spans the box once");
        // In the decal's space the floor lies 0.2 ahead (-Z); the decal a hair above it, toward the decal.
        assert!(mesh.positions.iter().all(|p| p[2] > -0.2 && p[2] < -0.19), "{:?}", mesh.positions.first());
    }

    #[test]
    fn a_decal_cast_up_at_a_floor_s_underside_or_out_of_reach_lays_nothing() {
        let (items, worlds, world) = floor_and_decal([0.0, 0.2, 0.0], false);
        assert!(laid(&items, &worlds, world, 11).is_none(), "the floor's top is turned away from a decal cast upward");
        let (items, worlds, world) = floor_and_decal([0.0, 3.0, 0.0], true);
        assert!(laid(&items, &worlds, world, 12).is_none(), "the floor is out of the box's reach");
    }

    #[test]
    fn the_cut_triangles_are_kept_until_the_decal_or_its_surface_moves() {
        let (items, worlds, world) = floor_and_decal([0.0, 0.2, 0.0], true);
        let first = laid(&items, &worlds, world, 13).unwrap();
        let again = laid(&items, &worlds, world, 13).unwrap();
        assert!(Arc::ptr_eq(&first, &again), "the same triangles while nothing moves");
        let moved = laid(&items, &worlds, DMat4::from_translation(bayleaf_core::math::DVec3::X) * world, 13).unwrap();
        assert!(!Arc::ptr_eq(&first, &moved) && moved.id == first.id && moved.version != first.version, "cut again under the same model id");
    }
}

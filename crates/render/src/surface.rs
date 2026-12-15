//! The drawn shapes' surfaces and corners, triangle by triangle: where a ray meets them and which
//! way the surface faces there, the corners (vertices) of a shape, and the box around a group of
//! shapes. The editor lays dragged objects on surfaces and snaps corners together with them; the
//! engine aligns and spreads objects by their boxes.
//!
//! Points are in the frame's space (measured from its camera's origin), as the items' matrices are.

use bayleaf_core::StableId;
use bayleaf_core::math::{Mat3, Vec3};

use crate::extract::{DrawItem, Ray, hit_box};

/// Where a ray meets a surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceHit {
    pub object: StableId,
    /// In the frame's space.
    pub point: Vec3,
    /// Which way the surface faces there, toward where the ray came from; unit length.
    pub normal: Vec3,
    /// How far along the ray, in lengths of its direction.
    pub along: f32,
}

/// Most corners of one item [`corners`] gives; a larger mesh gives its box's corners instead.
pub const MOST_CORNERS: usize = 200_000;

/// The positions and the triangles (three indices each) an item draws, in its own space: its
/// model's, or its built-in shape's.
fn geometry(item: &DrawItem) -> (std::sync::Arc<bayleaf_assets::MeshData>, std::ops::Range<usize>) {
    let mesh = item.mesh.clone().unwrap_or_else(|| crate::mesh::shape_mesh(item.shape));
    let count = mesh.indices.len();
    let range = match item.part {
        Some((first, n)) => (first as usize).min(count)..(first as usize).saturating_add(n as usize).min(count),
        None => 0..count,
    };
    (mesh, range)
}

/// The nearest surface of `items` that `ray` meets, leaving out the objects `skip` says. Text and
/// particles (items without triangles worth landing on) are left out too.
pub fn surface_hit(items: &[DrawItem], ray: Ray, skip: &dyn Fn(StableId) -> bool) -> Option<SurfaceHit> {
    let mut best: Option<SurfaceHit> = None;
    for item in items.iter().filter(|i| i.text.is_none() && !skip(i.object)) {
        let inverse = item.model.inverse();
        if !inverse.is_finite() {
            continue;
        }
        let local = Ray { origin: inverse.transform_point3(ray.origin), direction: inverse.transform_vector3(ray.direction) };
        // The box around it first: most items are missed there.
        let (lo, hi) = item.local_bounds();
        let center = (lo + hi) * 0.5;
        let half = (hi - lo) * 0.5 + Vec3::splat(1e-4);
        let Some(near) = hit_box(Ray { origin: local.origin - center, direction: local.direction }, half) else { continue };
        if best.is_some_and(|b| near > b.along) {
            continue;
        }
        let (mesh, range) = geometry(item);
        let corner = |i: u32| mesh.positions.get(i as usize).map(|p| Vec3::from(*p));
        for t in mesh.indices[range].as_chunks::<3>().0 {
            let (Some(a), Some(b), Some(c)) = (corner(t[0]), corner(t[1]), corner(t[2])) else { continue };
            let Some(along) = hit_triangle(local, a, b, c) else { continue };
            if best.is_some_and(|b| along >= b.along) {
                continue;
            }
            // Normals turn by the inverse transpose of the item's matrix.
            let across = (b - a).cross(c - a);
            let mut normal = (Mat3::from_mat4(inverse).transpose() * across).normalize_or_zero();
            if normal == Vec3::ZERO {
                continue;
            }
            if normal.dot(ray.direction) > 0.0 {
                normal = -normal;
            }
            best = Some(SurfaceHit { object: item.object, point: ray.origin + ray.direction * along, normal, along });
        }
    }
    best
}

/// How far along `ray` it meets the triangle `a b c` (either side), if it does in front of its
/// origin (Möller and Trumbore 1997, "Fast, Minimum Storage Ray/Triangle Intersection").
fn hit_triangle(ray: Ray, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    let (e1, e2) = (b - a, c - a);
    let p = ray.direction.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let s = ray.origin - a;
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = ray.direction.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q) * inv;
    (t >= 0.0 && t.is_finite()).then_some(t)
}

/// The corners (vertices) of the part of its mesh an item draws, in the frame's space; for a mesh
/// of more than [`MOST_CORNERS`], the corners of the box around it.
pub fn corners(item: &DrawItem) -> Vec<Vec3> {
    let (mesh, range) = geometry(item);
    if mesh.positions.len() > MOST_CORNERS {
        let (lo, hi) = item.local_bounds();
        return (0..8)
            .map(|i| {
                item.model.transform_point3(Vec3::new(
                    if i & 1 == 0 { lo.x } else { hi.x },
                    if i & 2 == 0 { lo.y } else { hi.y },
                    if i & 4 == 0 { lo.z } else { hi.z },
                ))
            })
            .collect();
    }
    let mut used: Vec<u32> = mesh.indices[range].to_vec();
    used.sort_unstable();
    used.dedup();
    used.into_iter().filter_map(|i| mesh.positions.get(i as usize)).map(|p| item.model.transform_point3(Vec3::from(*p))).collect()
}

/// The box around `items`' shapes in the frame's space (by each item's own box), as its lowest
/// and highest corners; `None` without items.
pub fn items_box<'a>(items: impl IntoIterator<Item = &'a DrawItem>) -> Option<(Vec3, Vec3)> {
    let mut found: Option<(Vec3, Vec3)> = None;
    for item in items {
        let (lo, hi) = item.local_bounds();
        for i in 0..8 {
            let local = Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z });
            let p = item.model.transform_point3(local);
            if !p.is_finite() {
                continue;
            }
            found = Some(found.map_or((p, p), |(a, b)| (a.min(p), b.max(p))));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CameraView, Effects, FrameOptions, ShadowSettings, extract};
    use bayleaf_scene::Scene;
    use serde_json::json;

    const OPTIONS: FrameOptions = FrameOptions { show_grid: false, selected: None, time: 0.0, shadows: ShadowSettings::DEFAULT, effects: Effects::DEFAULT };

    fn cube(scene: &mut Scene, position: [f32; 3], rotation: [f32; 3], scale: [f32; 3]) -> StableId {
        let id = scene.create_object(None, "Cube").unwrap();
        scene.add_component(id, "mesh").unwrap();
        scene.set_component(id, "mesh", json!({"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5})).unwrap();
        scene.set_component(id, "transform", json!({"position": position, "rotation": rotation, "scale": scale})).unwrap();
        id
    }

    #[test]
    fn a_ray_meets_the_nearest_surface_facing_back_along_it_and_skips_what_it_is_told() {
        let mut scene = Scene::new();
        let near = cube(&mut scene, [0.0, 0.0, 0.0], [0.0, 0.0, 45.0], [1.0, 1.0, 1.0]);
        let far = cube(&mut scene, [0.0, 0.0, -5.0], [0.0; 3], [4.0, 4.0, 1.0]);
        let frame = extract(&scene, CameraView::look_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 50.0, 1.0), OPTIONS);
        // Down from above, onto the turned cube's top edge: the hit is on a slanted face.
        let down = Ray { origin: frame.camera.position + Vec3::new(0.3, 5.0, -5.0), direction: Vec3::NEG_Y };
        let hit = surface_hit(&frame.items, down, &|_| false).unwrap();
        assert_eq!(hit.object, near);
        assert!(hit.normal.y > 0.5 && hit.normal.x.abs() > 0.5, "a face turned by 45 degrees faces up and sideways: {:?}", hit.normal);
        assert!((hit.normal.length() - 1.0).abs() < 1e-4);
        // Straight at both along z: the near one first, the far one when the near is skipped.
        let ahead = Ray { origin: frame.camera.position, direction: Vec3::NEG_Z };
        assert_eq!(surface_hit(&frame.items, ahead, &|_| false).map(|h| h.object), Some(near));
        let behind = surface_hit(&frame.items, ahead, &|id| id == near).unwrap();
        assert_eq!(behind.object, far);
        assert!(behind.normal.z > 0.99, "its face toward the ray: {:?}", behind.normal);
        let at = behind.point + frame.camera.origin.as_vec3();
        assert!((at.z - -4.5).abs() < 1e-3, "on the far cube's front face: {at:?}");
    }

    #[test]
    fn a_shape_s_corners_and_box_follow_where_it_is_placed() {
        let mut scene = Scene::new();
        cube(&mut scene, [10.0, 0.0, 0.0], [0.0; 3], [2.0, 1.0, 1.0]);
        let frame = extract(&scene, CameraView::look_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 50.0, 1.0), OPTIONS);
        let origin = frame.camera.origin.as_vec3();
        let corners: Vec<Vec3> = corners(&frame.items[0]).into_iter().map(|c| c + origin).collect();
        assert!(corners.iter().any(|c| (*c - Vec3::new(11.0, 0.5, 0.5)).length() < 1e-4), "a corner of the stretched cube: {corners:?}");
        let (lo, hi) = items_box(&frame.items).unwrap();
        assert!(((lo + origin) - Vec3::new(9.0, -0.5, -0.5)).length() < 1e-4 && ((hi + origin) - Vec3::new(11.0, 0.5, 0.5)).length() < 1e-4);
    }
}

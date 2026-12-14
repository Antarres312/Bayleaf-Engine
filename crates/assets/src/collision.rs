//! A model as a collider sees it: its triangles as they are, or the smallest convex shape around
//! its points. Physics and scripts' rays both take these, so they meet the same shape.

use std::collections::HashMap;
use std::sync::Arc;

/// The shapes Mesh and Convex Colliders take from models, by `Collider::model_key`.
pub type ColliderModels = HashMap<String, Arc<ColliderMesh>>;

/// Most triangles a collider takes from a model: a larger model is refused rather than slowing
/// every step down.
pub const MAX_TRIANGLES: usize = 200_000;

/// Triangles in the model's own space (after its import scale and axes), and the shape rays meet.
#[derive(Clone, Debug)]
pub struct ColliderMesh {
    pub positions: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
    /// Smallest and largest corner of the box around every position.
    pub min: [f32; 3],
    pub max: [f32; 3],
    shape: Solid,
}

/// What a ray meets: the triangles, sorted into boxes so a ray skips most of them, or the
/// convex shape, solid inside as physics takes it.
#[derive(Clone, Debug)]
enum Solid {
    Surface(parry3d::shape::TriMesh),
    Convex(parry3d::shape::ConvexPolyhedron),
}

fn vector(p: [f32; 3]) -> parry3d::math::Vector {
    parry3d::math::Vector::new(p[0], p[1], p[2])
}

/// The model's points and triangles, checked: there are triangles, not too many, each naming
/// points it has, all of them finite.
fn checked(positions: &[[f32; 3]], triangles: &[[u32; 3]]) -> Result<(), String> {
    if triangles.is_empty() {
        return Err("the model has no triangles".to_owned());
    }
    if triangles.len() > MAX_TRIANGLES {
        return Err(format!("the model has {} triangles; a collider takes at most {MAX_TRIANGLES}", triangles.len()));
    }
    if !positions.iter().flatten().all(|v| v.is_finite()) {
        return Err("the model has points that are not finite".to_owned());
    }
    if triangles.iter().flatten().any(|i| *i as usize >= positions.len()) {
        return Err("the model's triangles name points it does not have".to_owned());
    }
    Ok(())
}

impl ColliderMesh {
    fn new(positions: Vec<[f32; 3]>, triangles: Vec<[u32; 3]>, shape: Solid) -> Self {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for p in &positions {
            for axis in 0..3 {
                min[axis] = min[axis].min(p[axis]);
                max[axis] = max[axis].max(p[axis]);
            }
        }
        Self { positions, triangles, min, max, shape }
    }

    /// A model's triangles as they are (`indices`, three a triangle, into `positions`).
    pub fn surface(positions: &[[f32; 3]], indices: &[u32]) -> Result<Arc<Self>, String> {
        let triangles = indices.as_chunks::<3>().0.to_vec();
        checked(positions, &triangles)?;
        let mesh = parry3d::shape::TriMesh::new(positions.iter().copied().map(vector).collect(), triangles.clone())
            .map_err(|e| format!("the model's triangles make no surface: {e}"))?;
        Ok(Arc::new(Self::new(positions.to_vec(), triangles, Solid::Surface(mesh))))
    }

    /// The smallest convex shape around a model's points.
    pub fn convex(positions: &[[f32; 3]]) -> Result<Arc<Self>, String> {
        if positions.len() > 3 * MAX_TRIANGLES {
            return Err(format!("the model has {} points; a collider takes at most {}", positions.len(), 3 * MAX_TRIANGLES));
        }
        if !positions.iter().flatten().all(|v| v.is_finite()) {
            return Err("the model has points that are not finite".to_owned());
        }
        let points: Vec<parry3d::math::Vector> = positions.iter().copied().map(vector).collect();
        let (hull, triangles) = parry3d::transformation::try_convex_hull(&points).map_err(|e| format!("the model has no convex shape around it: {e:?}"))?;
        let corners: Vec<[f32; 3]> = hull.iter().map(|p| [p.x, p.y, p.z]).collect();
        checked(&corners, &triangles)?;
        // A flat model's hull has two sides and nothing between them, which physics cannot use.
        let point = |i: u32| corners.get(i as usize).map_or([0.0; 3], |p| p.map(f64::from));
        let volume: f64 = triangles.iter().map(|[a, b, c]| dot(point(*a), cross(point(*b), point(*c))) / 6.0).sum();
        let size = (0..3)
            .map(|axis| {
                corners.iter().map(|p| f64::from(p[axis])).fold(f64::NEG_INFINITY, f64::max)
                    - corners.iter().map(|p| f64::from(p[axis])).fold(f64::INFINITY, f64::min)
            })
            .fold(0.0, f64::max);
        if volume.abs() <= size.powi(3) * 1e-9 {
            return Err("the model is flat: there is no convex shape around it".to_owned());
        }
        let solid = parry3d::shape::ConvexPolyhedron::from_convex_hull(&hull).ok_or_else(|| "the model has no convex shape around it".to_owned())?;
        Ok(Arc::new(Self::new(corners, triangles, Solid::Convex(solid))))
    }

    /// The nearest place along a ray (in the mesh's space) where it meets the shape, as a multiple
    /// of `direction`: a triangle from either side, or the convex shape, 0 from inside it; `None`
    /// when it misses.
    pub fn ray(&self, origin: [f64; 3], direction: [f64; 3]) -> Option<f64> {
        use parry3d::query::RayCast;
        let narrow = |v: [f64; 3]| vector(v.map(|x| x as f32));
        let ray = parry3d::query::Ray::new(narrow(origin), narrow(direction));
        let t = match &self.shape {
            Solid::Surface(mesh) => mesh.cast_local_ray(&ray, f32::MAX, true),
            Solid::Convex(hull) => hull.cast_local_ray(&ray, f32::MAX, true),
        }?;
        Some(f64::from(t))
    }

    /// As [`ColliderMesh::ray`], with the way the surface faces where the ray meets it (unit
    /// length, in the shape's space).
    pub fn ray_facing(&self, origin: [f64; 3], direction: [f64; 3]) -> Option<(f64, [f64; 3])> {
        use parry3d::query::RayCast;
        let narrow = |v: [f64; 3]| vector(v.map(|x| x as f32));
        let ray = parry3d::query::Ray::new(narrow(origin), narrow(direction));
        let hit = match &self.shape {
            Solid::Surface(mesh) => mesh.cast_local_ray_and_get_normal(&ray, f32::MAX, true),
            Solid::Convex(hull) => hull.cast_local_ray_and_get_normal(&ray, f32::MAX, true),
        }?;
        let n = hit.normal;
        Some((f64::from(hit.time_of_impact), [f64::from(n.x), f64::from(n.y), f64::from(n.z)]))
    }
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit cube's corners as triangles, with a dent: one corner pulled to the middle.
    fn dented_cube() -> (Vec<[f32; 3]>, Vec<u32>) {
        let mut positions = Vec::new();
        for z in [-0.5f32, 0.5] {
            for y in [-0.5f32, 0.5] {
                for x in [-0.5f32, 0.5] {
                    positions.push([x, y, z]);
                }
            }
        }
        positions[7] = [0.0, 0.0, 0.0];
        let faces: [[u32; 4]; 6] = [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
        (positions, faces.iter().flat_map(|[a, b, c, d]| [*a, *b, *c, *a, *c, *d]).collect())
    }

    #[test]
    fn a_ray_meets_the_surface_in_its_dent_and_the_convex_shape_over_it() {
        let (positions, indices) = dented_cube();
        let (surface, convex) = (ColliderMesh::surface(&positions, &indices).unwrap(), ColliderMesh::convex(&positions).unwrap());
        // Down the diagonal toward the dented corner, from outside it.
        let (origin, direction) = ([2.0, 2.0, 2.0], [-1.0, -1.0, -1.0]);
        let into_dent = surface.ray(origin, direction).unwrap();
        let onto_hull = convex.ray(origin, direction).unwrap();
        assert!(onto_hull < into_dent, "the convex shape covers the dent: {onto_hull} against {into_dent}");
        assert!(surface.ray([2.0, 2.0, 2.0], [1.0, 0.0, 0.0]).is_none(), "a ray going away misses");
        assert_eq!(convex.ray([0.1, 0.0, 0.0], [1.0, 0.0, 0.0]), Some(0.0), "the convex shape is solid inside");
        assert!(convex.triangles.len() < surface.triangles.len() + 8);
    }

    #[test]
    fn a_model_without_triangles_or_with_broken_ones_is_refused() {
        assert!(ColliderMesh::surface(&[], &[]).is_err());
        assert!(ColliderMesh::surface(&[[0.0; 3]], &[0, 1, 2]).is_err());
        assert!(ColliderMesh::convex(&[[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]).is_err(), "a flat model has no volume around it");
    }
}

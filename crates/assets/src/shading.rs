//! A mesh's normals made again: smooth, where triangles that meet at a corner share one normal,
//! or flat, where each triangle is lit as one face.

use std::collections::HashMap;
use std::sync::Arc;

use glam::Vec3;

use crate::MeshData;

/// How the normals are made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Normals {
    Smooth,
    Flat,
}

/// `mesh` with its normals made again. A smooth mesh keeps its vertices; a flat one gets three of
/// its own for each triangle, and its skeleton's vertex data is copied to match. Its id is its
/// own, so a renderer keeps it apart from the mesh as made.
pub fn shaded(mesh: &MeshData, normals: Normals) -> MeshData {
    let id = (mesh.id.rotate_left(13) ^ if normals == Normals::Smooth { 0x5e00_0000_0000_0000 } else { 0x0f1a_0000_0000_0000 }) | 1;
    match normals {
        Normals::Smooth => {
            let mut skeleton = mesh.skeleton.clone();
            if let Some(skeleton) = skeleton.as_mut().filter(|s| s.positions.len() == mesh.positions.len()) {
                let mut own = (**skeleton).clone();
                own.normals = smooth_normals(&own.positions, &mesh.indices, &own.normals);
                *skeleton = Arc::new(own);
            }
            MeshData { id, normals: smooth_normals(&mesh.positions, &mesh.indices, &mesh.normals), skeleton, ..mesh.clone() }
        }
        Normals::Flat => {
            let corners: Vec<usize> = mesh.indices.iter().map(|&i| i as usize).filter(|&i| i < mesh.positions.len()).collect();
            if corners.len() != mesh.indices.len() || !corners.len().is_multiple_of(3) {
                return MeshData { id, ..mesh.clone() };
            }
            let pick = |values: &[[f32; 3]]| corners.iter().map(|&i| values.get(i).copied().unwrap_or_default()).collect::<Vec<_>>();
            let positions = pick(&mesh.positions);
            let skeleton = mesh.skeleton.as_ref().map(|skeleton| {
                if skeleton.positions.len() != mesh.positions.len() || skeleton.vertex_bindings.len() != mesh.positions.len() {
                    return skeleton.clone();
                }
                let mut own = (**skeleton).clone();
                own.positions = pick(&skeleton.positions);
                own.normals = face_normals(&own.positions);
                own.vertex_bindings = corners.iter().map(|&i| skeleton.vertex_bindings[i]).collect();
                own.vertex_weights = corners.iter().map(|&i| skeleton.vertex_weights.get(i).copied().unwrap_or([1.0, 0.0, 0.0, 0.0])).collect();
                Arc::new(own)
            });
            MeshData {
                id,
                normals: face_normals(&positions),
                uvs: corners.iter().map(|&i| mesh.uvs.get(i).copied().unwrap_or_default()).collect(),
                uvs2: if mesh.uvs2.is_empty() { Vec::new() } else { corners.iter().map(|&i| mesh.uvs2.get(i).copied().unwrap_or_default()).collect() },
                colors: if mesh.colors.is_empty() { Vec::new() } else { corners.iter().map(|&i| mesh.colors.get(i).copied().unwrap_or([1.0; 4])).collect() },
                positions,
                indices: (0..corners.len() as u32).collect(),
                skeleton,
                morphs: flat_morphs(&mesh.morphs, &corners, mesh.positions.len()),
                ..mesh.clone()
            }
        }
    }
}

/// `morphs` on the flat mesh whose vertex `j` is corner `corners[j]` of the mesh they were made
/// for (of `count` vertices): each moves every copy of its vertices. Their normals change as the
/// faces turn, which a flat mesh does not follow, so they keep only the movements.
fn flat_morphs(morphs: &[crate::morph::Morph], corners: &[usize], count: usize) -> Vec<crate::morph::Morph> {
    let mut copies: Vec<Vec<u32>> = vec![Vec::new(); count];
    for (j, &i) in corners.iter().enumerate() {
        copies[i].push(j as u32);
    }
    morphs
        .iter()
        .map(|m| {
            let mut own = crate::morph::Morph { name: m.name.clone(), ..Default::default() };
            let has_bound = m.bound_positions.len() == m.vertices.len();
            let mut moved: Vec<(u32, usize)> =
                m.vertices.iter().enumerate().flat_map(|(k, v)| copies.get(*v as usize).into_iter().flatten().map(move |j| (*j, k))).collect();
            moved.sort_unstable();
            for (j, k) in moved {
                own.vertices.push(j);
                own.positions.push(m.positions[k]);
                own.normals.push([0.0; 3]);
                if has_bound {
                    own.bound_positions.push(m.bound_positions[k]);
                    own.bound_normals.push([0.0; 3]);
                }
            }
            own
        })
        .collect()
}

/// Each corner's normal: the triangles at its place added up, each by its area. A place no
/// triangle with an area touches keeps its normal from `old`.
fn smooth_normals(positions: &[[f32; 3]], indices: &[u32], old: &[[f32; 3]]) -> Vec<[f32; 3]> {
    // Corners at the same place share a normal even when the model gave them vertices of their own
    // (as it does along a hard edge or a texture seam).
    let place = |p: [f32; 3]| p.map(|c| (c * 10_000.0).round() as i64);
    let mut sums: HashMap<[i64; 3], Vec3> = HashMap::new();
    for tri in indices.as_chunks::<3>().0 {
        let Some(corners) = tri.iter().map(|&i| positions.get(i as usize).copied()).collect::<Option<Vec<_>>>() else { continue };
        let [a, b, c] = [corners[0], corners[1], corners[2]].map(Vec3::from);
        let face = (b - a).cross(c - a);
        for corner in corners {
            *sums.entry(place(corner)).or_insert(Vec3::ZERO) += face;
        }
    }
    positions
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let fallback = old.get(i).copied().unwrap_or([0.0, 1.0, 0.0]);
            sums.get(&place(*p)).and_then(|n| n.try_normalize()).map_or(fallback, |n| n.to_array())
        })
        .collect()
}

/// The normal of each triangle of three corners in a row, given to all three.
fn face_normals(positions: &[[f32; 3]]) -> Vec<[f32; 3]> {
    let mut normals = Vec::with_capacity(positions.len());
    for tri in positions.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(Vec3::from);
        let n = (b - a).cross(c - a).normalize_or(Vec3::Y).to_array();
        normals.extend([n; 3]);
    }
    normals
}

#[cfg(test)]
mod tests {
    use super::{Normals, shaded};
    use crate::MeshData;
    use crate::skeleton::Skeleton;
    use glam::{Mat4, Vec3};
    use std::sync::Arc;

    fn mesh(positions: Vec<[f32; 3]>, normals: Vec<[f32; 3]>, indices: Vec<u32>) -> MeshData {
        let count = indices.len() as u32;
        MeshData {
            id: 7,
            uvs: vec![[0.0; 2]; positions.len()],
            uvs2: Vec::new(),
            colors: Vec::new(),
            positions,
            normals,
            indices,
            min: [-1.0; 3],
            max: [1.0; 3],
            material: None,
            parts: vec![crate::MeshPart { first: 0, count, material: None }],
            warnings: Vec::new(),
            skeleton: None,
            version: 0,
            morphs: Vec::new(),
            morph_weights: Vec::new(),
            bound_positions: Vec::new(),
            bound_normals: Vec::new(),
            levels: Vec::new(),
            detail_size: 0.0,
        }
    }

    /// A cube whose faces have vertices of their own, each with its face's normal.
    fn faceted_cube() -> MeshData {
        let (mut positions, mut normals, mut indices) = (Vec::new(), Vec::new(), Vec::new());
        for axis in 0..3 {
            for side in [-1.0f32, 1.0] {
                let n = Vec3::from_array(std::array::from_fn(|i| if i == axis { side } else { 0.0 }));
                let (u, v) = (
                    Vec3::from_array(std::array::from_fn(|i| if i == (axis + 1) % 3 { 1.0 } else { 0.0 })),
                    n.cross(Vec3::from_array(std::array::from_fn(|i| if i == (axis + 1) % 3 { 1.0 } else { 0.0 }))),
                );
                let base = positions.len() as u32;
                for (a, b) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
                    positions.push((n * 0.5 + u * a + v * b).to_array());
                    normals.push(n.to_array());
                }
                indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
            }
        }
        mesh(positions, normals, indices)
    }

    #[test]
    fn smooth_corners_share_one_normal_pointing_out_between_their_faces() {
        let cube = faceted_cube();
        let smooth = shaded(&cube, Normals::Smooth);
        assert_eq!(smooth.positions.len(), cube.positions.len(), "the vertices stay as they were");
        assert_ne!(smooth.id, cube.id);
        for (p, n) in smooth.positions.iter().zip(&smooth.normals) {
            let out = Vec3::from(*p).normalize();
            assert!(Vec3::from(*n).dot(out) > 0.99, "a corner's normal points out of the corner: {n:?} at {p:?}");
        }
        for (p, n) in cube.positions.iter().zip(&cube.normals) {
            assert!(Vec3::from(*n).dot(Vec3::from(*p).normalize()) < 0.6, "as made, each face's own normal");
        }
    }

    #[test]
    fn flat_triangles_each_get_their_faces_normal_and_keep_their_bindings() {
        // An octahedron of six shared vertices with round normals, each bound to its own node.
        let positions = vec![[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]];
        let indices = vec![0, 2, 4, 2, 1, 4, 1, 3, 4, 3, 0, 4, 2, 0, 5, 1, 2, 5, 3, 1, 5, 0, 3, 5];
        let mut round = mesh(positions.clone(), positions.clone(), indices.clone());
        round.skeleton = Some(Arc::new(Skeleton {
            nodes: Vec::new(),
            order: Vec::new(),
            bindings: Vec::new(),
            vertex_bindings: (0..6).map(|i| [i, 0, 0, 0]).collect(),
            vertex_weights: vec![[1.0, 0.0, 0.0, 0.0]; 6],
            positions: positions.clone(),
            normals: positions.clone(),
            root: Mat4::IDENTITY,
            animations: Vec::new(),
            names: Vec::new(),
            binding_bounds: Vec::new(),
            morph_weights: Vec::new(),
        }));
        let flat = shaded(&round, Normals::Flat);
        assert_eq!(flat.positions.len(), indices.len(), "three corners of its own for each triangle");
        let skeleton = flat.skeleton.as_ref().unwrap();
        for (corner, tri) in flat.indices.as_chunks::<3>().0.iter().enumerate() {
            let [a, b, c] = tri.map(|i| Vec3::from(flat.positions[i as usize]));
            let middle = ((a + b + c) / 3.0).normalize();
            for &i in tri {
                assert!(Vec3::from(flat.normals[i as usize]).dot(middle) > 0.99, "triangle {corner} is lit as one face");
                assert!(Vec3::from(skeleton.normals[i as usize]).dot(middle) > 0.99);
            }
        }
        for (i, old) in indices.iter().enumerate() {
            assert_eq!(flat.positions[i], positions[*old as usize]);
            assert_eq!(skeleton.vertex_bindings[i], [*old as u16, 0, 0, 0], "a corner follows what its vertex followed");
        }
    }
}

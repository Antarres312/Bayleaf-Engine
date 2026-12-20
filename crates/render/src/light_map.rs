//! Light maps: the surfaces of still shapes laid flat into one image, so their baked light can be
//! kept a texel at a time (see [`crate::bake`]). A shape's triangles are joined into charts, each
//! of triangles side by side that face much the same way, and each chart is laid flat along the way
//! its first triangle faces, at its size in the world. The charts of every shape of an area are
//! then packed into one map, tallest first in rows, with a texel free around each so blending
//! between texels never reads another chart. Where a map would be larger than
//! [`bayleaf_scene::baked::MAX_LIGHT_MAP`] a side, every chart is made smaller alike.
//!
//! Each corner of a shape's triangles gets its place in the map, which the light map file keeps;
//! [`with_light_uvs`] gives the shape's mesh those places as its second texture coordinates.

use std::collections::HashMap;
use std::sync::Arc;

use bayleaf_assets::MeshData;
use bayleaf_core::math::{Vec2, Vec3};

use crate::extract::DrawItem;

/// The top bits of every light-mapped copy of a mesh's id.
const LIGHT_MAPPED: u64 = 0x11a9_0000_0000_0000;

/// Whether the model `id` is a light-mapped copy, which the GPU lets go once no frame draws it.
pub(crate) fn is_light_mapped(id: u64) -> bool {
    id >> 48 == LIGHT_MAPPED >> 48
}

/// The id of the light-mapped copy of `mesh` for `object` with corners of `key`.
pub(crate) fn copy_id(mesh: u64, object: bayleaf_core::StableId, key: u64) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (mesh, object, key).hash(&mut h);
    LIGHT_MAPPED | (h.finish() & 0x0000_ffff_ffff_ffff)
}

/// Whether an item of a still object may be lit by a light map: a solid, lit 3D shape drawn as
/// its mesh is (not posed, morphed or fading between levels of detail, no image reading the
/// second texture coordinates, which the light map takes).
pub(crate) fn mappable(item: &DrawItem) -> bool {
    item.sprite.is_none()
        && item.text.is_none()
        && item.skin.is_none()
        && !item.unlit
        && !item.additive
        && !item.is_transparent()
        && item.look.second_uvs == 0
        && item.look.model_uvs & 0b1010_1010 == 0
        && item.material.as_ref().is_none_or(|m| !m.reads_second_uvs)
        && item.fade.is_none_or(|[_, end]| end >= 0.0)
        && item.mesh.as_ref().is_none_or(|m| m.skeleton.is_none() && m.morphs.is_empty() && m.levels.is_empty())
}

/// The mesh an item draws: its model, or its basic shape's.
pub(crate) fn mesh_of(item: &DrawItem) -> Arc<MeshData> {
    item.mesh.clone().unwrap_or_else(|| crate::mesh::shape_mesh(item.shape))
}

/// Texels kept free on each side of a chart.
const PAD: u32 = 1;
/// A triangle joins a chart when it faces within this of the chart's first (the cosine of about
/// 37 degrees).
const SAME_WAY: f32 = 0.8;
/// Tries at packing, each with the charts smaller, before giving up.
const TRIES: u32 = 24;

/// One shape's triangles laid flat: for each corner of its triangles (in the order of its
/// indices), its chart and its place on the chart in world units from the chart's lowest corner,
/// and each chart's size.
#[derive(Clone, Debug, Default)]
pub struct Charts {
    pub corners: Vec<(u32, Vec2)>,
    pub sizes: Vec<Vec2>,
}

/// Lays the triangles of `indices` over `positions` (placed as in the world, so a chart's size is
/// its size there) flat into charts. A corner naming no position lies at its chart's corner.
pub fn charts(positions: &[Vec3], indices: &[u32]) -> Charts {
    let triangles = indices.len() / 3;
    let at = |i: u32| positions.get(i as usize).copied().unwrap_or(Vec3::ZERO);
    // Corners at the same place are one, whatever else of theirs differs (normals, coordinates).
    let mut welded: HashMap<[i64; 3], u32> = HashMap::new();
    let weld = |p: Vec3, welded: &mut HashMap<[i64; 3], u32>| {
        let key = [p.x, p.y, p.z].map(|v| if v.is_finite() { (f64::from(v) * 1e4).round() as i64 } else { i64::MIN });
        let next = welded.len() as u32;
        *welded.entry(key).or_insert(next)
    };
    let corner_ids: Vec<[u32; 3]> = (0..triangles).map(|t| [0, 1, 2].map(|k| weld(at(indices[t * 3 + k]), &mut welded))).collect();
    let normals: Vec<Vec3> = (0..triangles)
        .map(|t| {
            let [a, b, c] = [0, 1, 2].map(|k| at(indices[t * 3 + k]));
            (b - a).cross(c - a).normalize_or_zero()
        })
        .collect();
    // Triangles by each edge they have.
    let mut by_edge: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (t, ids) in corner_ids.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (ids[k], ids[(k + 1) % 3]);
            by_edge.entry((a.min(b), a.max(b))).or_default().push(t);
        }
    }
    let mut chart_of = vec![u32::MAX; triangles];
    let mut charts = Charts::default();
    let mut axes: Vec<(Vec3, Vec3)> = Vec::new();
    for seed in 0..triangles {
        if chart_of[seed] != u32::MAX {
            continue;
        }
        let chart = axes.len() as u32;
        let way = if normals[seed] == Vec3::ZERO { Vec3::Y } else { normals[seed] };
        let across = way.any_orthonormal_vector();
        axes.push((across, way.cross(across)));
        chart_of[seed] = chart;
        let mut open = vec![seed];
        while let Some(t) = open.pop() {
            let ids = corner_ids[t];
            for k in 0..3 {
                let (a, b) = (ids[k], ids[(k + 1) % 3]);
                for &next in by_edge.get(&(a.min(b), a.max(b))).map_or(&[][..], Vec::as_slice) {
                    if chart_of[next] == u32::MAX && (normals[next] == Vec3::ZERO || normals[next].dot(way) >= SAME_WAY) {
                        chart_of[next] = chart;
                        open.push(next);
                    }
                }
            }
        }
    }
    // Each corner on its chart's plane, then measured from the chart's lowest corner.
    let mut lowest = vec![Vec2::splat(f32::MAX); axes.len()];
    let mut highest = vec![Vec2::splat(f32::MIN); axes.len()];
    let flat: Vec<(u32, Vec2)> = (0..triangles * 3)
        .map(|k| {
            let chart = chart_of[k / 3];
            let (u, v) = axes[chart as usize];
            let p = at(indices[k]);
            let on = Vec2::new(p.dot(u), p.dot(v));
            let on = if on.is_finite() { on } else { Vec2::ZERO };
            lowest[chart as usize] = lowest[chart as usize].min(on);
            highest[chart as usize] = highest[chart as usize].max(on);
            (chart, on)
        })
        .collect();
    charts.corners = flat.into_iter().map(|(chart, on)| (chart, on - lowest[chart as usize])).collect();
    charts.sizes = lowest.iter().zip(&highest).map(|(lo, hi)| (*hi - *lo).max(Vec2::ZERO)).collect();
    charts
}

/// Where charts go in a light map: its size, the texels a world unit it was packed at, and each
/// chart's place (the texel its content starts at, the middle of a texel past its free border).
#[derive(Clone, Debug, PartialEq)]
pub struct Packed {
    pub width: u32,
    pub height: u32,
    pub detail: f32,
    pub origins: Vec<Vec2>,
}

/// Packs charts of `sizes` (world units) at `detail` texels a unit, or fewer where they would not
/// fit in `most` texels a side. `None` when they do not fit even very small (too many charts).
pub fn pack(sizes: &[Vec2], detail: f32, most: u32) -> Option<Packed> {
    if sizes.is_empty() || !(detail.is_finite() && detail > 0.0) {
        return None;
    }
    let mut detail = detail;
    for _ in 0..TRIES {
        // Each chart's texels: its content, a texel for the middle of its last, and the border.
        let boxes: Vec<[u32; 2]> = sizes.iter().map(|s| (*s * detail).ceil().to_array().map(|v| v.clamp(0.0, 1.0e6) as u32 + 1 + 2 * PAD)).collect();
        let area: u64 = boxes.iter().map(|b| u64::from(b[0]) * u64::from(b[1])).sum();
        let widest = boxes.iter().map(|b| b[0]).max().unwrap_or(1);
        let width = ((area as f64 * 1.1).sqrt().ceil() as u32).max(widest).next_multiple_of(4);
        let mut order: Vec<usize> = (0..boxes.len()).collect();
        order.sort_by(|a, b| boxes[*b][1].cmp(&boxes[*a][1]).then(a.cmp(b)));
        let mut origins = vec![Vec2::ZERO; boxes.len()];
        let (mut x, mut y, mut row) = (0u32, 0u32, 0u32);
        for i in order {
            let [w, h] = boxes[i];
            if x + w > width {
                (x, y, row) = (0, y + row, 0);
            }
            origins[i] = Vec2::new((x + PAD) as f32 + 0.5, (y + PAD) as f32 + 0.5);
            x += w;
            row = row.max(h);
        }
        let height = (y + row).next_multiple_of(4).max(4);
        if width <= most && height <= most {
            return Some(Packed { width, height, detail, origins });
        }
        // Smaller by the share that would fit, and a little more.
        let over = (f64::from(width.max(height)) / f64::from(most.max(1))) as f32;
        detail /= over.max(1.05) * 1.05;
        if detail < 1e-6 {
            return None;
        }
    }
    None
}

/// Each corner's place in a packed map, 0 to 1 across and down, for a shape whose charts start at
/// `first` of the packing's.
pub fn corner_uvs(charts: &Charts, packed: &Packed, first: usize) -> Vec<[f32; 2]> {
    let size = Vec2::new(packed.width as f32, packed.height as f32);
    charts
        .corners
        .iter()
        .map(|(chart, on)| {
            let origin = packed.origins.get(first + *chart as usize).copied().unwrap_or(Vec2::ZERO);
            ((origin + *on * packed.detail) / size).to_array()
        })
        .collect()
}

/// `mesh` of `object` with its place in a light map (`shape`) as its second texture coordinates,
/// named for the mesh, the object and the place.
pub fn copy_for(mesh: &MeshData, object: bayleaf_core::StableId, shape: &bayleaf_scene::baked::LightMapped) -> Option<MeshData> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (mesh.version, &shape.corners).hash(&mut h);
    with_light_uvs(mesh, &shape.corner_uvs(), copy_id(mesh.id, object, h.finish()))
}

/// `mesh` with each corner of its triangles at `corners` (in index order, 0 to 1) as its second
/// texture coordinates, a vertex split in two where its triangles lay it in different places;
/// `id` names the copy. `None` when the corners do not match its indices.
pub fn with_light_uvs(mesh: &MeshData, corners: &[[f32; 2]], id: u64) -> Option<MeshData> {
    if corners.len() != mesh.indices.len() {
        return None;
    }
    let count = mesh.positions.len();
    let mut positions = mesh.positions.clone();
    let mut normals = mesh.normals.clone();
    let mut uvs = mesh.uvs.clone();
    let mut colors = mesh.colors.clone();
    let mut placed: Vec<Option<[f32; 2]>> = vec![None; count];
    let mut copies: HashMap<(u32, [u32; 2]), u32> = HashMap::new();
    let mut indices = Vec::with_capacity(mesh.indices.len());
    for (&index, &uv) in mesh.indices.iter().zip(corners) {
        let v = index as usize;
        if v >= count {
            indices.push(index);
            continue;
        }
        match placed[v] {
            None => {
                placed[v] = Some(uv);
                indices.push(index);
            }
            Some(known) if known == uv => indices.push(index),
            Some(_) => {
                let key = (index, uv.map(f32::to_bits));
                let copy = *copies.entry(key).or_insert_with(|| {
                    let copy = positions.len() as u32;
                    positions.push(mesh.positions[v]);
                    if mesh.normals.len() == count {
                        normals.push(mesh.normals[v]);
                    }
                    if mesh.uvs.len() == count {
                        uvs.push(mesh.uvs[v]);
                    }
                    if mesh.colors.len() == count {
                        colors.push(mesh.colors[v]);
                    }
                    placed.push(Some(uv));
                    copy
                });
                indices.push(copy);
            }
        }
    }
    Some(MeshData {
        id,
        positions,
        normals,
        uvs,
        uvs2: placed.into_iter().map(|uv| uv.unwrap_or([0.0; 2])).collect(),
        colors,
        indices,
        min: mesh.min,
        max: mesh.max,
        material: mesh.material.clone(),
        parts: mesh.parts.clone(),
        warnings: Vec::new(),
        skeleton: None,
        version: mesh.version,
        morphs: Vec::new(),
        morph_weights: Vec::new(),
        bound_positions: Vec::new(),
        bound_normals: Vec::new(),
        levels: Vec::new(),
        detail_size: 0.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit cube's 36 corners, its six faces two triangles each.
    fn cube() -> (Vec<Vec3>, Vec<u32>) {
        let mesh = crate::mesh::shape_mesh(bayleaf_scene::components::Shape::Cube);
        (mesh.positions.iter().map(|p| Vec3::from(*p)).collect(), mesh.indices.clone())
    }

    /// Whether two triangles of the map (0 to 1) overlap more than a touch, by their boxes'
    /// shared area against the smaller's.
    fn overlap(a: [[f32; 2]; 3], b: [[f32; 2]; 3]) -> bool {
        let bounds = |t: [[f32; 2]; 3]| {
            let lo = t.iter().fold([f32::MAX; 2], |m, p| [m[0].min(p[0]), m[1].min(p[1])]);
            let hi = t.iter().fold([f32::MIN; 2], |m, p| [m[0].max(p[0]), m[1].max(p[1])]);
            (lo, hi)
        };
        let ((alo, ahi), (blo, bhi)) = (bounds(a), bounds(b));
        let w = (ahi[0].min(bhi[0]) - alo[0].max(blo[0])).max(0.0);
        let h = (ahi[1].min(bhi[1]) - alo[1].max(blo[1])).max(0.0);
        w * h > 1e-6
    }

    #[test]
    fn a_cubes_faces_become_charts_of_their_size_packed_apart_inside_the_map() {
        let (positions, indices) = cube();
        // The cube twice as large: each face a chart two units a side.
        let placed: Vec<Vec3> = positions.iter().map(|p| *p * 2.0).collect();
        let made = charts(&placed, &indices);
        assert_eq!(made.sizes.len(), 6, "a chart a face");
        assert!(made.sizes.iter().all(|s| (s.x - 2.0).abs() < 1e-4 && (s.y - 2.0).abs() < 1e-4), "{:?}", made.sizes);
        let packed = pack(&made.sizes, 8.0, 1024).unwrap();
        let uvs = corner_uvs(&made, &packed, 0);
        assert!(uvs.iter().flatten().all(|v| (0.0..=1.0).contains(v)), "inside the map");
        // Triangles of different faces never share texels.
        let triangle = |t: usize| [uvs[t * 3], uvs[t * 3 + 1], uvs[t * 3 + 2]];
        for a in 0..12 {
            for b in 0..12 {
                if made.corners[a * 3].0 != made.corners[b * 3].0 {
                    assert!(!overlap(triangle(a), triangle(b)), "faces {a} and {b} overlap");
                }
            }
        }
        // A chart two units a side at 8 texels a unit spans 16 texels.
        let across =
            uvs.iter().map(|u| u[0] * packed.width as f32).fold(f32::MIN, f32::max) - uvs.iter().map(|u| u[0] * packed.width as f32).fold(f32::MAX, f32::min);
        assert!(across > 16.0, "{across}");
    }

    #[test]
    fn charts_too_large_for_the_map_are_made_smaller_alike_and_a_mesh_is_split_where_its_faces_part() {
        let sizes = vec![Vec2::new(500.0, 500.0), Vec2::new(10.0, 10.0)];
        let packed = pack(&sizes, 8.0, 1024).unwrap();
        assert!(packed.width <= 1024 && packed.height <= 1024 && packed.detail < 8.0, "{packed:?}");
        let (positions, indices) = cube();
        let mesh = crate::mesh::shape_mesh(bayleaf_scene::components::Shape::Cube);
        let made = charts(&positions, &indices);
        let uvs = corner_uvs(&made, &pack(&made.sizes, 8.0, 1024).unwrap(), 0);
        let mapped = with_light_uvs(&mesh, &uvs, 7).unwrap();
        assert_eq!(mapped.indices.len(), mesh.indices.len(), "the same triangles, in the same order");
        assert!(mapped.positions.len() >= mesh.positions.len() && mapped.uvs2.len() == mapped.positions.len());
        for (k, i) in mapped.indices.iter().enumerate() {
            assert_eq!(mapped.uvs2[*i as usize], uvs[k], "corner {k} reads its place in the map");
            assert_eq!(mapped.positions[*i as usize], mesh.positions[mesh.indices[k] as usize], "and is where it was");
        }
        assert!(with_light_uvs(&mesh, &uvs[1..], 7).is_none(), "corners that do not match its indices");
    }
}

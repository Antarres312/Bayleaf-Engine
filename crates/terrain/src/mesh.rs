//! A terrain cut into chunks of `chunk_cells` cells a side, each a mesh with simpler copies for far
//! away (every second, fourth and eighth sample), and a skirt hanging from its edges so no gap
//! shows where a chunk meets a simpler neighbour. Holes leave out their cells (in a simpler copy,
//! each of its larger cells with a hole anywhere in it), and the skirt beside them.

use std::sync::Arc;

use bayleaf_assets::{MeshData, MeshPart};

use crate::Ground;

/// Most simpler copies a chunk has.
pub const LEVELS: usize = 3;
/// Share of the screen's height below which a chunk draws its first simpler copy; each further
/// one at half that (see [`bayleaf_assets::detail::level_for`]).
pub const DETAIL_SIZE: f32 = 0.6;

/// Most chunks along a side. A map with more cells than that many chunks of its `chunk_cells`
/// has bigger chunks instead, so the chunks of the largest map with the smallest chunks are no
/// more than those of the largest map with the default ones.
pub const MAX_CHUNKS_A_SIDE: u32 = 128;

/// The first and last sample of each chunk along a side of `resolution` samples: chunks of
/// `chunk_cells` cells, or more when there would be over [`MAX_CHUNKS_A_SIDE`] of them.
pub fn spans(resolution: u32, chunk_cells: u32) -> Vec<[u32; 2]> {
    let last = resolution.saturating_sub(1);
    let cells = chunk_cells.max(1).max(last.div_ceil(MAX_CHUNKS_A_SIDE));
    (0..last.div_ceil(cells)).map(|c| [c * cells, ((c + 1) * cells).min(last)]).collect()
}

/// The samples from `first` to `last`, every `step`th, with `last` always in.
fn samples(first: u32, last: u32, step: u32) -> Vec<u32> {
    let mut out: Vec<u32> = (first..last).step_by(step as usize).collect();
    out.push(last);
    out
}

/// The chunk from sample `from` to `to` (corners included) as a mesh in the object's space, using
/// every `step`th sample. Its texture coordinates are world units from the terrain's corner, and
/// its vertex colours the layer weights.
pub fn chunk_mesh(ground: &Ground, from: [u32; 2], to: [u32; 2], step: u32, id: u64, version: u64) -> MeshData {
    let xs = samples(from[0], to[0], step);
    let zs = samples(from[1], to[1], step);
    let (nx, nz) = (xs.len(), zs.len());
    let mut positions = Vec::with_capacity(nx * nz + 2 * (nx + nz));
    let mut normals = Vec::with_capacity(positions.capacity());
    let mut uvs = Vec::with_capacity(positions.capacity());
    let mut colors = Vec::with_capacity(positions.capacity());
    let corner = [ground.size[0] * 0.5, ground.size[1] * 0.5];
    for &z in &zs {
        for &x in &xs {
            let p = ground.position(x, z);
            positions.push(p);
            normals.push(ground.normal(x, z));
            uvs.push([p[0] + corner[0], p[2] + corner[1]]);
            colors.push(ground.map.weights()[ground.map.index(x, z)]);
        }
    }
    let mut indices = Vec::with_capacity((nx - 1) * (nz - 1) * 6 + 12 * (nx + nz));
    let holes = ground.map.hole_in(from, to);
    for j in 0..nz - 1 {
        for i in 0..nx - 1 {
            if holes && ground.map.hole_in([xs[i], zs[j]], [xs[i + 1], zs[j + 1]]) {
                continue;
            }
            let a = (j * nx + i) as u32;
            let (b, c, d) = (a + 1, a + nx as u32, a + nx as u32 + 1);
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    // The skirt: each edge's vertices again, lower down, joined to them.
    let [dx, dz] = ground.spacing();
    let depth = dx.max(dz) * step as f32 * 2.0 + ground.height * 0.01;
    let edges: [Vec<usize>; 4] =
        [(0..nx).collect(), (0..nx).map(|i| (nz - 1) * nx + i).collect(), (0..nz).map(|j| j * nx).collect(), (0..nz).map(|j| j * nx + nx - 1).collect()];
    for edge in edges {
        let first = positions.len() as u32;
        for &k in &edge {
            let p = positions[k];
            positions.push([p[0], p[1] - depth, p[2]]);
            normals.push(normals[k]);
            uvs.push(uvs[k]);
            colors.push(colors[k]);
        }
        for n in 0..edge.len() - 1 {
            // Beside a hole the skirt would hang in it.
            let sample = |k: usize| [xs[k % nx], zs[k / nx]];
            if holes && ground.map.hole_in(sample(edge[n]), sample(edge[n + 1])) {
                continue;
            }
            let (top, next) = (edge[n] as u32, edge[n + 1] as u32);
            let (low, low_next) = (first + n as u32, first + n as u32 + 1);
            indices.extend_from_slice(&[top, low, next, next, low, low_next]);
        }
    }
    let mut min = [f32::MAX; 3];
    let mut max = [f32::MIN; 3];
    for p in &positions {
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    let count = indices.len() as u32;
    MeshData {
        id,
        positions,
        normals,
        uvs,
        uvs2: Vec::new(),
        colors,
        indices,
        min,
        max,
        material: None,
        parts: vec![MeshPart { first: 0, count, material: None }],
        warnings: Vec::new(),
        skeleton: None,
        version,
        morphs: Vec::new(),
        morph_weights: Vec::new(),
        bound_positions: Vec::new(),
        bound_normals: Vec::new(),
        levels: Vec::new(),
        detail_size: 0.0,
    }
}

/// The chunk from `from` to `to` with its simpler copies in `levels`, as many as its cells allow.
/// `id` names the chunk (each copy gets its own from it) and `version` its contents.
pub fn chunk(ground: &Ground, from: [u32; 2], to: [u32; 2], id: u64, version: u64) -> Arc<MeshData> {
    let cells = (to[0] - from[0]).max(to[1] - from[1]);
    let mut levels = Vec::new();
    let mut step = 2;
    while levels.len() < LEVELS && step <= cells {
        levels.push(Arc::new(chunk_mesh(ground, from, to, step, id ^ ((step as u64) << 1), version)));
        step *= 2;
    }
    let mut mesh = chunk_mesh(ground, from, to, 1, id, version);
    mesh.detail_size = if levels.is_empty() { 0.0 } else { DETAIL_SIZE };
    mesh.levels = levels;
    Arc::new(mesh)
}

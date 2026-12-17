//! A ground larger than one map: tiles, each a Terrain with a height map of its own, side by side.
//! [`split`] cuts one map into tiles that share their edge samples; [`stitch`] makes two tiles'
//! shared edge agree again after a brush changed one or both, so no seam opens between them.

use bayleaf_scene::terrain::MAX_LAYERS;

use crate::{HeightMap, RESOLUTION, check_resolution, normalised};

/// The tiles `map` cuts into, `count` along each side: row by row along Z, each row along X. A
/// tile's edge samples are the same as its neighbour's, so each has `(resolution - 1) / count + 1`
/// samples a side; refused unless `count` divides the map's cells evenly into tiles of at least
/// [`RESOLUTION`]'s fewest samples.
pub fn split(map: &HeightMap, count: u32) -> Result<Vec<HeightMap>, String> {
    let cells = map.resolution - 1;
    if count < 1 || !cells.is_multiple_of(count) {
        return Err(format!("a map of {} samples a side does not split into {count} tiles a side evenly", map.resolution));
    }
    let side = cells / count + 1;
    check_resolution(side).map_err(|_| format!("tiles would be {side} samples a side, fewer than {}", RESOLUTION.0))?;
    let mut tiles = Vec::with_capacity((count * count) as usize);
    for tz in 0..count {
        for tx in 0..count {
            let (x0, z0) = (tx * (side - 1), tz * (side - 1));
            let pick = |x: u32, z: u32| map.index(x0 + x, z0 + z);
            let indices: Vec<usize> = (0..side).flat_map(|z| (0..side).map(move |x| (x, z))).map(|(x, z)| pick(x, z)).collect();
            let mut tile = HeightMap::from_parts(side, indices.iter().map(|&i| map.heights[i]).collect(), indices.iter().map(|&i| map.weights[i]).collect());
            tile.holes = indices.iter().map(|&i| map.holes[i]).collect();
            tiles.push(tile);
        }
    }
    Ok(tiles)
}

/// Where a tile lies: its middle on X and Z and its size, in a space both tiles share (the world
/// for two Terrains placed side by side, unturned and unscaled).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub middle: [f32; 2],
    pub size: [f32; 2],
}

impl Placed {
    /// Where sample (`x`, `z`) of a map of `resolution` samples stands.
    fn sample(&self, resolution: u32, x: u32, z: u32) -> [f32; 2] {
        let cells = (resolution - 1) as f32;
        [self.middle[0] - self.size[0] * 0.5 + x as f32 * self.size[0] / cells, self.middle[1] - self.size[1] * 0.5 + z as f32 * self.size[1] / cells]
    }

    /// The sample of a map of `resolution` samples standing at `at`, if one does (within a
    /// hundredth of the spacing).
    fn sample_at(&self, resolution: u32, at: [f32; 2]) -> Option<(u32, u32)> {
        let cells = (resolution - 1) as f32;
        let g = [(at[0] - self.middle[0] + self.size[0] * 0.5) / self.size[0] * cells, (at[1] - self.middle[1] + self.size[1] * 0.5) / self.size[1] * cells];
        let near = |v: f32| (v.round() - v).abs() < 0.01 && (0.0..=cells).contains(&v.round());
        (near(g[0]) && near(g[1])).then(|| (g[0].round() as u32, g[1].round() as u32))
    }
}

/// Makes the samples of `a` and `b` that stand at the same place (their shared edge) agree: each
/// such pair takes the average of their heights and of their layer weights, and is a hole when
/// either was. Both maps must hold heights of the same scale (Terrains of the same height, at the
/// same level). Returns how many pairs it found.
pub fn stitch(a: &mut HeightMap, at_a: Placed, b: &mut HeightMap, at_b: Placed) -> usize {
    let (ra, rb) = (a.resolution, b.resolution);
    // Only the edges can be shared; a side's samples are checked against the other map.
    let edge = |r: u32| {
        let last = r - 1;
        (0..r).flat_map(move |i| [(i, 0), (i, last), (0, i), (last, i)])
    };
    let mut seen = std::collections::HashSet::new();
    let mut pairs: Vec<(usize, usize, [u32; 4])> = Vec::new();
    for (x, z) in edge(ra) {
        if let Some((bx, bz)) = at_b.sample_at(rb, at_a.sample(ra, x, z))
            && seen.insert(a.index(x, z))
        {
            pairs.push((a.index(x, z), b.index(bx, bz), [x, z, bx, bz]));
        }
    }
    // The samples that changed, to mark for drawing again.
    let (mut lo_a, mut hi_a, mut lo_b, mut hi_b) = ([u32::MAX; 2], [0; 2], [u32::MAX; 2], [0; 2]);
    for &(i, j, [x, z, bx, bz]) in &pairs {
        if a.heights[i] == b.heights[j] && a.weights[i] == b.weights[j] && a.holes[i] == b.holes[j] {
            continue;
        }
        let height = (a.heights[i] + b.heights[j]) * 0.5;
        let mut weights = [0.0; MAX_LAYERS];
        for (w, (p, q)) in weights.iter_mut().zip(a.weights[i].iter().zip(b.weights[j])) {
            *w = (p + q) * 0.5;
        }
        let weights = normalised(weights);
        let hole = a.holes[i] || b.holes[j];
        (a.heights[i], a.weights[i], a.holes[i]) = (height, weights, hole);
        (b.heights[j], b.weights[j], b.holes[j]) = (height, weights, hole);
        (lo_a, hi_a) = ([lo_a[0].min(x), lo_a[1].min(z)], [hi_a[0].max(x), hi_a[1].max(z)]);
        (lo_b, hi_b) = ([lo_b[0].min(bx), lo_b[1].min(bz)], [hi_b[0].max(bx), hi_b[1].max(bz)]);
    }
    if lo_a[0] != u32::MAX {
        a.touch(lo_a, hi_a);
        b.touch(lo_b, hi_b);
    }
    pairs.len()
}

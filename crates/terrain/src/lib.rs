//! L4: optional terrain and scattering (`docs/roadmap.md`, M15). Enabled in the engine with the
//! `terrain` feature; the Terrain and Scatter components themselves are in `bayleaf-scene`.
//!
//! - [`HeightMap`]: a Terrain's heights, layer weights and holes, kept in a `.bterrain` file next
//!   to the scene; [`import`] reads heights from a grey image.
//! - [`brush`]: raise, lower, smooth, flatten and paint, with radius, strength and falloff.
//! - [`mesh`]: the map cut into chunks, each with simpler copies for far away.
//! - [`scatter`]: things placed by density or painted, over a terrain or a flat area.
//! - [`draw`]: what a frame draws of them: chunks culled to the view at their level of detail,
//!   blended by the splat material, and scattered things instanced and faded with distance.
//! - [`card`]: far cards' pictures taken round a scattered thing's model.
//! - [`tiles`]: a ground of several maps side by side, split from one and kept seamless.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod brush;
pub mod card;
pub mod draw;
pub mod import;
pub mod mesh;
pub mod scatter;
pub mod tiles;

use std::path::Path;

use bayleaf_scene::terrain::{MAX_LAYERS, Terrain};

/// Fewest and most height samples along a map's side.
pub const RESOLUTION: (u32, u32) = (2, 4097);
/// The samples along a side a new map has unless asked for another.
pub const DEFAULT_RESOLUTION: u32 = 129;
/// Cells along the side of the blocks edits are tracked in (see [`HeightMap::stamp_of`]).
pub const TILE: u32 = 16;

const MAGIC: &[u8; 4] = b"BTRN";
/// The size of a `.bterrain` file of the largest map: its header, then a height, the layer weights
/// and a hole byte for each sample.
pub const MAX_FILE_BYTES: u64 = 16 + (RESOLUTION.1 as u64).pow(2) * (4 * (1 + MAX_LAYERS as u64) + 1);
/// The file format's version; a change bumps it. Version 1 had no holes; it still reads, without any.
pub const VERSION: u32 = 2;

/// A Terrain's heights (0 to 1 of its height), the weight of each material layer and whether it is
/// cut out (a hole), one of each per sample, in rows along Z of samples along X. The weights of a
/// sample add up to 1. A cell (the square between four samples) with a hole at any corner is left
/// out: not drawn, not collided with.
#[derive(Clone, Debug)]
pub struct HeightMap {
    resolution: u32,
    heights: Vec<f32>,
    weights: Vec<[f32; MAX_LAYERS]>,
    holes: Vec<bool>,
    /// For each [`TILE`]-cell block, the edit that last changed it (0 for none), so drawing makes
    /// again only the chunks that changed.
    stamps: Vec<u64>,
    edits: u64,
}

impl PartialEq for HeightMap {
    fn eq(&self, other: &Self) -> bool {
        self.resolution == other.resolution && self.heights == other.heights && self.weights == other.weights && self.holes == other.holes
    }
}

impl HeightMap {
    /// A flat map at height 0, all of it the first layer.
    pub fn flat(resolution: u32) -> Result<Self, String> {
        check_resolution(resolution)?;
        let count = (resolution as usize).pow(2);
        Ok(Self::from_parts(resolution, vec![0.0; count], vec![[1.0, 0.0, 0.0, 0.0]; count]))
    }

    /// A flat map of [`DEFAULT_RESOLUTION`] samples a side: what a Terrain without a file shows.
    pub fn flat_default() -> Self {
        let count = (DEFAULT_RESOLUTION as usize).pow(2);
        Self::from_parts(DEFAULT_RESOLUTION, vec![0.0; count], vec![[1.0, 0.0, 0.0, 0.0]; count])
    }

    fn from_parts(resolution: u32, heights: Vec<f32>, weights: Vec<[f32; MAX_LAYERS]>) -> Self {
        let tiles = resolution.div_ceil(TILE) as usize;
        let holes = vec![false; heights.len()];
        Self { resolution, heights, weights, holes, stamps: vec![0; tiles * tiles], edits: 0 }
    }

    pub fn resolution(&self) -> u32 {
        self.resolution
    }

    /// How many edits have changed it since it was read or made.
    pub fn edits(&self) -> u64 {
        self.edits
    }

    /// The heights, rows along Z of samples along X, each 0 to 1.
    pub fn heights(&self) -> &[f32] {
        &self.heights
    }

    /// The layer weights, as the heights.
    pub fn weights(&self) -> &[[f32; MAX_LAYERS]] {
        &self.weights
    }

    /// Whether each sample is cut out, as the heights.
    pub fn holes(&self) -> &[bool] {
        &self.holes
    }

    /// Whether any sample is cut out.
    pub fn has_holes(&self) -> bool {
        self.holes.contains(&true)
    }

    /// Whether the cell from sample (`x`, `z`) to (`x + 1`, `z + 1`) is left out: a hole at any of
    /// its corners. Samples past the map's edge are not holes.
    pub fn cell_is_hole(&self, x: u32, z: u32) -> bool {
        let last = self.resolution - 1;
        [(x, z), (x + 1, z), (x, z + 1), (x + 1, z + 1)].iter().any(|&(a, b)| a <= last && b <= last && self.holes[self.index(a, b)])
    }

    /// Whether any cell from sample `from` to `to` (corners included) is left out.
    pub fn hole_in(&self, from: [u32; 2], to: [u32; 2]) -> bool {
        let last = self.resolution - 1;
        (from[1]..=to[1].min(last)).any(|z| (from[0]..=to[0].min(last)).any(|x| self.holes[self.index(x, z)]))
    }

    /// Puts in `heights` (0 to 1, as [`Self::heights`]) as a whole, keeping the weights and holes:
    /// an imported height map. Refused when there are not as many as the map has samples or one
    /// is outside 0 to 1.
    pub fn set_heights(&mut self, heights: Vec<f32>) -> Result<(), String> {
        if heights.len() != self.heights.len() {
            return Err(format!("{} heights for a map of {} samples", heights.len(), self.heights.len()));
        }
        if !heights.iter().all(|h| (0.0..=1.0).contains(h)) {
            return Err("heights must be between 0 and 1".to_owned());
        }
        self.heights = heights;
        let last = self.resolution - 1;
        self.touch([0, 0], [last, last]);
        Ok(())
    }

    pub fn index(&self, x: u32, z: u32) -> usize {
        z as usize * self.resolution as usize + x as usize
    }

    /// The height at sample (`x`, `z`), clamped to the map.
    pub fn at(&self, x: i64, z: i64) -> f32 {
        let last = i64::from(self.resolution) - 1;
        self.heights[self.index(x.clamp(0, last) as u32, z.clamp(0, last) as u32)]
    }

    /// The edit that last changed the block of cells holding sample (`x`, `z`); 0 if none has.
    pub fn stamp_of(&self, x: u32, z: u32) -> u64 {
        let tiles = self.resolution.div_ceil(TILE);
        let (tx, tz) = ((x / TILE).min(tiles - 1), (z / TILE).min(tiles - 1));
        self.stamps[(tz * tiles + tx) as usize]
    }

    /// The latest edit stamp in the samples from `from` to `to` (corners included).
    pub fn stamp_in(&self, from: [u32; 2], to: [u32; 2]) -> u64 {
        let tiles = self.resolution.div_ceil(TILE);
        let mut latest = 0;
        for tz in (from[1] / TILE)..=(to[1] / TILE).min(tiles - 1) {
            for tx in (from[0] / TILE)..=(to[0] / TILE).min(tiles - 1) {
                latest = latest.max(self.stamps[(tz * tiles + tx) as usize]);
            }
        }
        latest
    }

    /// Marks the samples from `from` to `to` changed by a new edit. A brush changes samples one
    /// past its rectangle too, through their normals, so the blocks touching it count as changed.
    fn touch(&mut self, from: [u32; 2], to: [u32; 2]) {
        self.edits += 1;
        let tiles = self.resolution.div_ceil(TILE);
        let lo = |v: u32| v.saturating_sub(1) / TILE;
        let hi = |v: u32| ((v + 1) / TILE).min(tiles - 1);
        for tz in lo(from[1])..=hi(to[1]) {
            for tx in lo(from[0])..=hi(to[0]) {
                self.stamps[(tz * tiles + tx) as usize] = self.edits;
            }
        }
    }

    /// Reads a `.bterrain` file's bytes.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let mut at = 0usize;
        let mut take = |n: usize| -> Result<&[u8], String> {
            let part = bytes.get(at..at + n).ok_or("the file ends too soon")?;
            at += n;
            Ok(part)
        };
        if take(4)? != MAGIC {
            return Err("not a height map (.bterrain) file".to_owned());
        }
        let word = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let version = word(take(4)?);
        if !(1..=VERSION).contains(&version) {
            return Err(format!("height map version {version} is not supported (this engine reads version {VERSION})"));
        }
        let resolution = word(take(4)?);
        check_resolution(resolution)?;
        let layers = word(take(4)?) as usize;
        if layers != MAX_LAYERS {
            return Err(format!("a height map has {MAX_LAYERS} layer weights a sample, not {layers}"));
        }
        let count = (resolution as usize).pow(2);
        let floats = |b: &[u8]| -> Vec<f32> { b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect() };
        let heights = floats(take(count * 4)?);
        let flat = floats(take(count * 4 * MAX_LAYERS)?);
        // Version 1 had no holes.
        let holes = if version >= 2 { take(count)?.to_vec() } else { vec![0; count] };
        if at != bytes.len() {
            return Err("the file has more bytes than its samples".to_owned());
        }
        if !heights.iter().all(|h| (0.0..=1.0).contains(h)) {
            return Err("heights must be between 0 and 1".to_owned());
        }
        if !flat.iter().all(|w| (0.0..=1.0).contains(w)) {
            return Err("layer weights must be between 0 and 1".to_owned());
        }
        if !holes.iter().all(|h| *h <= 1) {
            return Err("a hole is 0 or 1".to_owned());
        }
        let weights = flat.as_chunks::<MAX_LAYERS>().0.iter().map(|w| normalised(*w)).collect();
        let mut map = Self::from_parts(resolution, heights, weights);
        map.holes = holes.iter().map(|h| *h == 1).collect();
        Ok(map)
    }

    /// The `.bterrain` file's bytes: `BTRN`, the version, the resolution and the number of layer
    /// weights a sample (4), as little-endian 32-bit numbers; then every height and every
    /// sample's weights, as little-endian 32-bit floats, and a byte for each sample, 1 where it
    /// is a hole and 0 elsewhere; all in rows along Z of samples along X.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + self.heights.len() * (4 * (1 + MAX_LAYERS) + 1));
        out.extend_from_slice(MAGIC);
        for word in [VERSION, self.resolution, MAX_LAYERS as u32] {
            out.extend_from_slice(&word.to_le_bytes());
        }
        for h in &self.heights {
            out.extend_from_slice(&h.to_le_bytes());
        }
        for w in self.weights.iter().flatten() {
            out.extend_from_slice(&w.to_le_bytes());
        }
        out.extend(self.holes.iter().map(|h| u8::from(*h)));
        out
    }

    /// Reads a `.bterrain` file; one larger than the largest map is refused before it is read.
    pub fn load(path: &Path) -> Result<Self, String> {
        let len = bayleaf_core::files::len(path).map_err(|e| e.to_string())?;
        if len > MAX_FILE_BYTES {
            return Err(format!("the file is too large for a height map ({len} bytes, at most {MAX_FILE_BYTES})"));
        }
        let bytes = bayleaf_core::files::read(path).map_err(|e| e.to_string())?;
        Self::from_bytes(&bytes)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        bayleaf_core::files::write(path, self.to_bytes()).map_err(|e| e.to_string())
    }
}

fn check_resolution(resolution: u32) -> Result<(), String> {
    if (RESOLUTION.0..=RESOLUTION.1).contains(&resolution) {
        Ok(())
    } else {
        Err(format!("a height map has {} to {} samples along a side", RESOLUTION.0, RESOLUTION.1))
    }
}

/// `w` scaled to add up to 1; all on the first layer when it adds up to nothing.
pub fn normalised(w: [f32; MAX_LAYERS]) -> [f32; MAX_LAYERS] {
    let w = w.map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 });
    let sum: f32 = w.iter().sum();
    if sum <= 1e-6 { [1.0, 0.0, 0.0, 0.0] } else { w.map(|v| v / sum) }
}

/// A height map laid out as a Terrain lays it: centred on the object, `size` wide and deep, from
/// 0 up to `height`. Positions are in the object's own space.
#[derive(Clone, Copy, Debug)]
pub struct Ground<'a> {
    pub map: &'a HeightMap,
    pub size: [f32; 2],
    pub height: f32,
}

impl<'a> Ground<'a> {
    pub fn new(map: &'a HeightMap, terrain: &Terrain) -> Self {
        Self { map, size: terrain.size, height: terrain.height }
    }

    /// World units between samples along X and along Z.
    pub fn spacing(&self) -> [f32; 2] {
        let cells = (self.map.resolution - 1) as f32;
        [self.size[0] / cells, self.size[1] / cells]
    }

    /// Where sample (`x`, `z`) stands.
    pub fn position(&self, x: u32, z: u32) -> [f32; 3] {
        let [dx, dz] = self.spacing();
        [x as f32 * dx - self.size[0] * 0.5, self.map.heights[self.map.index(x, z)] * self.height, z as f32 * dz - self.size[1] * 0.5]
    }

    /// The sample coordinates of the point (`x`, `z`), not clamped (fractions between samples).
    pub fn grid(&self, x: f32, z: f32) -> [f32; 2] {
        let [dx, dz] = self.spacing();
        [(x + self.size[0] * 0.5) / dx, (z + self.size[1] * 0.5) / dz]
    }

    /// Whether the point (`x`, `z`) is over the terrain.
    pub fn covers(&self, x: f32, z: f32) -> bool {
        x.abs() <= self.size[0] * 0.5 && z.abs() <= self.size[1] * 0.5
    }

    /// Whether the point (`x`, `z`) is over a hole (a cell left out); past the edge it is not.
    pub fn hole_at(&self, x: f32, z: f32) -> bool {
        if !self.covers(x, z) {
            return false;
        }
        let last = (self.map.resolution - 1) as f32;
        let [gx, gz] = self.grid(x, z);
        let cell = |g: f32| g.floor().clamp(0.0, (last - 1.0).max(0.0)) as u32;
        self.map.cell_is_hole(cell(gx), cell(gz))
    }

    /// The height at the point (`x`, `z`), between the samples round it; the edge's past it.
    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        self.blend(x, z, |s, i, j| s.map.at(i, j)) * self.height
    }

    /// The layer weights at the point (`x`, `z`), as [`Self::height_at`].
    pub fn weights_at(&self, x: f32, z: f32) -> [f32; MAX_LAYERS] {
        let mut out = [0.0; MAX_LAYERS];
        for (layer, w) in out.iter_mut().enumerate() {
            *w = self.blend(x, z, |s, i, j| {
                let last = i64::from(s.map.resolution) - 1;
                s.map.weights[s.map.index(i.clamp(0, last) as u32, j.clamp(0, last) as u32)][layer]
            });
        }
        normalised(out)
    }

    fn blend(&self, x: f32, z: f32, value: impl Fn(&Self, i64, i64) -> f32) -> f32 {
        let last = (self.map.resolution - 1) as f32;
        let [gx, gz] = self.grid(x, z);
        let (gx, gz) = (gx.clamp(0.0, last), gz.clamp(0.0, last));
        let (i, j) = (gx.floor(), gz.floor());
        let (fx, fz) = (gx - i, gz - j);
        let (i, j) = (i as i64, j as i64);
        let top = value(self, i, j) * (1.0 - fx) + value(self, i + 1, j) * fx;
        let bottom = value(self, i, j + 1) * (1.0 - fx) + value(self, i + 1, j + 1) * fx;
        top * (1.0 - fz) + bottom * fz
    }

    /// The surface's up direction at sample (`x`, `z`), from its neighbours' heights.
    pub fn normal(&self, x: u32, z: u32) -> [f32; 3] {
        let [dx, dz] = self.spacing();
        let (x, z) = (i64::from(x), i64::from(z));
        let sx = (self.map.at(x + 1, z) - self.map.at(x - 1, z)) * self.height / (2.0 * dx);
        let sz = (self.map.at(x, z + 1) - self.map.at(x, z - 1)) * self.height / (2.0 * dz);
        let n = [-sx, 1.0, -sz];
        let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        n.map(|v| v / length)
    }

    /// The up direction at the point (`x`, `z`), from the nearest sample.
    pub fn normal_at(&self, x: f32, z: f32) -> [f32; 3] {
        let last = (self.map.resolution - 1) as f32;
        let [gx, gz] = self.grid(x, z);
        self.normal(gx.round().clamp(0.0, last) as u32, gz.round().clamp(0.0, last) as u32)
    }

    /// Where a ray from `origin` along `direction` (the object's space) first meets the surface,
    /// within `max` lengths of `direction`; `None` if it misses. It passes through holes.
    pub fn raycast(&self, origin: [f32; 3], direction: [f32; 3], max: f32) -> Option<[f32; 3]> {
        let along = |t: f32| [origin[0] + direction[0] * t, origin[1] + direction[1] * t, origin[2] + direction[2] * t];
        let length = (direction[0] * direction[0] + direction[1] * direction[1] + direction[2] * direction[2]).sqrt();
        if !(length > 1e-9 && max.is_finite() && max > 0.0) {
            return None;
        }
        // The part of the ray over the terrain's box.
        let lo = [-self.size[0] * 0.5, -1e-3, -self.size[1] * 0.5];
        let hi = [self.size[0] * 0.5, self.height + 1e-3, self.size[1] * 0.5];
        let (mut enter, mut leave) = (0.0f32, max);
        for axis in 0..3 {
            if direction[axis].abs() < 1e-12 {
                if origin[axis] < lo[axis] || origin[axis] > hi[axis] {
                    return None;
                }
                continue;
            }
            let (a, b) = ((lo[axis] - origin[axis]) / direction[axis], (hi[axis] - origin[axis]) / direction[axis]);
            enter = enter.max(a.min(b));
            leave = leave.min(a.max(b));
        }
        if enter > leave {
            return None;
        }
        // March in steps of half a cell, then halve the step that crosses the surface.
        let [dx, dz] = self.spacing();
        let step = (dx.min(dz) * 0.5 / length).max((leave - enter) / 100_000.0);
        // Over a hole the ground is not there: the ray counts as above it.
        let holes = self.map.has_holes();
        let above = |t: f32| {
            let p = along(t);
            if holes && self.hole_at(p[0], p[2]) {
                return f32::MAX;
            }
            p[1] - self.height_at(p[0], p[2])
        };
        let mut t = enter;
        if above(t) <= 0.0 {
            return Some(along(t));
        }
        while t < leave {
            let next = (t + step).min(leave);
            if above(next) <= 0.0 {
                let (mut a, mut b) = (t, next);
                for _ in 0..24 {
                    let mid = (a + b) * 0.5;
                    if above(mid) <= 0.0 { b = mid } else { a = mid }
                }
                return Some(along(b));
            }
            t = next;
        }
        None
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_holes;
#[cfg(test)]
mod tests_limits;

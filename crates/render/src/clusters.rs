//! Many lights: past the first [`MAX_LIGHTS`] (which light every point, and may cast shadows),
//! point and spot lights are sorted into clusters, the view cut into tiles across the screen and
//! slices of depth, so each pixel works out only the lights that can reach its cluster. The
//! clusters are found here, on the CPU, and handed to the shaders in two textures (which every
//! device reads, the web's included): the lights, four texels each, and a table of each cluster's
//! lights. The table starts with one texel a cluster (where its lights start in the list after,
//! and how many), so a frame uploads only the rows its lights fill, and nothing when they and the
//! camera stay as they were.

use bayleaf_core::math::{Vec3, Vec4};

use crate::extract::{CameraView, LightItem, LightKind, MAX_LIGHTS};

/// Tiles across and down the screen, and slices of depth.
pub const TILES_X: u32 = 16;
pub const TILES_Y: u32 = 9;
pub const SLICES: u32 = 24;
pub const CLUSTERS: usize = (TILES_X * TILES_Y * SLICES) as usize;
/// Most lights a cluster holds: those nearest the camera.
pub const MAX_PER_CLUSTER: usize = 31;
/// Lights past the first [`MAX_LIGHTS`] a frame draws.
pub const MAX_EXTRA_LIGHTS: usize = 1016;
/// Texels across a row of the cluster table.
pub const TABLE_WIDTH: u32 = 1024;
/// Rows of the table's start, one texel a cluster: where its lights start after the start's rows
/// (shifted up by 8 bits), and how many there are (the low 8 bits).
pub const HEADER_ROWS: u32 = CLUSTERS.div_ceil(TABLE_WIDTH as usize) as u32;
/// Rows of the whole cluster table, the start's and room for every cluster full.
pub const TABLE_ROWS: u32 = HEADER_ROWS + (CLUSTERS * MAX_PER_CLUSTER).div_ceil(TABLE_WIDTH as usize) as u32;
/// Texels of the table's start.
const HEADER: usize = HEADER_ROWS as usize * TABLE_WIDTH as usize;
/// The nearest depth the slices start from, in world units.
const NEAR: f32 = 0.1;

/// The clusters of one frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clusters {
    /// The lights past the first [`MAX_LIGHTS`], four texels each, as the shaders read them.
    pub lights: Vec<[f32; 4]>,
    /// The table: its start (a texel a cluster, see [`HEADER_ROWS`]), then the clusters' lights
    /// (indices in `lights`) one after another, filled out to whole rows of [`TABLE_WIDTH`].
    pub table: Vec<u32>,
    /// x: lights in `lights`, y: where the slices start, z: slices per unit of the depth's
    /// logarithm, w: 0.
    pub params: [f32; 4],
    /// A point's depth in view is this row's dot product with it (xyz) plus w.
    pub depth_row: [f32; 4],
}

impl Clusters {
    /// How many lights cluster `index` holds.
    pub fn count(&self, index: usize) -> usize {
        self.table.get(index).map_or(0, |c| (*c & 0xff) as usize)
    }

    /// The lights (indices into all of the frame's lights) cluster `index` holds.
    pub fn lights_in(&self, index: usize) -> Vec<usize> {
        let first = HEADER + self.table.get(index).map_or(0, |c| (*c >> 8) as usize);
        self.table[first..first + self.count(index)].iter().map(|i| *i as usize + MAX_LIGHTS).collect()
    }

    /// The table's rows with something in them, the ones to upload.
    pub fn rows(&self) -> u32 {
        (self.table.len() / TABLE_WIDTH as usize) as u32
    }

    /// The cluster a point `depth` units into the view, at `screen` (0 to 1 across, and down), is in.
    pub fn at(&self, screen: [f32; 2], depth: f32) -> usize {
        let x = ((screen[0] * TILES_X as f32).floor() as i64).clamp(0, i64::from(TILES_X) - 1) as u32;
        let y = ((screen[1] * TILES_Y as f32).floor() as i64).clamp(0, i64::from(TILES_Y) - 1) as u32;
        let z = slice(depth, self.params[1], self.params[2]);
        ((z * TILES_Y + y) * TILES_X + x) as usize
    }
}

/// The slice depth `depth` lies in, for slices starting at `near`, `per_log` slices a unit of
/// the depth's logarithm.
fn slice(depth: f32, near: f32, per_log: f32) -> u32 {
    let s = (depth.max(near) / near).ln() * per_log;
    if s.is_finite() { (s.max(0.0) as u32).min(SLICES - 1) } else { 0 }
}

/// The clusters of `lights` (the frame's, sun-like first) past the first [`MAX_LIGHTS`], seen by
/// `camera`. A cluster holds at most [`MAX_PER_CLUSTER`] lights, the nearest the camera first.
pub fn build(lights: &[LightItem], camera: &CameraView) -> Clusters {
    let view = camera.view;
    let row = view.row(2);
    let depth_row = [-row.x, -row.y, -row.z, -row.w];
    let extra: Vec<&LightItem> = lights.iter().skip(MAX_LIGHTS).filter(|l| l.kind != LightKind::Directional).take(MAX_EXTRA_LIGHTS).collect();
    if extra.is_empty() {
        return Clusters { depth_row, ..Clusters::default() };
    }
    // The slices reach from near the eye to the farthest any light reaches.
    let far = extra.iter().map(|l| -view.transform_point3(l.position).z + l.range.max(0.0)).fold(NEAR * 2.0, f32::max);
    let per_log = SLICES as f32 / (far / NEAR).ln().max(1e-3);
    // Each cluster's lights, in the lights' order (the nearest first), with room for as many as
    // it holds, and their count.
    let mut held = vec![0u32; CLUSTERS * MAX_PER_CLUSTER];
    let mut counts = vec![0u32; CLUSTERS];
    let mut texels = Vec::with_capacity(extra.len() * 4);
    let perspective = camera.proj.w_axis.w == 0.0;
    for (index, light) in extra.iter().enumerate() {
        let kind = if light.kind == LightKind::Spot { 2.0 } else { 1.0 };
        texels.push(light.direction.extend(kind).to_array());
        texels.push(light.position.extend(light.range).to_array());
        texels.push(light.radiance.extend(light.cos_outer).to_array());
        texels.push([light.cos_inner, 0.0, 0.0, 0.0]);
        let centre = view.transform_point3(light.position);
        let (depth, radius) = (-centre.z, light.range.max(0.0));
        if !(depth.is_finite() && radius.is_finite()) || depth + radius < 0.0 {
            continue;
        }
        let (first_slice, last_slice) = (slice(depth - radius, NEAR, per_log), slice(depth + radius, NEAR, per_log));
        // The tiles the sphere covers: all of them when it reaches past the eye's plane.
        let (mut lo, mut hi) = ([0.0f32, 0.0], [1.0f32, 1.0]);
        if !perspective || depth - radius > NEAR {
            let (mut min, mut max) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
            for i in 0..8 {
                let side = |bit: i32| if i & bit == 0 { -radius } else { radius };
                let corner = centre + Vec3::new(side(1), side(2), side(4));
                let clip = camera.proj * Vec4::new(corner.x, corner.y, corner.z, 1.0);
                let w = if perspective { clip.w.max(1e-6) } else { 1.0 };
                let screen = [clip.x / w * 0.5 + 0.5, 0.5 - clip.y / w * 0.5];
                for axis in 0..2 {
                    min[axis] = min[axis].min(screen[axis]);
                    max[axis] = max[axis].max(screen[axis]);
                }
            }
            if max[0] < 0.0 || max[1] < 0.0 || min[0] > 1.0 || min[1] > 1.0 {
                continue;
            }
            (lo, hi) = (min, max);
        }
        let tile = |v: f32, count: u32| ((v.clamp(0.0, 1.0) * count as f32).floor() as u32).min(count - 1);
        for z in first_slice..=last_slice {
            for y in tile(lo[1], TILES_Y)..=tile(hi[1], TILES_Y) {
                for x in tile(lo[0], TILES_X)..=tile(hi[0], TILES_X) {
                    let cluster = ((z * TILES_Y + y) * TILES_X + x) as usize;
                    let count = counts[cluster] as usize;
                    if count < MAX_PER_CLUSTER {
                        held[cluster * MAX_PER_CLUSTER + count] = index as u32;
                        counts[cluster] += 1;
                    }
                }
            }
        }
    }
    // The start: where each cluster's lights begin, and how many; then the lights, cluster by cluster.
    let total = counts.iter().sum::<u32>() as usize;
    let mut table = Vec::with_capacity(HEADER + total.div_ceil(TABLE_WIDTH as usize) * TABLE_WIDTH as usize);
    let mut first = 0u32;
    for count in &counts {
        table.push((first << 8) | count);
        first += count;
    }
    table.resize(HEADER, 0);
    for (cluster, count) in counts.iter().enumerate() {
        table.extend_from_slice(&held[cluster * MAX_PER_CLUSTER..cluster * MAX_PER_CLUSTER + *count as usize]);
    }
    table.resize(table.capacity(), 0);
    Clusters { lights: texels, table, params: [extra.len() as f32, NEAR, per_log, 0.0], depth_row }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(position: Vec3, range: f32) -> LightItem {
        LightItem { kind: LightKind::Point, position, direction: Vec3::NEG_Y, radiance: Vec3::ONE, range, cos_outer: -1.0, cos_inner: -1.0, shadows: false }
    }

    /// Where `point` is to the clusters: across and down the screen, and its depth.
    fn seen(camera: &CameraView, clusters: &Clusters, point: Vec3) -> usize {
        let clip = camera.proj * camera.view * point.extend(1.0);
        let screen = [clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5];
        let depth = Vec3::from_slice(&clusters.depth_row[..3]).dot(point) + clusters.depth_row[3];
        clusters.at(screen, depth)
    }

    #[test]
    fn each_point_s_cluster_holds_the_lights_that_reach_it_and_no_far_ones() {
        let camera = CameraView::look_at(Vec3::new(0.0, 5.0, 10.0), Vec3::ZERO, 60.0, 16.0 / 9.0);
        // Eight that light everything, then a row of small lights along the ground.
        let mut lights: Vec<LightItem> = (0..MAX_LIGHTS).map(|i| point(Vec3::new(i as f32, 50.0, 0.0), 1.0)).collect();
        let row: Vec<Vec3> = (0..40).map(|i| Vec3::new(i as f32 * 0.5 - 10.0, 0.0, 0.0)).collect();
        lights.extend(row.iter().map(|p| point(*p, 1.0)));
        let clusters = build(&lights, &camera);
        assert_eq!(clusters.params[0] as usize, 40);
        for (i, p) in row.iter().enumerate() {
            // Points within a light's reach find it in their cluster.
            for offset in [Vec3::ZERO, Vec3::new(0.6, 0.0, 0.0), Vec3::new(0.0, 0.0, 0.7)] {
                let held = clusters.lights_in(seen(&camera, &clusters, *p + offset));
                assert!(held.contains(&(MAX_LIGHTS + i)), "light {i} reaches {:?} but its cluster holds {held:?}", *p + offset);
            }
        }
        // Far from the row, nothing.
        let away = clusters.lights_in(seen(&camera, &clusters, Vec3::new(0.0, 0.0, -30.0)));
        assert!(away.is_empty(), "{away:?}");
        let busiest = (0..CLUSTERS).map(|c| clusters.count(c)).max().unwrap_or(0);
        assert!(busiest < 12, "a cluster holds only the few lights near it: {busiest}");
        assert!(clusters.rows() < TABLE_ROWS / 4, "a few small lights fill only a few of the table's rows: {}", clusters.rows());
    }

    #[test]
    fn a_light_behind_the_eye_or_without_extra_lights_fills_no_cluster() {
        let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, 60.0, 1.0);
        let few: Vec<LightItem> = (0..3).map(|i| point(Vec3::new(i as f32, 0.0, 0.0), 2.0)).collect();
        let none = build(&few, &camera);
        assert!(none.table.is_empty() && none.params[0] == 0.0, "the first lights light everything already");
        let mut behind: Vec<LightItem> = (0..MAX_LIGHTS).map(|_| point(Vec3::ZERO, 1.0)).collect();
        behind.push(point(Vec3::new(0.0, 0.0, 30.0), 2.0));
        let clusters = build(&behind, &camera);
        assert!((0..CLUSTERS).all(|c| clusters.count(c) == 0), "a light behind the eye reaches nothing it sees");
    }
}

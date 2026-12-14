//! Brushes that sculpt and paint a [`HeightMap`]: raise, lower, smooth, flatten, paint a layer and
//! cut or fill holes, each round a point with a radius, a strength and a falloff.

use bayleaf_scene::terrain::MAX_LAYERS;

use crate::{Ground, HeightMap, normalised};

/// What a brush does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    /// Up by `strength` world units at the middle of each point.
    Raise,
    /// Down by `strength` world units at the middle of each point.
    Lower,
    /// Toward the average of the neighbours, by `strength` (0 to 1).
    Smooth,
    /// Toward this height in world units, by `strength` (0 to 1).
    Flatten(f32),
    /// More of this layer, by `strength` (0 to 1), the others less, so the weights still add up to 1.
    Paint(usize),
    /// Cuts holes (`true`) or fills them again (`false`) where the brush reaches at least half way
    /// (its falloff softens the edge's place, not the hole).
    Hole(bool),
}

/// A brush: what it does, how far it reaches (world units), how much it does and how softly its
/// edge fades (0 a hard edge, 1 fading all the way from the middle).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    pub tool: Tool,
    pub radius: f32,
    pub strength: f32,
    pub falloff: f32,
}

/// Largest brush strength for raising and lowering, in world units a point.
pub const MAX_STRENGTH: f32 = 10_000.0;

/// Most sample visits one [`apply`] may make, all its points together (see [`work`]): a few
/// dabs over the largest map, so one request cannot keep the session busy for long.
pub const MAX_WORK: u64 = 1 << 27;

impl Brush {
    pub fn check(&self) -> Result<(), String> {
        if !(self.radius.is_finite() && self.radius > 0.0 && self.radius <= 100_000.0) {
            return Err("radius must be more than 0 and at most 100000".to_owned());
        }
        let most = if matches!(self.tool, Tool::Raise | Tool::Lower) { MAX_STRENGTH } else { 1.0 };
        if !(self.strength.is_finite() && (0.0..=most).contains(&self.strength)) {
            return Err(format!("strength must be between 0 and {most}"));
        }
        if !(self.falloff.is_finite() && (0.0..=1.0).contains(&self.falloff)) {
            return Err("falloff must be between 0 and 1".to_owned());
        }
        match self.tool {
            Tool::Flatten(h) if !h.is_finite() => Err("the height to flatten to must be a finite number".to_owned()),
            Tool::Paint(layer) if layer >= MAX_LAYERS => Err(format!("a terrain has at most {MAX_LAYERS} layers")),
            _ => Ok(()),
        }
    }

    /// How much of the brush reaches `distance` from its middle: 1 inside the hard part, then
    /// down to 0 at the radius along a smooth curve.
    pub fn reach(&self, distance: f32) -> f32 {
        if distance > self.radius {
            return 0.0;
        }
        let inner = self.radius * (1.0 - self.falloff);
        if distance <= inner {
            return 1.0;
        }
        let t = ((distance - inner) / (self.radius - inner).max(1e-6)).clamp(0.0, 1.0);
        1.0 - t * t * (3.0 - 2.0 * t)
    }
}

/// The samples a brush at the point (`x`, `z`) may change: the corners of their rectangle, or
/// `None` when it does not reach the map.
fn reach_rect(ground: &Ground, brush: &Brush, x: f32, z: f32) -> Option<([u32; 2], [u32; 2])> {
    let [dx, dz] = ground.spacing();
    let [gx, gz] = ground.grid(x, z);
    let (rx, rz) = (brush.radius / dx, brush.radius / dz);
    let last = (ground.map.resolution() - 1) as f32;
    let (x0, x1) = ((gx - rx).ceil().max(0.0), (gx + rx).floor().min(last));
    let (z0, z1) = ((gz - rz).ceil().max(0.0), (gz + rz).floor().min(last));
    if !(x0 <= x1 && z0 <= z1) {
        return None;
    }
    Some(([x0 as u32, z0 as u32], [x1 as u32, z1 as u32]))
}

/// How many samples [`apply`] would visit for `brush` at `points`: the sizes of the rectangles
/// each point reaches, added up. Compare with [`MAX_WORK`] before applying.
pub fn work(map: &HeightMap, size: [f32; 2], brush: &Brush, points: &[[f32; 2]]) -> u64 {
    let ground = Ground { map, size, height: 0.0 };
    points
        .iter()
        .filter(|[x, z]| x.is_finite() && z.is_finite())
        .filter_map(|&[x, z]| reach_rect(&ground, brush, x, z))
        .map(|(from, to)| u64::from(to[0] - from[0] + 1) * u64::from(to[1] - from[1] + 1))
        .fold(0u64, u64::saturating_add)
}

/// Applies `brush` at each of `points` (the object's X and Z) in turn; a point that is not a
/// finite number is skipped. Returns how many samples it changed.
pub fn apply(map: &mut HeightMap, size: [f32; 2], height: f32, brush: &Brush, points: &[[f32; 2]]) -> usize {
    let mut changed = 0;
    for &[x, z] in points {
        // A NaN point would reach the whole map (its rectangle's bounds clamp to the edges).
        if !(x.is_finite() && z.is_finite()) {
            continue;
        }
        let ground = Ground { map: &*map, size, height };
        let Some((from, to)) = reach_rect(&ground, brush, x, z) else { continue };
        let [dx, dz] = ground.spacing();
        let resolution = map.resolution;
        // Smoothing reads the heights as they were before this point: the rectangle and one
        // sample round it.
        let last = resolution - 1;
        let (lo, hi) = ([from[0].saturating_sub(1), from[1].saturating_sub(1)], [(to[0] + 1).min(last), (to[1] + 1).min(last)]);
        let width = (hi[0] - lo[0] + 1) as usize;
        let before: Vec<f32> = if brush.tool == Tool::Smooth {
            (lo[1]..=hi[1]).flat_map(|b| (lo[0]..=hi[0]).map(move |a| (a, b))).map(|(a, b)| map.heights[map.index(a, b)]).collect()
        } else {
            Vec::new()
        };
        let mut touched = false;
        for j in from[1]..=to[1] {
            for i in from[0]..=to[0] {
                let px = i as f32 * dx - size[0] * 0.5;
                let pz = j as f32 * dz - size[1] * 0.5;
                let reach = brush.reach(((px - x).powi(2) + (pz - z).powi(2)).sqrt());
                if reach <= 0.0 {
                    continue;
                }
                let k = j as usize * resolution as usize + i as usize;
                let amount = (brush.strength * reach).clamp(0.0, 1.0);
                match brush.tool {
                    Tool::Raise | Tool::Lower if height > 0.0 => {
                        let sign = if brush.tool == Tool::Raise { 1.0 } else { -1.0 };
                        map.heights[k] = (map.heights[k] + sign * brush.strength * reach / height).clamp(0.0, 1.0);
                    }
                    Tool::Raise | Tool::Lower => continue,
                    Tool::Smooth => {
                        let at = |a: u32, b: u32| before[(b.clamp(lo[1], hi[1]) - lo[1]) as usize * width + (a.clamp(lo[0], hi[0]) - lo[0]) as usize];
                        let mut sum = 0.0;
                        for b in [j.saturating_sub(1), j, j + 1] {
                            for a in [i.saturating_sub(1), i, i + 1] {
                                sum += at(a, b);
                            }
                        }
                        map.heights[k] += (sum / 9.0 - map.heights[k]) * amount;
                    }
                    Tool::Flatten(target) => {
                        let target = if height > 0.0 { (target / height).clamp(0.0, 1.0) } else { 0.0 };
                        map.heights[k] += (target - map.heights[k]) * amount;
                    }
                    Tool::Paint(layer) => {
                        let mut w = map.weights[k].map(|v| v * (1.0 - amount));
                        w[layer] += amount;
                        map.weights[k] = normalised(w);
                    }
                    Tool::Hole(cut) => {
                        if reach < 0.5 || map.holes[k] == cut {
                            continue;
                        }
                        map.holes[k] = cut;
                    }
                }
                touched = true;
                changed += 1;
            }
        }
        if touched {
            map.touch(from, to);
        }
    }
    changed
}

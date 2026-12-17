//! Where a Scatter's things stand: spread by each layer's density over the object's ground (its
//! Terrain, or a flat area), and painted by hand. Density scattering is the same every time for
//! the same seed, and each place depends only on its own cell, so it can be worked out a piece at
//! a time.

use bayleaf_scene::terrain::{MAX_PAINTED, Scatter, ScatterLayer, Terrain};

use crate::Ground;

/// Most things density scattering places for a whole Scatter, all its layers together; past it
/// every layer's spacing widens alike, so the layers keep their share.
pub const MAX_SCATTERED: usize = 400_000;

/// One thing placed, in the object's space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub layer: usize,
    pub position: [f32; 3],
    /// Which way its up points (straight up unless it follows the slope).
    pub up: [f32; 3],
    /// Its turn about its up axis, in radians.
    pub turn: f32,
    pub scale: f32,
}

/// What things are scattered over: a terrain, or a flat area centred on the object.
#[derive(Clone, Copy, Debug)]
pub enum Surface<'a> {
    Terrain(Ground<'a>, &'a Terrain),
    Flat([f32; 2]),
}

impl Surface<'_> {
    fn size(&self) -> [f32; 2] {
        match self {
            Surface::Terrain(ground, _) => ground.size,
            Surface::Flat(area) => *area,
        }
    }

    /// The height and up direction at the point (`x`, `z`), or `None` past the edge or over a hole.
    pub fn at(&self, x: f32, z: f32) -> Option<(f32, [f32; 3])> {
        match self {
            Surface::Terrain(ground, _) => (ground.covers(x, z) && !ground.hole_at(x, z)).then(|| (ground.height_at(x, z), ground.normal_at(x, z))),
            Surface::Flat([w, d]) => (x.abs() <= w * 0.5 && z.abs() <= d * 0.5).then_some((0.0, [0.0, 1.0, 0.0])),
        }
    }
}

/// A well-mixed number from `values`: the same values, the same number.
pub fn mix(values: &[u64]) -> u64 {
    let mut h = 0x243f_6a88_85a3_08d3u64;
    for &v in values {
        h ^= v.wrapping_add(0x9e37_79b9_7f4a_7c15).wrapping_add(h << 6).wrapping_add(h >> 2);
        h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        h ^= h >> 31;
    }
    h
}

/// 0 to 1 (not 1) from `h`'s `n`th part.
fn unit(h: u64, n: u64) -> f32 {
    (mix(&[h, n]) >> 40) as f32 / (1u64 << 24) as f32
}

/// A thing of `layer` at (`x`, `z`) on `surface`, turned and sized by `h`; `None` past the edge.
fn place(surface: &Surface, layer: usize, settings: &ScatterLayer, x: f32, z: f32, h: u64) -> Option<Placed> {
    let (y, normal) = surface.at(x, z)?;
    let up = if settings.follow_slope { normal } else { [0.0, 1.0, 0.0] };
    let [small, large] = settings.scale;
    Some(Placed { layer, position: [x, y, z], up, turn: unit(h, 3) * std::f32::consts::TAU, scale: small + (large - small) * unit(h, 4) })
}

/// The things `scatter` spreads by density over `surface`, layer by layer.
pub fn scattered(scatter: &Scatter, surface: &Surface) -> Vec<Placed> {
    let mut out = Vec::new();
    let [w, d] = surface.size();
    let cells = |s: f32| ((w / s).ceil() as usize).saturating_mul((d / s).ceil() as usize);
    // One cell each, jittered within it: a layer's spacing from its density, all of them wider
    // alike when the layers together would place more than [`MAX_SCATTERED`].
    let spacing = |density: f32| (100.0 / density).sqrt();
    let used = || scatter.layers.iter().filter(|l| l.density > 0.0).map(|l| spacing(l.density));
    let mut widen = 1.0f32;
    for _ in 0..64 {
        let total = used().fold(0usize, |sum, s| sum.saturating_add(cells(s * widen)));
        if total <= MAX_SCATTERED {
            break;
        }
        // A thin strip shrinks only along its length, so this may take more than one step.
        widen *= (total as f32 / MAX_SCATTERED as f32).sqrt().max(1.01) * 1.01;
    }
    for (layer, settings) in scatter.layers.iter().enumerate() {
        if settings.density <= 0.0 || w <= 0.0 || d <= 0.0 {
            continue;
        }
        let spacing = spacing(settings.density) * widen;
        let (nx, nz) = ((w / spacing).ceil() as u32, (d / spacing).ceil() as u32);
        let only = match surface {
            Surface::Terrain(_, terrain) if !settings.on_layer.is_empty() => match terrain.layers.iter().position(|l| l.name == settings.on_layer) {
                Some(index) => Some(index),
                // A layer the terrain does not have grows nothing.
                None => continue,
            },
            _ => None,
        };
        let steepest = settings.max_slope.to_radians().cos();
        for iz in 0..nz {
            for ix in 0..nx {
                let h = mix(&[u64::from(scatter.seed), layer as u64, u64::from(ix), u64::from(iz)]);
                let x = (ix as f32 + unit(h, 1)) * spacing - w * 0.5;
                let z = (iz as f32 + unit(h, 2)) * spacing - d * 0.5;
                let Some(placed) = place(surface, layer, settings, x, z, h) else { continue };
                let (_, normal) = surface.at(x, z).unwrap_or((0.0, [0.0, 1.0, 0.0]));
                if normal[1] < steepest - 1e-6 {
                    continue;
                }
                if let (Some(index), Surface::Terrain(ground, _)) = (only, surface)
                    && unit(h, 5) >= ground.weights_at(x, z)[index]
                {
                    continue;
                }
                if out.len() >= MAX_SCATTERED {
                    return out;
                }
                out.push(placed);
            }
        }
    }
    out
}

/// Painted one `i` as [`Placed`] (`[layer, x, y, z, turn, scale]` with the turn in degrees).
/// Following the slope, it leans with the surface it was dropped onto when that was kept
/// ([`Scatter::painted_up`]), else with `surface` under it.
pub fn painted(scatter: &Scatter, i: usize, surface: Option<&Surface>) -> Option<Placed> {
    let p = scatter.painted.get(i)?;
    let layer = p[0] as usize;
    let settings = scatter.layers.get(layer)?;
    let kept = scatter.painted_up_of(i).map(|u| {
        let length = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt();
        u.map(|v| v / length)
    });
    let up = match (kept, surface) {
        (Some(up), _) if settings.follow_slope && up.iter().all(|v| v.is_finite()) => up,
        (_, Some(surface)) if settings.follow_slope => surface.at(p[1], p[3]).map_or([0.0, 1.0, 0.0], |(_, n)| n),
        _ => [0.0, 1.0, 0.0],
    };
    Some(Placed { layer, position: [p[1], p[2], p[3]], up, turn: p[4].to_radians(), scale: p[5] })
}

/// A painting stroke: `count` things of `layer` placed at random within `radius` (along X and Z)
/// of each of `points` (the object's space). On a terrain they stand on its surface; elsewhere at
/// the point's height. Returns how many it placed (it stops at [`MAX_PAINTED`]).
pub fn paint(scatter: &mut Scatter, surface: Option<&Surface>, layer: usize, points: &[[f32; 3]], radius: f32, count: usize, seed: u64) -> usize {
    let Some(settings) = scatter.layers.get(layer).cloned() else { return 0 };
    let mut placed = 0;
    for (n, point) in points.iter().enumerate() {
        for k in 0..count {
            if scatter.painted.len() >= MAX_PAINTED {
                return placed;
            }
            let h = mix(&[seed, n as u64, k as u64, scatter.painted.len() as u64]);
            // Even over the disc: the distance from the middle goes as the square root.
            let (r, angle) = (radius * unit(h, 1).sqrt(), unit(h, 2) * std::f32::consts::TAU);
            let (x, z) = (point[0] + r * angle.cos(), point[2] + r * angle.sin());
            let y = match surface.and_then(|s| s.at(x, z)) {
                Some((y, _)) => y,
                None if matches!(surface, Some(Surface::Terrain(..))) => continue,
                None => point[1],
            };
            let [small, large] = settings.scale;
            let scale = small + (large - small) * unit(h, 4);
            scatter.painted.push([layer as f32, x, y, z, unit(h, 3) * 360.0, scale]);
            placed += 1;
        }
    }
    placed
}

/// A painting stroke onto any surface: as [`paint`], each spot within `radius` (along X and Z) of
/// a point, at the point's height, is put where `drop` lands it (the object's space), and left
/// out where it lands nowhere; the way the surface faces there, which `drop` gives too, is kept
/// for it to lean with ([`Scatter::painted_up`]). Returns how many it placed (it stops at
/// [`MAX_PAINTED`]).
pub fn paint_onto(
    scatter: &mut Scatter,
    layer: usize,
    points: &[[f32; 3]],
    radius: f32,
    count: usize,
    seed: u64,
    drop: impl Fn([f32; 3]) -> Option<([f32; 3], [f32; 3])>,
) -> usize {
    let Some(settings) = scatter.layers.get(layer).cloned() else { return 0 };
    let mut placed = 0;
    for (n, point) in points.iter().enumerate() {
        for k in 0..count {
            if scatter.painted.len() >= MAX_PAINTED {
                return placed;
            }
            let h = mix(&[seed, n as u64, k as u64, scatter.painted.len() as u64]);
            let (r, angle) = (radius * unit(h, 1).sqrt(), unit(h, 2) * std::f32::consts::TAU);
            let spot = [point[0] + r * angle.cos(), point[1], point[2] + r * angle.sin()];
            let Some((at, up)) = drop(spot).filter(|(p, _)| p.iter().all(|v| v.is_finite())) else { continue };
            let [small, large] = settings.scale;
            let scale = small + (large - small) * unit(h, 4);
            // Those painted before without an up keep none: `[0, 0, 0]` up to this one.
            let up = if up.iter().all(|v| v.is_finite()) && up.iter().any(|v| *v != 0.0) { up } else { [0.0; 3] };
            scatter.painted_up.resize(scatter.painted.len(), [0.0; 3]);
            scatter.painted.push([layer as f32, at[0], at[1], at[2], unit(h, 3) * 360.0, scale]);
            scatter.painted_up.push(up);
            placed += 1;
        }
    }
    placed
}

/// Takes away the painted things within `radius` (along X and Z) of each of `points`: those of
/// `layer`, or of every layer when it is `None`. Returns how many went.
pub fn erase(scatter: &mut Scatter, layer: Option<usize>, points: &[[f32; 3]], radius: f32) -> usize {
    let before = scatter.painted.len();
    let gone = |p: &[f32; 6]| {
        let mine = layer.is_none_or(|l| p[0] as usize == l);
        mine && points.iter().any(|c| (p[1] - c[0]).powi(2) + (p[3] - c[2]).powi(2) <= radius * radius)
    };
    // The ups kept go with their painted ones.
    let ups = std::mem::take(&mut scatter.painted_up);
    let (mut kept, mut kept_ups) = (Vec::with_capacity(before), Vec::with_capacity(ups.len()));
    for (i, p) in scatter.painted.iter().enumerate() {
        if gone(p) {
            continue;
        }
        kept.push(*p);
        if i < ups.len() {
            kept_ups.resize(kept.len() - 1, [0.0; 3]);
            kept_ups.push(ups[i]);
        }
    }
    scatter.painted = kept;
    scatter.painted_up = kept_ups;
    before - scatter.painted.len()
}

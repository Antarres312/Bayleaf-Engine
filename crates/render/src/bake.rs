//! Baking light for a Baked Light Area: at each point of a grid inside its box, rays go out in
//! every direction; those that leave the scene bring the sky's light, those that meet a shape
//! bring the light that shape gives back (the lights reaching it, past shadows, and on later
//! bounces the light the grid baked before), times its colour, and its own glow. What arrives is
//! kept as the first two bands of spherical harmonics, already turned into the light a matte
//! surface there gives back facing each way (see `bayleaf_scene::baked`).
//!
//! Points inside shapes (most of their rays meet back faces) take the light of the points around
//! them, so a wall through the grid does not darken what stands beside it. Where a ray meets a
//! shape with an image (or a model with colours on its vertices), the light it gives back takes the
//! colour of the image where the ray met it, not the image's average.
//!
//! A bake can run on a thread of its own: [`bake_watched`] counts the points it has worked out in a
//! [`BakeProgress`] and stops when asked to.

use std::collections::HashMap;
use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use bayleaf_core::math::{Mat4, Vec3};
use bayleaf_scene::baked::{BakedLight, PER_POINT};

use crate::extract::{Frame, LightKind};

/// How a box is baked: points along each side, bounces and rays from each point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BakeSettings {
    pub counts: [u32; 3],
    pub bounces: u32,
    pub rays: u32,
}

impl BakeSettings {
    /// The steps a bake of these settings takes: each point once a bounce.
    pub fn steps(&self) -> usize {
        let counts = self.counts.map(|c| c.max(1) as usize);
        counts[0] * counts[1] * counts[2] * self.bounces.max(1) as usize
    }
}

/// How far a bake running elsewhere is, and a way to stop it: shared between the thread that bakes
/// and the one that shows it.
#[derive(Debug, Default)]
pub struct BakeProgress {
    done: AtomicUsize,
    stop: AtomicBool,
}

impl BakeProgress {
    /// The steps done (see [`BakeSettings::steps`]), over every bake this progress has watched.
    pub fn done(&self) -> usize {
        self.done.load(Ordering::Relaxed)
    }

    /// Asks the bake to stop: it leaves the points it has not started.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// From a box of `size` (in its object's space) placed by `world`, 0 to 1 along each side, to where
/// `world` places it.
pub fn box_to(world: Mat4, size: [f32; 3]) -> Mat4 {
    world * Mat4::from_scale(Vec3::from(size)) * Mat4::from_translation(Vec3::splat(-0.5))
}

/// The share of a point's rays meeting back faces past which it counts as inside a shape.
const INSIDE: f32 = 0.25;
/// How far rays start off a surface, so they do not meet it again.
const NUDGE: f32 = 1e-3;
/// Farthest a ray looks.
const FAR: f32 = 1.0e6;

/// The light baked at the points of a box: `to_frame` takes a point of the box, 0 to 1 along
/// each side, into `frame`'s space.
pub fn bake(frame: &Frame, to_frame: Mat4, settings: BakeSettings) -> BakedLight {
    bake_counting(frame, to_frame, settings, &BakeProgress::default())
}

/// As [`bake`], counting each point worked out in `progress`; `None` when `progress` was asked to
/// stop before the bake finished.
pub fn bake_watched(frame: &Frame, to_frame: Mat4, settings: BakeSettings, progress: &BakeProgress) -> Option<BakedLight> {
    let baked = bake_counting(frame, to_frame, settings, progress);
    (!progress.stopped()).then_some(baked)
}

fn bake_counting(frame: &Frame, to_frame: Mat4, settings: BakeSettings, progress: &BakeProgress) -> BakedLight {
    let counts = settings.counts.map(|c| c.max(1));
    let points: Vec<Vec3> = grid(counts).map(|cell| to_frame.transform_point3(cell)).collect();
    let world = World::new(frame);
    let rays = directions(settings.rays.max(1));
    let mut light: Vec<f32> = Vec::new();
    for _ in 0..settings.bounces.max(1) {
        let before = Grid { counts, light: &light, from_frame: to_frame.inverse() };
        let results = in_parallel(&points, |p| {
            if progress.stopped() {
                return ([0.0; PER_POINT], false);
            }
            let gathered = world.gather(*p, &rays, &before);
            progress.done.fetch_add(1, Ordering::Relaxed);
            gathered
        });
        let inside: Vec<bool> = results.iter().map(|(_, inside)| *inside).collect();
        light = results.into_iter().flat_map(|(coefficients, _)| coefficients).collect();
        fill_inside(&mut light, &inside, counts);
    }
    BakedLight { counts, light }
}

/// The middle of each cell of a grid of `counts`, 0 to 1 along each side; x fastest.
fn grid(counts: [u32; 3]) -> impl Iterator<Item = Vec3> {
    let [nx, ny, nz] = counts;
    (0..nz).flat_map(move |z| {
        (0..ny).flat_map(move |y| (0..nx).map(move |x| Vec3::new((x as f32 + 0.5) / nx as f32, (y as f32 + 0.5) / ny as f32, (z as f32 + 0.5) / nz as f32)))
    })
}

/// `count` directions spread evenly over the sphere (a Fibonacci spiral).
fn directions(count: u32) -> Vec<Vec3> {
    let turn = PI * (3.0 - 5.0f32.sqrt());
    (0..count)
        .map(|i| {
            let y = 1.0 - 2.0 * (i as f32 + 0.5) / count as f32;
            let ring = (1.0 - y * y).max(0.0).sqrt();
            let angle = turn * i as f32;
            Vec3::new(angle.cos() * ring, y, angle.sin() * ring)
        })
        .collect()
}

/// The first two bands of spherical harmonics at direction `d`: constant, up, ahead, right.
fn bands(d: Vec3) -> [f32; 4] {
    [0.282_095, 0.488_603 * d.y, 0.488_603 * d.z, 0.488_603 * d.x]
}

/// Runs `work` for every point, on as many threads as the machine offers. A thread that fails
/// leaves its points at their default.
fn in_parallel<T: Send + Default>(points: &[Vec3], work: impl Fn(&Vec3) -> T + Sync) -> Vec<T> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(points.len().max(1));
    if threads <= 1 {
        return points.iter().map(work).collect();
    }
    let chunk = points.len().div_ceil(threads);
    std::thread::scope(|scope| {
        let work = &work;
        let handles: Vec<_> = points.chunks(chunk).map(|part| (part.len(), scope.spawn(move || part.iter().map(work).collect::<Vec<T>>()))).collect();
        handles.into_iter().flat_map(|(len, h)| h.join().unwrap_or_else(|_| (0..len).map(|_| T::default()).collect())).collect()
    })
}

/// Points inside shapes take the average of their neighbours outside, spreading inwards.
fn fill_inside(light: &mut [f32], inside: &[bool], counts: [u32; 3]) {
    let [nx, ny, nz] = counts.map(|c| c as i64);
    let mut known: Vec<bool> = inside.iter().map(|i| !i).collect();
    if !known.iter().any(|k| *k) {
        return;
    }
    let index = |x: i64, y: i64, z: i64| ((z * ny + y) * nx + x) as usize;
    while known.iter().any(|k| !k) {
        let mut filled = Vec::new();
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    if known[index(x, y, z)] {
                        continue;
                    }
                    let mut sum = [0.0f32; PER_POINT];
                    let mut found = 0;
                    for (dx, dy, dz) in [(-1, 0, 0), (1, 0, 0), (0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1)] {
                        let (ax, ay, az) = (x + dx, y + dy, z + dz);
                        if ax < 0 || ay < 0 || az < 0 || ax >= nx || ay >= ny || az >= nz || !known[index(ax, ay, az)] {
                            continue;
                        }
                        let at = index(ax, ay, az) * PER_POINT;
                        for (s, v) in sum.iter_mut().zip(&light[at..at + PER_POINT]) {
                            *s += v;
                        }
                        found += 1;
                    }
                    if found > 0 {
                        filled.push((index(x, y, z), sum.map(|s| s / found as f32)));
                    }
                }
            }
        }
        if filled.is_empty() {
            return;
        }
        for (i, values) in filled {
            light[i * PER_POINT..(i + 1) * PER_POINT].copy_from_slice(&values);
            known[i] = true;
        }
    }
}

/// The light a previous bounce baked, to look up where rays meet shapes.
struct Grid<'a> {
    counts: [u32; 3],
    /// Empty before the first bounce.
    light: &'a [f32],
    from_frame: Mat4,
}

impl Grid<'_> {
    /// The light a matte surface at `p` facing `n` gives back (over its colour): the nearest
    /// points' blended by distance, the box's edge points for places outside it.
    fn at(&self, p: Vec3, n: Vec3) -> Vec3 {
        if self.light.is_empty() {
            return Vec3::ZERO;
        }
        let cell = self.from_frame.transform_point3(p);
        let mut coefficients = [0.0f32; PER_POINT];
        let mut lower = [0i64; 3];
        let mut share = [0.0f32; 3];
        for axis in 0..3 {
            let count = self.counts[axis] as f32;
            let at = (cell[axis] * count - 0.5).clamp(0.0, count - 1.0);
            lower[axis] = (at.floor() as i64).min(self.counts[axis] as i64 - 1);
            share[axis] = at - lower[axis] as f32;
        }
        for corner in 0..8 {
            let mut weight = 1.0;
            let mut at = [0i64; 3];
            for axis in 0..3 {
                let upper = corner >> axis & 1 == 1;
                at[axis] = (lower[axis] + i64::from(upper)).min(self.counts[axis] as i64 - 1);
                weight *= if upper { share[axis] } else { 1.0 - share[axis] };
            }
            let i = ((at[2] * self.counts[1] as i64 + at[1]) * self.counts[0] as i64 + at[0]) as usize * PER_POINT;
            for (c, v) in coefficients.iter_mut().zip(&self.light[i..i + PER_POINT]) {
                *c += v * weight;
            }
        }
        let b = bands(n);
        let channel = |c: &[f32]| (c[0] * b[0] + c[1] * b[1] + c[2] * b[2] + c[3] * b[3]).max(0.0);
        Vec3::new(channel(&coefficients[0..4]), channel(&coefficients[4..8]), channel(&coefficients[8..12]))
    }
}

/// The sky rays that leave the scene see.
enum Sky {
    /// Light from above and below, blended by height, as the sky's colours give it.
    Colours { up: Vec3, down: Vec3 },
    /// A panorama: a small copy of it, its turn and how bright it is.
    Image { width: u32, height: u32, light: Vec<f32>, turn: f32, scale: f32 },
}

impl Sky {
    fn of(frame: &Frame) -> Self {
        match &frame.sky_image {
            Some(sky) => {
                let prepared = crate::sky_light::prepare(&sky.image);
                let (width, height, light) =
                    prepared.levels.iter().find(|(w, _, _)| *w <= 64).or(prepared.levels.last()).cloned().unwrap_or((1, 1, vec![0; 4]));
                let light = light.iter().map(|v| half::f16::from_bits(*v).to_f32()).collect();
                Sky::Image { width, height, light, turn: sky.turn, scale: sky.strength * sky.ambient }
            }
            None => Sky::Colours { up: frame.ambient, down: frame.ambient_ground },
        }
    }

    fn towards(&self, d: Vec3) -> Vec3 {
        match self {
            Sky::Colours { up, down } => down.lerp(*up, d.y * 0.5 + 0.5),
            Sky::Image { width, height, light, turn, scale } => {
                let (c, s) = (turn.cos(), turn.sin());
                let d = Vec3::new(d.x * c + d.z * s, d.y, -d.x * s + d.z * c);
                let u = d.x.atan2(-d.z) / std::f32::consts::TAU + 0.5;
                let v = d.y.clamp(-1.0, 1.0).acos() / PI;
                let x = ((u * *width as f32) as u32).min(width - 1);
                let y = ((v * *height as f32) as u32).min(height - 1);
                let at = ((y * width + x) * 4) as usize;
                light.get(at..at + 3).map_or(Vec3::ZERO, |c| Vec3::new(c[0], c[1], c[2]) * *scale)
            }
        }
    }
}

/// The scene's shapes as one set of triangles, each with its colour and glow, and its lights.
struct World<'a> {
    frame: &'a Frame,
    mesh: Option<parry3d::shape::TriMesh>,
    corners: Vec<[Vec3; 3]>,
    /// The colour each triangle gives light back in (its item's colour times its share not metal),
    /// before its image's colour.
    colour: Vec<Vec3>,
    /// Where each triangle's corners are on its image, with their own colours; `None` for a
    /// triangle of one colour.
    painted: Vec<Option<Painted>>,
    /// The images triangles read, in linear light.
    images: Vec<Linear>,
    glow: Vec<Vec3>,
    sky: Sky,
}

/// Where a triangle's corners read its image (an index into [`World::images`], `None` for no
/// image), and their colours (white unless a model's vertices have their own).
#[derive(Clone, Copy)]
struct Painted {
    image: Option<usize>,
    uv: [[f32; 2]; 3],
    tint: [Vec3; 3],
}

/// An image's colours as linear light, no more than 128 pixels a side, to look up where rays meet it.
struct Linear {
    width: u32,
    height: u32,
    light: Vec<Vec3>,
}

impl Linear {
    /// `image`, made smaller by whole steps until it has no more than 128 pixels a side.
    fn of(image: &bayleaf_assets::Image) -> Self {
        let pixels = image.rgba.as_chunks::<4>().0;
        if image.width == 0 || image.height == 0 || pixels.len() < image.width as usize * image.height as usize {
            return Linear { width: 1, height: 1, light: vec![Vec3::ONE] };
        }
        let step = image.width.max(image.height).div_ceil(128).max(1);
        let (width, height) = (image.width.div_ceil(step), image.height.div_ceil(step));
        let mut light = Vec::with_capacity((width * height) as usize);
        for y in 0..height {
            for x in 0..width {
                // The average of the step's block of pixels.
                let (mut sum, mut count) = (Vec3::ZERO, 0u32);
                for sy in y * step..((y + 1) * step).min(image.height) {
                    for sx in x * step..((x + 1) * step).min(image.width) {
                        let p = pixels[(sy * image.width + sx) as usize];
                        sum += Vec3::new(to_linear(image, p[0]), to_linear(image, p[1]), to_linear(image, p[2]));
                        count += 1;
                    }
                }
                light.push(sum / count.max(1) as f32);
            }
        }
        Linear { width, height, light }
    }

    /// The colour at texture coordinates `uv`, repeating past 0 to 1 as the renderer's images do.
    fn at(&self, uv: [f32; 2]) -> Vec3 {
        let wrap = |t: f32, n: u32| (((t - t.floor()) * n as f32) as u32).min(n.saturating_sub(1));
        let (x, y) = (wrap(uv[0], self.width), wrap(uv[1], self.height));
        self.light.get((y * self.width + x) as usize).copied().unwrap_or(Vec3::ONE)
    }

    /// The average colour of the image.
    fn average(&self) -> Vec3 {
        self.light.iter().copied().sum::<Vec3>() / self.light.len().max(1) as f32
    }
}

/// A pixel's channel `v` of `image` as linear light.
fn to_linear(image: &bayleaf_assets::Image, v: u8) -> f32 {
    let v = f32::from(v) / 255.0;
    if image.data || v <= 0.04045 { if image.data { v } else { v / 12.92 } } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// Texture coordinates `uv` as an item with `uv_rect` and `turn` (radians) reads its image, as the
/// mesh shader moves them.
fn item_uv(uv: [f32; 2], uv_rect: [f32; 4], turn: f32) -> [f32; 2] {
    let (c, s) = (turn.cos(), turn.sin());
    let (u, v) = (uv[0] * uv_rect[2], uv[1] * uv_rect[3]);
    [c * u - s * v + uv_rect[0], s * u + c * v + uv_rect[1]]
}

/// The weights of `triangle`'s corners at `p` (a point on it), each 0 to 1 and adding to 1.
fn barycentric([a, b, c]: [Vec3; 3], p: Vec3) -> [f32; 3] {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d00, d01, d11, d20, d21) = (ab.dot(ab), ab.dot(ac), ac.dot(ac), ap.dot(ab), ap.dot(ac));
    let denominator = d00 * d11 - d01 * d01;
    if denominator.abs() < 1e-12 {
        return [1.0, 0.0, 0.0];
    }
    let v = ((d11 * d20 - d01 * d21) / denominator).clamp(0.0, 1.0);
    let w = ((d00 * d21 - d01 * d20) / denominator).clamp(0.0, 1.0 - v);
    [1.0 - v - w, v, w]
}

impl<'a> World<'a> {
    fn new(frame: &'a Frame) -> Self {
        let mut positions = Vec::new();
        let mut triangles: Vec<[u32; 3]> = Vec::new();
        let (mut corners, mut colour, mut glow) = (Vec::new(), Vec::new(), Vec::new());
        let mut shapes = HashMap::new();
        let mut painted: Vec<Option<Painted>> = Vec::new();
        let mut images: Vec<Linear> = Vec::new();
        let mut image_index: HashMap<u64, usize> = HashMap::new();
        for item in &frame.items {
            let see_through = item.sprite.is_some()
                || item.additive
                || item.look.alpha == Some(bayleaf_assets::AlphaMode::Blend)
                || item.material.as_ref().is_some_and(|m| m.transparent)
                || item.color.w < 1.0;
            if see_through {
                continue;
            }
            // Positions, texture coordinates (the second set when the base colour's image reads it)
            // and the vertices' own colours.
            let second = item.look.second_uvs & 1 == 1;
            let (points, uvs, tints, indices) = match item.mesh.as_deref() {
                Some(mesh) => {
                    let uvs = if second && mesh.uvs2.len() == mesh.positions.len() { &mesh.uvs2 } else { &mesh.uvs };
                    let tints = mesh.colors.iter().map(|c| Vec3::new(c[0], c[1], c[2])).collect::<Vec<Vec3>>();
                    (mesh.positions.iter().map(|p| Vec3::from(*p)).collect::<Vec<Vec3>>(), uvs.clone(), tints, mesh.indices.as_slice())
                }
                None => {
                    let built = shapes.entry(item.shape).or_insert_with(|| crate::mesh::build(item.shape));
                    let uvs = built.vertices.iter().map(|v| if second { v.uv2 } else { v.uv }).collect::<Vec<[f32; 2]>>();
                    (built.vertices.iter().map(|v| Vec3::from(v.position)).collect(), uvs, Vec::new(), built.indices.as_slice())
                }
            };
            let indices = match item.part {
                Some((first, count)) => indices.get(first as usize..(first + count) as usize).unwrap_or(&[]),
                None => indices,
            };
            let image = item.textures.first().cloned().flatten().map(|image| {
                *image_index.entry(image.id).or_insert_with(|| {
                    images.push(Linear::of(&image));
                    images.len() - 1
                })
            });
            // An unlit shape's image is averaged into its glow; a lit one's is read where rays meet it.
            let tint = match (image, item.unlit) {
                (Some(at), true) => images.get(at).map_or(Vec3::ONE, Linear::average),
                _ => Vec3::ONE,
            };
            let base = item.color.truncate() * tint;
            let own_colour = if item.unlit { Vec3::ZERO } else { base * (1.0 - item.metallic.clamp(0.0, 1.0)) };
            let own_glow = item.look.emissive + if item.unlit { base } else { Vec3::ZERO };
            let paints = !item.unlit && (image.is_some() || !tints.is_empty());
            for triangle in indices.as_chunks::<3>().0 {
                let Some(corner) = triangle.iter().map(|i| points.get(*i as usize).map(|p| item.model.transform_point3(*p))).collect::<Option<Vec<Vec3>>>()
                else {
                    continue;
                };
                if !corner.iter().all(|c| c.is_finite()) {
                    continue;
                }
                let first = positions.len() as u32;
                positions.extend(corner.iter().map(|c| parry3d::math::Vector::new(c.x, c.y, c.z)));
                triangles.push([first, first + 1, first + 2]);
                corners.push([corner[0], corner[1], corner[2]]);
                colour.push(own_colour);
                glow.push(own_glow);
                painted.push(paints.then(|| {
                    let at = |i: &u32| item_uv(uvs.get(*i as usize).copied().unwrap_or([0.0; 2]), item.uv_rect, item.look.uv_rotation);
                    let tint = |i: &u32| tints.get(*i as usize).copied().unwrap_or(Vec3::ONE);
                    Painted {
                        image,
                        uv: [at(&triangle[0]), at(&triangle[1]), at(&triangle[2])],
                        tint: [tint(&triangle[0]), tint(&triangle[1]), tint(&triangle[2])],
                    }
                }));
            }
        }
        let mesh = if triangles.is_empty() { None } else { parry3d::shape::TriMesh::new(positions, triangles).ok() };
        World { frame, mesh, corners, colour, painted, images, glow, sky: Sky::of(frame) }
    }

    /// The colour `triangle` gives light back in at `at` (a point on it): its own, times its
    /// image's and its vertices' colours there.
    fn colour_at(&self, triangle: usize, at: Vec3) -> Vec3 {
        let own = self.colour[triangle];
        let Some(Some(painted)) = self.painted.get(triangle) else { return own };
        let w = barycentric(self.corners[triangle], at);
        let tint = painted.tint[0] * w[0] + painted.tint[1] * w[1] + painted.tint[2] * w[2];
        let image = painted.image.and_then(|i| self.images.get(i)).map_or(Vec3::ONE, |image| {
            let uv = [0, 1].map(|axis| painted.uv[0][axis] * w[0] + painted.uv[1][axis] * w[1] + painted.uv[2][axis] * w[2]);
            image.at(uv)
        });
        own * tint * image
    }

    /// The nearest triangle along a ray within `max`, and how far.
    fn hit(&self, from: Vec3, dir: Vec3, max: f32) -> Option<(f32, usize)> {
        use parry3d::query::RayCast;
        let ray = parry3d::query::Ray::new(parry3d::math::Vector::new(from.x, from.y, from.z), parry3d::math::Vector::new(dir.x, dir.y, dir.z));
        let hit = self.mesh.as_ref()?.cast_local_ray_and_get_normal(&ray, max, false)?;
        Some((hit.time_of_impact, hit.subshape as usize))
    }

    /// The light reaching a surface at `p` facing `n` straight from the frame's lights, past the
    /// shapes between.
    fn direct(&self, p: Vec3, n: Vec3) -> Vec3 {
        let from = p + n * NUDGE;
        let mut sum = Vec3::ZERO;
        for light in &self.frame.lights {
            let (l, strength, reach) = if light.kind == LightKind::Directional {
                (-light.direction.normalize_or(Vec3::NEG_Y), 1.0, FAR)
            } else {
                let to = light.position - p;
                let d = to.length();
                if d >= light.range || d <= 0.0 {
                    continue;
                }
                let l = to / d;
                let ratio = d / light.range.max(1e-4);
                let window = (1.0 - ratio.powi(4)).clamp(0.0, 1.0);
                let mut falloff = window * window / (d * d + 1.0);
                if light.kind == LightKind::Spot {
                    let along = (-l).dot(light.direction.normalize_or(Vec3::NEG_Y));
                    let (edge, inner) = (light.cos_outer, light.cos_inner.max(light.cos_outer + 1e-4));
                    let t = ((along - edge) / (inner - edge)).clamp(0.0, 1.0);
                    falloff *= t * t * (3.0 - 2.0 * t);
                }
                (l, falloff, d)
            };
            let facing = n.dot(l);
            if facing <= 0.0 || strength <= 0.0 {
                continue;
            }
            if self.hit(from, l, reach - NUDGE).is_none() {
                sum += light.radiance * facing * strength;
            }
        }
        sum
    }

    /// The light arriving at `p` from every direction of `rays`, as the coefficients a matte
    /// surface gives back, and whether `p` is inside a shape.
    fn gather(&self, p: Vec3, rays: &[Vec3], before: &Grid<'_>) -> ([f32; PER_POINT], bool) {
        let mut sums = [[0.0f32; 4]; 3];
        let mut backs = 0;
        for dir in rays {
            let arriving = match self.hit(p, *dir, FAR) {
                None => self.sky.towards(*dir),
                Some((t, triangle)) => {
                    let [a, b, c] = self.corners[triangle];
                    let mut n = (b - a).cross(c - a).normalize_or(Vec3::Y);
                    if n.dot(*dir) > 0.0 {
                        // The back of a one-sided surface: what lies behind it sends nothing.
                        backs += 1;
                        n = -n;
                        if self.colour[triangle] == Vec3::ZERO && self.glow[triangle] == Vec3::ZERO {
                            continue;
                        }
                    }
                    let at = p + *dir * t;
                    self.colour_at(triangle, at) * (self.direct(at, n) / PI + before.at(at + n * NUDGE, n)) + self.glow[triangle]
                }
            };
            let b = bands(*dir);
            for (sum, value) in sums.iter_mut().zip(arriving.to_array()) {
                for (s, y) in sum.iter_mut().zip(b) {
                    *s += value * y;
                }
            }
        }
        // Each ray stands for an equal share of the sphere; the bands' cosine shares (1, 2/3)
        // turn arriving light into what a matte surface gives back over π.
        let share = 4.0 * PI / rays.len().max(1) as f32;
        let mut out = [0.0f32; PER_POINT];
        for (channel, sum) in sums.iter().enumerate() {
            for (k, s) in sum.iter().enumerate() {
                out[channel * 4 + k] = s * share * if k == 0 { 1.0 } else { 2.0 / 3.0 };
            }
        }
        (out, backs as f32 > INSIDE * rays.len() as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::{CameraView, LightItem};

    /// A frame with `items` and `lights`, a sky light of `up` from above and none from below.
    fn frame(scene: &bayleaf_scene::Scene, up: Vec3) -> Frame {
        let options =
            crate::FrameOptions { show_grid: false, selected: None, time: 0.0, shadows: crate::ShadowSettings::DEFAULT, effects: crate::Effects::DEFAULT };
        let mut frame = crate::extract(scene, CameraView::look_at(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, 60.0, 1.0), options);
        frame.ambient = up;
        frame.ambient_ground = Vec3::ZERO;
        frame.sky_image = None;
        frame
    }

    fn place(scene: &mut bayleaf_scene::Scene, shape: &str, color: [f32; 3], position: [f32; 3], scale: [f32; 3]) {
        let id = scene.create_object(None, "mesh").unwrap();
        scene.add_component(id, "mesh").unwrap();
        scene
            .set_component(id, "mesh", serde_json::json!({"model": bayleaf_scene::components::Shape::named(shape).unwrap().model(), "color": [color[0], color[1], color[2], 1], "metallic": 0, "roughness": 1}))
            .unwrap();
        scene.set_component(id, "transform", serde_json::json!({"position": position, "rotation": [0, 0, 0], "scale": scale})).unwrap();
    }

    /// The light a matte surface at the point of `baked` nearest `cell` (0 to 1 a side) gives back facing `n`.
    fn facing(baked: &BakedLight, cell: Vec3, n: Vec3) -> Vec3 {
        let grid = Grid { counts: baked.counts, light: &baked.light, from_frame: Mat4::IDENTITY };
        grid.at(cell, n)
    }

    #[test]
    fn in_the_open_the_sky_lights_from_above_and_a_roof_takes_it_away() {
        let mut scene = bayleaf_scene::Scene::new();
        let mut open = frame(&scene, Vec3::ONE);
        open.lights.clear();
        let settings = BakeSettings { counts: [2, 1, 2], bounces: 1, rays: 256 };
        let box_ = Mat4::from_scale_rotation_translation(Vec3::new(4.0, 1.0, 4.0), Default::default(), Vec3::new(-2.0, 0.5, -2.0));
        let baked = bake(&open, box_, settings);
        let (up, down) = (facing(&baked, Vec3::splat(0.5), Vec3::Y), facing(&baked, Vec3::splat(0.5), Vec3::NEG_Y));
        assert!(up.x > 0.8 && up.x > down.x * 2.0, "facing up, the sky's light: {up}, facing down, little: {down}");
        // A wide roof over the points: dark beneath it.
        place(&mut scene, "plane", [1.0; 3], [0.0, 3.0, 0.0], [40.0, 1.0, 40.0]);
        place(&mut scene, "plane", [1.0; 3], [0.0, 3.001, 0.0], [40.0, -1.0, 40.0]);
        let mut roofed = frame(&scene, Vec3::ONE);
        roofed.lights.clear();
        let under = facing(&bake(&roofed, box_, settings), Vec3::splat(0.5), Vec3::Y);
        assert!(under.x < up.x * 0.3, "under a roof the sky hardly reaches: {under} against {up}");
    }

    #[test]
    fn a_lit_red_wall_tints_the_light_beside_it_and_more_bounces_add_light() {
        let mut scene = bayleaf_scene::Scene::new();
        // A tall red wall facing +X at x = 0, the points beside it, a sun from +X onto the wall.
        let id = scene.create_object(None, "mesh").unwrap();
        scene.add_component(id, "mesh").unwrap();
        scene.set_component(id, "mesh", serde_json::json!({"model": "shapes/Cube.glb", "color": [1, 0.05, 0.05, 1], "metallic": 0, "roughness": 1})).unwrap();
        scene.set_component(id, "transform", serde_json::json!({"position": [-0.5, 0, 0], "rotation": [0, 0, 0], "scale": [1, 20, 20]})).unwrap();
        let mut lit = frame(&scene, Vec3::ZERO);
        lit.lights = vec![LightItem::directional(Vec3::NEG_X, Vec3::splat(3.0), false)];
        let box_ = Mat4::from_scale_rotation_translation(Vec3::new(2.0, 1.0, 1.0), Default::default(), Vec3::new(0.2, -0.5, -0.5));
        let one = bake(&lit, box_, BakeSettings { counts: [2, 1, 1], bounces: 1, rays: 256 });
        let near = facing(&one, Vec3::new(0.25, 0.5, 0.5), Vec3::NEG_X);
        assert!(near.x > 0.1 && near.x > near.z * 5.0, "facing the lit red wall, red light: {near}");
        let away = facing(&one, Vec3::new(0.25, 0.5, 0.5), Vec3::X);
        assert!(away.x < near.x * 0.2, "facing away from it, little: {away}");
        // A white floor below, which the sun's level light does not reach: only light bounced
        // off the wall lights it, so it shows from the second bounce on.
        place(&mut scene, "plane", [1.0; 3], [5.0, -0.6, 0.0], [20.0, 1.0, 20.0]);
        let mut lit = frame(&scene, Vec3::ZERO);
        lit.lights = vec![LightItem::directional(Vec3::NEG_X, Vec3::splat(3.0), false)];
        let below = |bounces| facing(&bake(&lit, box_, BakeSettings { counts: [2, 1, 1], bounces, rays: 256 }), Vec3::new(0.75, 0.5, 0.5), Vec3::NEG_Y);
        let (once, twice) = (below(1), below(2));
        assert!(twice.x > once.x + 0.01, "a second bounce lights the floor from the wall: once {once}, twice {twice}");
    }

    #[test]
    fn light_bounced_off_an_image_takes_its_colour_where_it_bounced_not_its_average() {
        let mut scene = bayleaf_scene::Scene::new();
        // A wide floor whose image is red on one half and blue on the other, lit from above.
        place(&mut scene, "plane", [1.0; 3], [0.0, 0.0, 0.0], [20.0, 1.0, 20.0]);
        let mut lit = frame(&scene, Vec3::ZERO);
        lit.lights = vec![LightItem::directional(Vec3::NEG_Y, Vec3::splat(3.0), false)];
        let image = bayleaf_assets::Image::new(7, 2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255]);
        for item in &mut lit.items {
            item.textures = vec![Some(std::sync::Arc::new(image.clone()))];
        }
        // Two points low over the floor, one over each half, looking down at it.
        let box_ = Mat4::from_scale_rotation_translation(Vec3::new(12.0, 0.2, 1.0), Default::default(), Vec3::new(-6.0, 0.1, -0.5));
        let baked = bake(&lit, box_, BakeSettings { counts: [2, 1, 1], bounces: 1, rays: 256 });
        let (one, other) = (facing(&baked, Vec3::new(0.25, 0.5, 0.5), Vec3::NEG_Y), facing(&baked, Vec3::new(0.75, 0.5, 0.5), Vec3::NEG_Y));
        assert!(one.x > 0.05 || one.z > 0.05, "the floor gives light back: {one}");
        assert!((one.x - one.z) * (other.x - other.z) < 0.0, "one half's colour on one side, the other's on the other: {one} and {other}");
    }

    #[test]
    fn a_watched_bake_counts_every_point_of_every_bounce_and_stops_when_asked() {
        let scene = bayleaf_scene::Scene::new();
        let open = frame(&scene, Vec3::ONE);
        let settings = BakeSettings { counts: [3, 2, 2], bounces: 2, rays: 8 };
        let progress = BakeProgress::default();
        assert!(bake_watched(&open, Mat4::IDENTITY, settings, &progress).is_some());
        assert_eq!(progress.done(), settings.steps(), "every point of every bounce is counted");
        let stopped = BakeProgress::default();
        stopped.stop();
        assert!(bake_watched(&open, Mat4::IDENTITY, settings, &stopped).is_none(), "a stopped bake gives nothing");
        assert!(stopped.done() < settings.steps(), "and leaves the points it had not started");
    }

    #[test]
    fn a_point_inside_a_shape_takes_its_neighbours_light() {
        let mut scene = bayleaf_scene::Scene::new();
        // A closed cube around the middle point of three in a row.
        place(&mut scene, "cube", [1.0; 3], [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
        let mut open = frame(&scene, Vec3::ONE);
        open.lights.clear();
        let box_ = Mat4::from_scale_rotation_translation(Vec3::new(6.0, 1.0, 1.0), Default::default(), Vec3::new(-3.0, -0.5, -0.5));
        let baked = bake(&open, box_, BakeSettings { counts: [3, 1, 1], bounces: 1, rays: 128 });
        let middle = Vec3::from_slice(&baked.light[PER_POINT..PER_POINT + 3]);
        let side = Vec3::from_slice(&baked.light[0..3]);
        assert!(middle.x > side.x * 0.5, "the point inside the cube is not black: {middle} beside {side}");
    }
}

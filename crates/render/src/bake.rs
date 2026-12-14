//! Baking light for a Baked Light Area: at each point of a grid inside its box, rays go out in
//! every direction; those that leave the scene bring the sky's light, those that meet a shape
//! bring the light that shape gives back (the lights reaching it, past shadows, and on later
//! bounces the light the grid baked before), times its colour, and its own glow. What arrives is
//! kept as the first two bands of spherical harmonics, already turned into the light a matte
//! surface there gives back facing each way (see `bayleaf_scene::baked`).
//!
//! Points inside shapes (most of their rays meet back faces) take the light of the points around
//! them, so a wall through the grid does not darken what stands beside it.

use std::collections::HashMap;
use std::f32::consts::PI;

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
    let counts = settings.counts.map(|c| c.max(1));
    let points: Vec<Vec3> = grid(counts).map(|cell| to_frame.transform_point3(cell)).collect();
    let world = World::new(frame);
    let rays = directions(settings.rays.max(1));
    let mut light: Vec<f32> = Vec::new();
    for _ in 0..settings.bounces.max(1) {
        let before = Grid { counts, light: &light, from_frame: to_frame.inverse() };
        let results = in_parallel(&points, |p| world.gather(*p, &rays, &before));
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
    /// The colour each triangle gives light back in (white times its share not metal).
    colour: Vec<Vec3>,
    glow: Vec<Vec3>,
    sky: Sky,
}

impl<'a> World<'a> {
    fn new(frame: &'a Frame) -> Self {
        let mut positions = Vec::new();
        let mut triangles: Vec<[u32; 3]> = Vec::new();
        let (mut corners, mut colour, mut glow) = (Vec::new(), Vec::new(), Vec::new());
        let mut shapes = HashMap::new();
        let mut averages: HashMap<u64, Vec3> = HashMap::new();
        for item in &frame.items {
            let see_through = item.sprite.is_some()
                || item.additive
                || item.look.alpha == Some(bayleaf_assets::AlphaMode::Blend)
                || item.material.as_ref().is_some_and(|m| m.transparent)
                || item.color.w < 1.0;
            if see_through {
                continue;
            }
            let (points, indices): (Vec<Vec3>, &[u32]) = match item.mesh.as_deref() {
                Some(mesh) => (mesh.positions.iter().map(|p| Vec3::from(*p)).collect(), &mesh.indices),
                None => {
                    let built = shapes.entry(item.shape).or_insert_with(|| crate::mesh::build(item.shape));
                    (built.vertices.iter().map(|v| Vec3::from(v.position)).collect(), &built.indices)
                }
            };
            let indices = match item.part {
                Some((first, count)) => indices.get(first as usize..(first + count) as usize).unwrap_or(&[]),
                None => indices,
            };
            let image = item.textures.first().cloned().flatten();
            let tint = image.map_or(Vec3::ONE, |image| *averages.entry(image.id).or_insert_with(|| average(&image)));
            let base = item.color.truncate() * tint;
            let own_colour = if item.unlit { Vec3::ZERO } else { base * (1.0 - item.metallic.clamp(0.0, 1.0)) };
            let own_glow = item.look.emissive + if item.unlit { base } else { Vec3::ZERO };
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
            }
        }
        let mesh = if triangles.is_empty() { None } else { parry3d::shape::TriMesh::new(positions, triangles).ok() };
        World { frame, mesh, corners, colour, glow, sky: Sky::of(frame) }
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
                    self.colour[triangle] * (self.direct(at, n) / PI + before.at(at + n * NUDGE, n)) + self.glow[triangle]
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

/// The average colour of an image, as light.
fn average(image: &bayleaf_assets::Image) -> Vec3 {
    let to_linear = |v: u8| {
        let v = f32::from(v) / 255.0;
        if image.data || v <= 0.04045 { if image.data { v } else { v / 12.92 } } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    let pixels = image.rgba.as_chunks::<4>().0;
    if pixels.is_empty() {
        return Vec3::ONE;
    }
    let step = (pixels.len() / 4096).max(1);
    let (sum, count) =
        pixels.iter().step_by(step).fold((Vec3::ZERO, 0u32), |(sum, n), p| (sum + Vec3::new(to_linear(p[0]), to_linear(p[1]), to_linear(p[2])), n + 1));
    sum / count.max(1) as f32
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

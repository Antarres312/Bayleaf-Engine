//! Lines the Scene view draws over the picture that a picture made without a window draws too:
//! physics shapes' wires and lights' reach, from the scene ([`collider_wire`], [`light_reach`]),
//! and lines drawn over a rendered [`Image`] with the parts a surface covers fainter and dashed
//! ([`draw_lines`]), as the editor draws them.

use bayleaf_core::StableId;
use bayleaf_core::math::{DMat4, DVec3, Vec2, Vec3};
use bayleaf_scene::Scene;
use bayleaf_scene::components::{
    CharacterBody, CharacterBody2d, Collider, Collider2d, ColliderShape, ColliderShape2d, Mesh, PointLight, SpotLight, convex_outline,
};

use crate::depth_picture::DepthPicture;
use crate::extract::CameraView;
use crate::headless::Image;

/// How strongly a line's part behind a surface shows: a share of its colour's opacity.
pub const HIDDEN_OPACITY: f32 = 0.35;
/// The dashes of a line's part behind a surface, in points (pixels in a picture).
pub const HIDDEN_DASH: f32 = 4.0;
/// The gaps between those dashes.
pub const HIDDEN_GAP: f32 = 3.0;

/// The colours a picture made without the editor (and its themes) draws overlay lines in: physics
/// shapes, trigger shapes and lights' reach.
pub const COLLIDER_COLOR: [u8; 4] = [96, 200, 96, 255];
pub const TRIGGER_COLOR: [u8; 4] = [240, 168, 48, 255];
pub const REACH_COLOR: [u8; 4] = [250, 214, 90, 255];

/// Segments in a ring.
const RING_SEGMENTS: usize = 24;

/// An object's overlay lines, in its own space without its scale; `place` (its rotation and
/// position) puts them in the world.
#[derive(Clone, Debug)]
pub struct Wire {
    pub lines: Vec<(Vec3, Vec3)>,
    pub place: DMat4,
    /// A trigger's physics shape, drawn in another colour.
    pub trigger: bool,
}

/// The arc from angle `from` to `to` around `center`, through `center + a` (at 0) and `center + b`
/// (a quarter turn on), as lines.
fn ring(center: Vec3, a: Vec3, b: Vec3, (from, to): (f32, f32), lines: &mut Vec<(Vec3, Vec3)>) {
    for i in 0..RING_SEGMENTS {
        let (s, e) = (from + (to - from) * i as f32 / RING_SEGMENTS as f32, from + (to - from) * (i + 1) as f32 / RING_SEGMENTS as f32);
        lines.push((center + a * s.cos() + b * s.sin(), center + a * e.cos() + b * e.sin()));
    }
}

/// A box's twelve edges around its middle, `half` its half size.
fn box_edges(center: Vec3, half: Vec3, lines: &mut Vec<(Vec3, Vec3)>) {
    let corner = |i: usize| {
        center + Vec3::new(if i & 1 == 0 { -half.x } else { half.x }, if i & 2 == 0 { -half.y } else { half.y }, if i & 4 == 0 { -half.z } else { half.z })
    };
    for (a, b) in [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)] {
        lines.push((corner(a), corner(b)));
    }
}

/// The size and middle of the box around a Mesh or Convex collider's model, when it has one.
pub type ModelBox<'a> = dyn FnMut(&Collider, Option<&Mesh>) -> Option<(Vec3, Vec3)> + 'a;

/// An object's physics shapes as lines: boxes as their edges, spheres and capsules as rings, 2D
/// shapes as their outlines on the object's XY plane. Physics sizes shapes by the object's scale
/// and does not skew them, so the lines are unscaled, at the scaled size. A Mesh or Convex
/// collider shows the box around its model, which `model_box` gives (its size and middle); without
/// a model physics makes it a box of its size, and that shows. `None` without a physics shape.
pub fn collider_wire(scene: &Scene, id: StableId, world: DMat4, model_box: &mut ModelBox<'_>) -> Option<Wire> {
    let (tau, pi) = (std::f32::consts::TAU, std::f32::consts::PI);
    let (scale, rotation, translation) = world.to_scale_rotation_translation();
    let scale = scale.abs().as_vec3();
    let mut lines: Vec<(Vec3, Vec3)> = Vec::new();
    let mut trigger = false;
    if let Some(c) = scene.get::<Collider2d>(id) {
        trigger = c.trigger;
        let scale = scale.with_z(1.0);
        let center = Vec3::new(c.offset[0], c.offset[1], 0.0) * scale;
        let size = Vec3::new(c.size[0], c.size[1], 0.0) * scale;
        let corners: Vec<Vec3> = match c.shape {
            ColliderShape2d::Box => {
                let h = size * 0.5;
                [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].iter().map(|(x, y)| center + Vec3::new(h.x * x, h.y * y, 0.0)).collect()
            }
            ColliderShape2d::Polygon => {
                convex_outline(&c.points).unwrap_or_default().iter().map(|p| center + Vec3::new(p[0] as f32, p[1] as f32, 0.0) * scale).collect()
            }
            ColliderShape2d::Circle => {
                ring(center, Vec3::X * size.x * 0.5, Vec3::Y * size.x * 0.5, (0.0, tau), &mut lines);
                Vec::new()
            }
            ColliderShape2d::Capsule => {
                let r = size.x * 0.5;
                let half = (size.y * 0.5 - r).max(0.0);
                let (top, bottom) = (center + Vec3::Y * half, center - Vec3::Y * half);
                ring(top, Vec3::X * r, Vec3::Y * r, (0.0, pi), &mut lines);
                ring(bottom, -Vec3::X * r, -Vec3::Y * r, (0.0, pi), &mut lines);
                for s in [-1.0, 1.0] {
                    lines.push((top + Vec3::X * r * s, bottom + Vec3::X * r * s));
                }
                Vec::new()
            }
        };
        for (i, a) in corners.iter().enumerate() {
            lines.push((*a, corners[(i + 1) % corners.len()]));
        }
    }
    // A Character 2D's upright capsule, at its own size as physics makes it.
    if let Some(c) = scene.get::<CharacterBody2d>(id) {
        let half = (c.height * 0.5 - c.radius).max(0.0);
        let (top, bottom) = (Vec3::Y * half, -Vec3::Y * half);
        ring(top, Vec3::X * c.radius, Vec3::Y * c.radius, (0.0, pi), &mut lines);
        ring(bottom, -Vec3::X * c.radius, -Vec3::Y * c.radius, (0.0, pi), &mut lines);
        for s in [-1.0, 1.0] {
            lines.push((top + Vec3::X * c.radius * s, bottom + Vec3::X * c.radius * s));
        }
    }
    let shape = match (scene.get::<Collider>(id), scene.get::<CharacterBody>(id)) {
        (_, Some(c)) => Some((ColliderShape::Capsule, Vec3::new(c.radius * 2.0, c.height, c.radius * 2.0), Vec3::ZERO)),
        (Some(c), None) => {
            trigger |= c.trigger;
            let offset = Vec3::from(c.offset) * scale;
            match c.shape.from_model().then(|| model_box(c, scene.get::<Mesh>(id))).flatten() {
                Some((size, middle)) => Some((ColliderShape::Box, size * scale, offset + middle * scale)),
                None if c.shape.from_model() => Some((ColliderShape::Box, Vec3::from(c.size) * scale, offset)),
                None => Some((c.shape, Vec3::from(c.extent()) * scale, offset)),
            }
        }
        (None, None) => None,
    };
    if let Some((shape, size, center)) = shape {
        match shape {
            // A plane is a box with no thickness: its outline, each edge drawn twice.
            ColliderShape::Box | ColliderShape::Mesh | ColliderShape::Convex | ColliderShape::Plane => box_edges(center, size * 0.5, &mut lines),
            ColliderShape::Sphere => {
                let r = size.max_element() * 0.5;
                ring(center, Vec3::X * r, Vec3::Y * r, (0.0, tau), &mut lines);
                ring(center, Vec3::X * r, Vec3::Z * r, (0.0, tau), &mut lines);
                ring(center, Vec3::Y * r, Vec3::Z * r, (0.0, tau), &mut lines);
            }
            ColliderShape::Capsule => {
                let r = size.x.max(size.z) * 0.5;
                let half = (size.y * 0.5 - r).max(0.0);
                let (top, bottom) = (center + Vec3::Y * half, center - Vec3::Y * half);
                ring(top, Vec3::X * r, Vec3::Z * r, (0.0, tau), &mut lines);
                ring(bottom, Vec3::X * r, Vec3::Z * r, (0.0, tau), &mut lines);
                for side in [Vec3::X, Vec3::Z] {
                    ring(top, side * r, Vec3::Y * r, (0.0, pi), &mut lines);
                    ring(bottom, side * r, -Vec3::Y * r, (0.0, pi), &mut lines);
                    for s in [-1.0, 1.0] {
                        lines.push((top + side * r * s, bottom + side * r * s));
                    }
                }
            }
        }
    }
    (!lines.is_empty()).then(|| Wire { lines, place: DMat4::from_rotation_translation(rotation, translation), trigger })
}

/// How far a point or spot light reaches, as lines: a point light's three rings at its range, a
/// spot light's cone along its -Z out to its range. `None` for other objects.
pub fn light_reach(scene: &Scene, id: StableId, world: DMat4) -> Option<Wire> {
    let (_, rotation, translation) = world.to_scale_rotation_translation();
    let place = DMat4::from_rotation_translation(rotation, translation);
    let mut lines = Vec::new();
    let tau = std::f32::consts::TAU;
    match (scene.get::<PointLight>(id), scene.get::<SpotLight>(id)) {
        (Some(light), _) => {
            let r = light.range.max(0.0);
            ring(Vec3::ZERO, Vec3::X * r, Vec3::Y * r, (0.0, tau), &mut lines);
            ring(Vec3::ZERO, Vec3::X * r, Vec3::Z * r, (0.0, tau), &mut lines);
            ring(Vec3::ZERO, Vec3::Y * r, Vec3::Z * r, (0.0, tau), &mut lines);
        }
        (None, Some(light)) => {
            let half = (light.angle.clamp(0.0, 179.0) * 0.5).to_radians();
            let range = light.range.max(0.0);
            let (end, radius) = (Vec3::NEG_Z * range * half.cos(), range * half.sin());
            ring(end, Vec3::X * radius, Vec3::Y * radius, (0.0, tau), &mut lines);
            for side in [Vec3::X, Vec3::Y, Vec3::NEG_X, Vec3::NEG_Y] {
                lines.push((Vec3::ZERO, end + side * radius));
            }
        }
        (None, None) => return None,
    }
    Some(Wire { lines, place, trigger: false })
}

/// A line to draw over a picture, measured from the picture's camera's origin; `width` in pixels.
#[derive(Clone, Copy, Debug)]
pub struct OverlayLine {
    pub a: Vec3,
    pub b: Vec3,
    pub color: [u8; 4],
    pub width: f32,
}

impl Wire {
    /// The wire's lines in `color`, measured from `origin`.
    pub fn overlay_lines(&self, origin: DVec3, color: [u8; 4], width: f32) -> impl Iterator<Item = OverlayLine> + '_ {
        let mut m = self.place;
        m.w_axis -= origin.extend(0.0);
        let m = m.as_mat4();
        self.lines.iter().map(move |(a, b)| OverlayLine { a: m.transform_point3(*a), b: m.transform_point3(*b), color, width })
    }
}

/// How many parts of the drawn lines showed in each look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drawn {
    pub seen: usize,
    pub hidden: usize,
}

/// Draws `lines` over `image` as `camera` sees them: the parts a surface covers (by `depth`, from
/// the same frame) at [`HIDDEN_OPACITY`] and dashed, the rest as they are. A line crossing the
/// camera's plane is left out, as the Scene view leaves it out.
pub fn draw_lines(image: &mut Image, camera: &CameraView, depth: Option<&DepthPicture>, lines: &[OverlayLine]) -> Drawn {
    let view_proj = camera.view_proj();
    let (w, h) = (image.width as f32, image.height as f32);
    let screen = |p: Vec3| {
        let clip = view_proj * p.extend(1.0);
        (clip.w > 1e-4).then(|| Vec2::new((clip.x / clip.w * 0.5 + 0.5) * w, (0.5 - clip.y / clip.w * 0.5) * h))
    };
    let mut drawn = Drawn::default();
    for line in lines {
        let (Some(_), Some(_)) = (screen(line.a), screen(line.b)) else { continue };
        let runs = match depth {
            Some(depth) => depth.runs(line.a, line.b, camera.origin),
            None => vec![crate::depth_picture::Run { from: 0.0, to: 1.0, hidden: false }],
        };
        for run in runs {
            let (Some(a), Some(b)) = (screen(line.a.lerp(line.b, run.from)), screen(line.a.lerp(line.b, run.to))) else { continue };
            if run.hidden {
                drawn.hidden += 1;
                let mut color = line.color;
                color[3] = (f32::from(color[3]) * HIDDEN_OPACITY).round() as u8;
                stroke(image, (a, b), color, line.width, Some((HIDDEN_DASH, HIDDEN_GAP)));
            } else {
                drawn.seen += 1;
                stroke(image, (a, b), line.color, line.width, None);
            }
        }
    }
    drawn
}

/// Most pixels along a stroked line: a line reaching far off the picture is cut there.
const MOST_PIXELS: f32 = 8192.0;

/// Blends a line `width` pixels wide from `a` to `b` into `image`, its edges smoothed; with
/// `dashes` (dash, gap) only the dashes.
fn stroke(image: &mut Image, (a, b): (Vec2, Vec2), color: [u8; 4], width: f32, dashes: Option<(f32, f32)>) {
    let along = b - a;
    let length = along.length();
    if !length.is_finite() || length > MOST_PIXELS * 4.0 {
        return;
    }
    let half = width.max(0.5) * 0.5;
    let reach = half + 1.0;
    let (lo, hi) = (a.min(b) - Vec2::splat(reach), a.max(b) + Vec2::splat(reach));
    let (x0, x1) = (lo.x.floor().max(0.0) as i64, hi.x.ceil().min(image.width as f32 - 1.0) as i64);
    let (y0, y1) = (lo.y.floor().max(0.0) as i64, hi.y.ceil().min(image.height as f32 - 1.0) as i64);
    // Along the line's longer screen axis, the few pixels across it at each step.
    let steep = along.y.abs() > along.x.abs();
    let (major0, major1) = if steep { (y0, y1) } else { (x0, x1) };
    for major in major0..=major1 {
        let m = major as f32 + 0.5;
        let share = if steep { (m - a.y) / along.y } else { (m - a.x) / along.x };
        let middle = if share.is_finite() { a + along * share.clamp(0.0, 1.0) } else { a };
        let center = if steep { middle.x } else { middle.y };
        // A slanted line covers more pixels across the step than its width.
        let slant = if steep { along.x / along.y } else { along.y / along.x };
        let across = (reach * if slant.is_finite() { slant.hypot(1.0) } else { 1.0 }).min(MOST_PIXELS);
        let (c0, c1) = ((center - across).floor() as i64, (center + across).ceil() as i64);
        let (c0, c1) = if steep { (c0.max(x0), c1.min(x1)) } else { (c0.max(y0), c1.min(y1)) };
        for minor in c0..=c1 {
            let (x, y) = if steep { (minor, major) } else { (major, minor) };
            let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            let t = if length > 0.0 { ((p - a).dot(along) / (length * length)).clamp(0.0, 1.0) } else { 0.0 };
            if let Some((dash, gap)) = dashes
                && (t * length) % (dash + gap) >= dash
            {
                continue;
            }
            let coverage = (half + 0.5 - p.distance(a + along * t)).clamp(0.0, 1.0);
            if coverage > 0.0 {
                blend(image, (x as u32, y as u32), color, coverage);
            }
        }
    }
}

fn blend(image: &mut Image, (x, y): (u32, u32), color: [u8; 4], coverage: f32) {
    let at = (y as usize * image.width as usize + x as usize) * 4;
    let Some(pixel) = image.pixels.get_mut(at..at + 4) else { return };
    let alpha = f32::from(color[3]) / 255.0 * coverage;
    for (channel, value) in pixel.iter_mut().zip(color).take(3) {
        *channel = (f32::from(*channel) * (1.0 - alpha) + f32::from(value) * alpha).round() as u8;
    }
    pixel[3] = (f32::from(pixel[3]) + (255.0 - f32::from(pixel[3])) * alpha).round() as u8;
}

#[cfg(test)]
mod tests {
    use super::{OverlayLine, draw_lines};
    use crate::depth_picture::DepthPicture;
    use crate::extract::CameraView;
    use crate::headless::Image;
    use bayleaf_core::math::{DVec3, Vec3};

    #[test]
    fn a_line_behind_a_surface_is_drawn_fainter_and_in_dashes_and_one_in_front_as_it_is() {
        let camera = CameraView::look_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 60.0, 1.0);
        let (w, h) = (64u32, 64u32);
        // A wall over the whole picture at z = 0.
        let wall = camera.view_proj().project_point3(Vec3::ZERO).z;
        let depth = DepthPicture::new(w, h, camera.view_proj(), DVec3::ZERO, vec![wall; (w * h) as usize]).unwrap();
        let mut image = Image { width: w, height: h, pixels: vec![0; (w * h * 4) as usize] };
        let white = [255, 255, 255, 255];
        let lines = [
            OverlayLine { a: Vec3::new(-1.0, 1.0, 1.0), b: Vec3::new(1.0, 1.0, 1.0), color: white, width: 2.0 },
            OverlayLine { a: Vec3::new(-1.5, -1.5, -2.0), b: Vec3::new(1.5, -1.5, -2.0), color: white, width: 2.0 },
        ];
        let drawn = draw_lines(&mut image, &camera, Some(&depth), &lines);
        assert_eq!((drawn.seen, drawn.hidden), (1, 1), "one line in each look");
        let row = |y: f32| -> Vec<u8> {
            let y = y.floor() as u32;
            (0..w).map(|x| image.pixel(x, y).unwrap()[0]).collect()
        };
        let screen_y = |p: Vec3| (0.5 - camera.view_proj().project_point3(p).y * 0.5) * h as f32;
        let front = row(screen_y(Vec3::new(0.0, 1.0, 1.0)));
        let behind = row(screen_y(Vec3::new(0.0, -1.5, -2.0)));
        let brightest = |r: &[u8]| r.iter().copied().max().unwrap_or(0);
        assert!(brightest(&behind) > 0, "the hidden line still shows");
        assert!(brightest(&front) > brightest(&behind) * 2, "the hidden line is fainter: {} against {}", brightest(&front), brightest(&behind));
        let gaps = |r: &[u8]| r.windows(2).filter(|p| (p[0] > 0) != (p[1] > 0)).count();
        assert!(gaps(&behind) > gaps(&front) + 2, "and dashed, so it differs by more than its colour");
    }
}

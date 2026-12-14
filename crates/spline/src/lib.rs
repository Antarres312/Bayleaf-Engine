//! L2: curves of points with handles (`docs/roadmap.md`, M15 Splines). Enabled in the engine with
//! the `splines` feature; the Spline component itself is in `bayleaf-scene`.
//!
//! A [`Curve`] runs through its points in order (and back to the first when closed). Each point
//! has an in and an out handle, offsets from the point: between two points the curve is the cubic
//! Bezier segment from one point, pulled toward its out handle and the next point's in handle, to
//! the next point. Distances along it come from a table of arc lengths made once per curve, so
//! sampling at a distance, the nearest point to a position and copies spaced along it cost little.
//!
//! Up vectors lean on the curve's +Y: up is +Y turned to stand square to the direction, so a road
//! that climbs and turns never rolls by itself. Where the curve runs straight up or down, up is
//! carried over from just before, so it never flips. Each point may then roll the up about the
//! direction ([`Point::roll`]), eased from one point's roll to the next's by distance, so a road can
//! bank into a bend.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::fmt;

use bayleaf_core::math::{DMat4, DVec3};

/// Most points one curve has.
pub const MAX_POINTS: usize = 4096;
/// Farthest a point or a handle's end may be from the origin, each way, in the curve's units.
pub const MAX_COORDINATE: f64 = 1.0e7;
/// Table entries along each segment: distances come from the straight pieces between them.
pub const STEPS: usize = 32;
/// Most a point's roll turns, either way, in radians (ten turns).
pub const MAX_ROLL: f64 = 20.0 * std::f64::consts::PI;

/// One point of a curve, with its handles as offsets from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub position: DVec3,
    /// Pulls the segment that arrives at the point.
    pub in_handle: DVec3,
    /// Pulls the segment that leaves the point.
    pub out_handle: DVec3,
    /// Radians the up turns about the direction at the point: above 0 it leans to the right of the
    /// way the curve runs.
    pub roll: f64,
}

impl Point {
    /// A point with both handles on it (segments to and from it start straight toward the next handle).
    pub fn new(position: DVec3) -> Self {
        Self { position, in_handle: DVec3::ZERO, out_handle: DVec3::ZERO, roll: 0.0 }
    }
}

/// Why a curve cannot be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SplineError {
    /// More than [`MAX_POINTS`] points.
    TooManyPoints(usize),
    /// The point at this index has a coordinate that is not a number, or infinite.
    NotFinite(usize),
    /// The point at this index, or a handle's end, is farther than [`MAX_COORDINATE`] out.
    TooFar(usize),
    /// The point at this index has a roll that is not a number, or more than [`MAX_ROLL`] radians.
    BadRoll(usize),
}

impl fmt::Display for SplineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManyPoints(n) => write!(f, "a spline has at most {MAX_POINTS} points, not {n}"),
            Self::NotFinite(i) => write!(f, "point {i} has a coordinate that is not a finite number"),
            Self::TooFar(i) => write!(f, "point {i} or one of its handles is more than {MAX_COORDINATE} units from the origin"),
            Self::BadRoll(i) => write!(f, "point {i} has a roll that is not a finite number of at most {MAX_ROLL} radians either way"),
        }
    }
}

impl std::error::Error for SplineError {}

/// A place on a curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub position: DVec3,
    /// Along the curve, unit length.
    pub direction: DVec3,
    /// Square to the direction, unit length: as near to +Y as that allows, turned by the roll.
    pub up: DVec3,
    /// How far along the curve it is from its first point.
    pub distance: f64,
}

/// The place on a curve nearest to a position, and how far that position is from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nearest {
    pub sample: Sample,
    pub gap: f64,
}

/// One entry of the arc-length table: how far along, which segment and where in it.
#[derive(Clone, Copy, Debug)]
struct Entry {
    distance: f64,
    segment: usize,
    t: f64,
    position: DVec3,
    /// Up before the roll.
    up: DVec3,
    /// The roll here, eased by distance from the segment's first point's to its last's.
    roll: f64,
}

/// A curve of points with handles, open or closed, with its arc-length table.
#[derive(Clone, Debug)]
pub struct Curve {
    points: Vec<Point>,
    closed: bool,
    table: Vec<Entry>,
}

/// The cubic Bezier through `c` at `t`.
fn bezier(c: &[DVec3; 4], t: f64) -> DVec3 {
    let u = 1.0 - t;
    c[0] * (u * u * u) + c[1] * (3.0 * u * u * t) + c[2] * (3.0 * u * t * t) + c[3] * (t * t * t)
}

/// The derivative of the cubic Bezier through `c` at `t`.
fn bezier_tangent(c: &[DVec3; 4], t: f64) -> DVec3 {
    let u = 1.0 - t;
    (c[1] - c[0]) * (3.0 * u * u) + (c[2] - c[1]) * (6.0 * u * t) + (c[3] - c[2]) * (3.0 * t * t)
}

/// The length of the cubic Bezier through `c` from `t0` to `t1` (Gauss-Legendre, five points).
fn arc(c: &[DVec3; 4], t0: f64, t1: f64) -> f64 {
    const NODES: [(f64, f64); 5] = [
        (0.0, 0.568_888_888_888_888_9),
        (-0.538_469_310_105_683_1, 0.478_628_670_499_366_5),
        (0.538_469_310_105_683_1, 0.478_628_670_499_366_5),
        (-0.906_179_845_938_664, 0.236_926_885_056_189_08),
        (0.906_179_845_938_664, 0.236_926_885_056_189_08),
    ];
    let (half, middle) = ((t1 - t0) / 2.0, (t1 + t0) / 2.0);
    NODES.iter().map(|(x, w)| w * bezier_tangent(c, middle + half * x).length()).sum::<f64>() * half
}

/// The `t` between `from` and `to` that lies `along` the curve past `from`, starting at `guess`:
/// the table step is short, so a few Newton steps on the arc length settle it.
fn settle(c: &[DVec3; 4], from: f64, to: f64, along: f64, guess: f64) -> f64 {
    let mut t = guess;
    for _ in 0..3 {
        let speed = bezier_tangent(c, t).length();
        if speed <= 1e-12 {
            break;
        }
        t = (t - (arc(c, from, t) - along) / speed).clamp(from, to);
    }
    t
}

/// `v` made square to `direction` and unit length, if anything is left of it.
fn square_to(v: DVec3, direction: DVec3) -> Option<DVec3> {
    let left = v - direction * direction.dot(v);
    (left.length_squared() > 1e-12).then(|| left.normalize())
}

/// Below this share of +Y left square to the direction, up is carried over instead.
const STEEP: f64 = 0.05;

/// `up` turned by `roll` radians about `direction` (both unit length, square to each other): above
/// 0 toward the right of the way `direction` runs.
pub fn rolled(up: DVec3, direction: DVec3, roll: f64) -> DVec3 {
    if roll == 0.0 {
        return up;
    }
    let (sin, cos) = roll.sin_cos();
    (up * cos + direction.cross(up) * sin).normalize_or(up)
}

/// Up at `direction`: +Y square to it, or (where the curve runs nearly straight up or down)
/// `before` square to it.
fn up_at(direction: DVec3, before: Option<DVec3>) -> DVec3 {
    let lean = DVec3::Y - direction * direction.dot(DVec3::Y);
    if lean.length() > STEEP {
        return lean.normalize();
    }
    before.and_then(|b| square_to(b, direction)).or_else(|| square_to(DVec3::Z, direction)).unwrap_or_else(|| direction.any_orthonormal_vector())
}

impl Curve {
    /// A curve through `points` in order, back to the first when `closed`. Refuses more than
    /// [`MAX_POINTS`] points, coordinates that are not finite, and points or handle ends farther
    /// out than [`MAX_COORDINATE`].
    pub fn new(points: Vec<Point>, closed: bool) -> Result<Self, SplineError> {
        if points.len() > MAX_POINTS {
            return Err(SplineError::TooManyPoints(points.len()));
        }
        for (i, p) in points.iter().enumerate() {
            if !(p.position.is_finite() && p.in_handle.is_finite() && p.out_handle.is_finite()) {
                return Err(SplineError::NotFinite(i));
            }
            let far = |v: DVec3| v.abs().max_element() > MAX_COORDINATE;
            if far(p.position) || far(p.position + p.in_handle) || far(p.position + p.out_handle) {
                return Err(SplineError::TooFar(i));
            }
            if !(p.roll.is_finite() && p.roll.abs() <= MAX_ROLL) {
                return Err(SplineError::BadRoll(i));
            }
        }
        let mut curve = Self { points, closed, table: Vec::new() };
        curve.table = curve.make_table();
        Ok(curve)
    }

    /// The curve with its points and handles placed by `matrix` (a Bezier curve placed by a
    /// matrix is the curve of its placed points), so its distances are in the new space's units.
    pub fn transformed(&self, matrix: DMat4) -> Result<Self, SplineError> {
        let points = self
            .points
            .iter()
            .map(|p| Point {
                position: matrix.transform_point3(p.position),
                in_handle: matrix.transform_vector3(p.in_handle),
                out_handle: matrix.transform_vector3(p.out_handle),
                roll: p.roll,
            })
            .collect();
        Self::new(points, self.closed)
    }

    pub fn points(&self) -> &[Point] {
        &self.points
    }

    pub fn closed(&self) -> bool {
        self.closed
    }

    /// How many segments join the points: one fewer than the points, or as many when closed
    /// (none for fewer than two points).
    pub fn segments(&self) -> usize {
        match self.points.len() {
            0 | 1 => 0,
            n if self.closed => n,
            n => n - 1,
        }
    }

    /// The four control points of a segment.
    fn controls(&self, segment: usize) -> [DVec3; 4] {
        let n = self.points.len().max(1);
        let at = |i: usize| self.points.get(i % n).copied().unwrap_or(Point::new(DVec3::ZERO));
        let (a, b) = (at(segment), at(segment + 1));
        [a.position, a.position + a.out_handle, b.position + b.in_handle, b.position]
    }

    /// The unit direction of a segment at `t`; where its handles sit on its ends the derivative
    /// is zero there, so the way the segment goes just beside, or the chord, stands in.
    fn direction(&self, segment: usize, t: f64) -> DVec3 {
        let c = self.controls(segment);
        let d = bezier_tangent(&c, t);
        if d.length_squared() > 1e-18 {
            return d.normalize();
        }
        let (a, b) = ((t - 1e-3).max(0.0), (t + 1e-3).min(1.0));
        let near = bezier(&c, b) - bezier(&c, a);
        if near.length_squared() > 1e-18 {
            return near.normalize();
        }
        (c[3] - c[0]).try_normalize().unwrap_or(DVec3::X)
    }

    /// The roll of point `i`, going round on a closed curve.
    fn roll_of(&self, i: usize) -> f64 {
        let n = self.points.len().max(1);
        self.points.get(i % n).map_or(0.0, |p| p.roll)
    }

    fn make_table(&self) -> Vec<Entry> {
        let segments = self.segments();
        let mut table = Vec::with_capacity(segments * STEPS + 1);
        let first = self.points.first().map_or(DVec3::ZERO, |p| p.position);
        let mut up = up_at(if segments > 0 { self.direction(0, 0.0) } else { DVec3::X }, None);
        table.push(Entry { distance: 0.0, segment: 0, t: 0.0, position: first, up, roll: self.roll_of(0) });
        let mut distance = 0.0;
        let mut previous = first;
        for segment in 0..segments {
            let c = self.controls(segment);
            let (begins, from) = (table.len(), distance);
            for k in 1..=STEPS {
                let t = k as f64 / STEPS as f64;
                let position = bezier(&c, t);
                distance += position.distance(previous);
                previous = position;
                up = up_at(self.direction(segment, t), Some(up));
                table.push(Entry { distance, segment, t, position, up, roll: 0.0 });
            }
            // The roll eases from this segment's first point's to its last's by distance along it.
            let (r0, r1, span) = (self.roll_of(segment), self.roll_of(segment + 1), distance - from);
            for entry in &mut table[begins..] {
                let f = if span > 1e-12 { (entry.distance - from) / span } else { entry.t };
                entry.roll = r0 + (r1 - r0) * f;
            }
        }
        table
    }

    /// The curve's whole length.
    pub fn length(&self) -> f64 {
        self.table.last().map_or(0.0, |e| e.distance)
    }

    /// The place `distance` along the curve: past either end of an open curve, that end; a closed
    /// one goes round again. `None` without points, or for a distance that is not finite.
    pub fn sample(&self, distance: f64) -> Option<Sample> {
        let first = self.points.first()?;
        if !distance.is_finite() {
            return None;
        }
        let length = self.length();
        if self.table.len() < 2 || length <= 1e-12 {
            let direction = if self.segments() > 0 { self.direction(0, 0.0) } else { first.out_handle.try_normalize().unwrap_or(DVec3::X) };
            let up = rolled(up_at(direction, None), direction, first.roll);
            return Some(Sample { position: first.position, direction, up, distance: 0.0 });
        }
        let d = if self.closed { distance.rem_euclid(length) } else { distance.clamp(0.0, length) };
        let next = self.table.partition_point(|e| e.distance <= d).clamp(1, self.table.len() - 1);
        let (a, b) = (self.table[next - 1], self.table[next]);
        let span = b.distance - a.distance;
        let f = if span > 0.0 { ((d - a.distance) / span).clamp(0.0, 1.0) } else { 0.0 };
        // An entry that ends a segment starts the next one at 0.
        let (segment, from) = if a.segment == b.segment { (a.segment, a.t) } else { (b.segment, 0.0) };
        let controls = self.controls(segment);
        let t = settle(&controls, from, b.t, d - a.distance, from + (b.t - from) * f);
        let position = bezier(&controls, t);
        let direction = self.direction(segment, t);
        let up = square_to(a.up.lerp(b.up, f), direction).unwrap_or_else(|| up_at(direction, Some(a.up)));
        let up = rolled(up, direction, a.roll + (b.roll - a.roll) * f);
        Some(Sample { position, direction, up, distance: d })
    }

    /// The place at `fraction` of the curve's length (0 its start, 1 its end).
    pub fn sample_fraction(&self, fraction: f64) -> Option<Sample> {
        self.sample(self.length() * fraction)
    }

    /// The place on the curve nearest to `to`; `None` without points or for a position that is
    /// not finite.
    pub fn nearest(&self, to: DVec3) -> Option<Nearest> {
        if !to.is_finite() {
            return None;
        }
        if self.table.len() < 2 {
            let sample = self.sample(0.0)?;
            return Some(Nearest { sample, gap: sample.position.distance(to) });
        }
        let best =
            (0..self.table.len()).min_by(|a, b| self.table[*a].position.distance_squared(to).total_cmp(&self.table[*b].position.distance_squared(to)))?;
        let last = self.table.len() - 1;
        let step_before =
            if best > 0 { self.table[best].distance - self.table[best - 1].distance } else { self.table[last].distance - self.table[last - 1].distance };
        let step_after = if best < last { self.table[best + 1].distance - self.table[best].distance } else { self.table[1].distance };
        let centre = self.table[best].distance;
        let (mut lo, mut hi) = (centre - step_before, centre + step_after);
        if !self.closed {
            (lo, hi) = (lo.max(0.0), hi.min(self.length()));
        }
        // The gap shrinks toward the nearest place within one table step either side: narrow in on it.
        let gap = |d: f64| self.sample(d).map_or(f64::INFINITY, |s| s.position.distance_squared(to));
        for _ in 0..60 {
            let (m1, m2) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
            if gap(m1) <= gap(m2) {
                hi = m2;
            } else {
                lo = m1;
            }
        }
        let sample = self.sample((lo + hi) * 0.5)?;
        Some(Nearest { sample, gap: sample.position.distance(to) })
    }

    /// Places `spacing` apart along the curve from `start`, at most `limit` of them. A closed
    /// curve stops short of its start again. Empty for a spacing that is not more than 0.
    pub fn spaced(&self, start: f64, spacing: f64, limit: usize) -> Vec<Sample> {
        if !(spacing.is_finite() && spacing > 0.0 && start.is_finite()) || self.points.is_empty() {
            return Vec::new();
        }
        let length = self.length();
        let end = if self.closed { start.max(0.0) + length - spacing * 1e-6 } else { length + spacing * 1e-6 };
        let mut out = Vec::new();
        let mut d = start.max(0.0);
        while d <= end && out.len() < limit {
            if let Some(sample) = self.sample(d) {
                out.push(sample);
            }
            d += spacing;
        }
        out
    }

    /// Points along the curve close enough together to draw it as straight lines.
    pub fn polyline(&self) -> Vec<DVec3> {
        self.table.iter().map(|e| e.position).collect()
    }
}

/// Handles for a corner at `at`: each a third of the way toward its side's neighbour (none without
/// one), so a segment between two corners is a straight line. Returns (in, out).
pub fn corner_handles(before: Option<DVec3>, at: DVec3, after: Option<DVec3>) -> (DVec3, DVec3) {
    let toward = |other: Option<DVec3>| other.map_or(DVec3::ZERO, |o| (o - at) / 3.0);
    (toward(before), toward(after))
}

/// Handles `in_handle` and `out_handle` turned to lie on one line through the point, each keeping
/// its length, so the curve passes through it without a corner: along the way from the in
/// handle's end to the out handle's. Where both lie on the point, or point the same way back to
/// nothing, [`smooth_handles`] gives them. Returns (in, out).
pub fn aligned_handles(in_handle: DVec3, out_handle: DVec3, before: Option<DVec3>, at: DVec3, after: Option<DVec3>) -> (DVec3, DVec3) {
    let along = (out_handle - in_handle).try_normalize();
    match along {
        Some(along) if in_handle.length() + out_handle.length() > 1e-12 => (-along * in_handle.length(), along * out_handle.length()),
        _ => smooth_handles(before, at, after),
    }
}

/// Handles for a point at `at` that make the curve pass through it smoothly toward its
/// neighbours: along the line from the point before to the point after, each a third of the way
/// to its side's neighbour. Returns (in, out).
pub fn smooth_handles(before: Option<DVec3>, at: DVec3, after: Option<DVec3>) -> (DVec3, DVec3) {
    match (before, after) {
        (Some(b), Some(a)) => {
            let along = (a - b).try_normalize().unwrap_or(DVec3::ZERO);
            (-along * at.distance(b) / 3.0, along * at.distance(a) / 3.0)
        }
        (None, Some(a)) => {
            let out = (a - at) / 3.0;
            (-out, out)
        }
        (Some(b), None) => {
            let inward = (b - at) / 3.0;
            (inward, -inward)
        }
        (None, None) => (DVec3::ZERO, DVec3::ZERO),
    }
}

/// How a model is laid along a curve by [`bend`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// Whole copies end to end, each stretched a little so a whole number of them fill the curve.
    Repeat,
    /// One copy stretched over all of the curve.
    Stretch,
}

/// A model's vertices bent along a curve: every copy's vertices in the model's order, one copy
/// after another.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bent {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// How far along the curve each vertex was laid, in `positions`' order: what splits a long
    /// bent model into pieces.
    pub along: Vec<f32>,
    /// Copies laid.
    pub copies: usize,
    /// Copies the curve's length asks for: more than `copies` when `max_vertices` cut them.
    pub wanted: usize,
}

/// Lays a model (its `positions` and `normals`) along `curve`. The model's length is along its Z
/// axis and its front is its -Z, which runs the way the curve does: its largest Z at the curve's
/// start. Its X goes to the curve's right and its Y along the curve's up (with the roll), each
/// scaled by `across`. A curve of no length, or a model without vertices, lays nothing; a model
/// flat along Z counts as one unit long. At most `max_vertices` vertices are laid: copies past them
/// are left out.
pub fn bend(curve: &Curve, positions: &[[f32; 3]], normals: &[[f32; 3]], fit: Fit, across: [f64; 2], max_vertices: usize) -> Bent {
    let length = curve.length();
    if positions.is_empty() || length <= 1e-9 || !across.iter().all(|a| a.is_finite()) {
        return Bent::default();
    }
    let (low, high) = positions.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(f64::from(p[2])), hi.max(f64::from(p[2]))));
    let long = high - low;
    let model_length = if long > 1e-6 { long } else { 1.0 };
    let wanted = match fit {
        // Rounded, at least one, and no more than a curve could ever ask for.
        Fit::Repeat => (length / model_length).round().clamp(1.0, 1e9) as usize,
        Fit::Stretch => 1,
    };
    let copies = wanted.min(max_vertices / positions.len());
    let span = length / wanted as f64;
    let mut bent = Bent {
        positions: Vec::with_capacity(copies * positions.len()),
        normals: Vec::with_capacity(copies * positions.len()),
        along: Vec::with_capacity(copies * positions.len()),
        copies,
        wanted,
    };
    for copy in 0..copies {
        for (i, p) in positions.iter().enumerate() {
            let along = if long > 1e-6 { (high - f64::from(p[2])) / long } else { 0.5 };
            // The last copy ends just short of the curve's end, so on a closed curve it does not
            // wrap round to the start.
            let distance = (copy as f64 + along.clamp(0.0, 1.0)) * span;
            let Some(at) = curve.sample(distance.min(length * (1.0 - 1e-12))) else { return Bent::default() };
            bent.along.push(at.distance as f32);
            let right = at.direction.cross(at.up);
            let placed = at.position + right * (f64::from(p[0]) * across[0]) + at.up * (f64::from(p[1]) * across[1]);
            bent.positions.push(placed.as_vec3().to_array());
            // Normals go by the inverse of the stretch across, then are made unit length again.
            let n = normals.get(i).map_or(DVec3::Y, |n| DVec3::new(f64::from(n[0]), f64::from(n[1]), f64::from(n[2])));
            let unstretch = |v: f64, by: f64| if by.abs() > 1e-12 { v / by } else { v };
            let turned = right * unstretch(n.x, across[0]) + at.up * unstretch(n.y, across[1]) - at.direction * n.z;
            bent.normals.push(turned.normalize_or(at.up).as_vec3().to_array());
        }
    }
    bent
}

#[cfg(test)]
mod tests;

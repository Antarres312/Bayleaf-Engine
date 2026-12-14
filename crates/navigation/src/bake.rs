//! Baking walkable ground.
//!
//! On the ground (3D) this follows the heightfield approach from the public literature on
//! navigation baking: every collider triangle is cut into the columns of a grid over the area and
//! each piece fills a span of solid space in its column, marked walkable on top when the triangle is
//! no steeper than Max Slope. Spans that touch are merged (the higher top decides whether it is
//! walkable, unless the tops are within a step). The top of a walkable span is a floor when the next
//! span above leaves room for the agent's height; floors beside each other join when their heights
//! differ by no more than Step Height and the room between them still fits the agent. Finally the
//! ground is worn back from every edge by the agent's radius (a distance field with 2-3 chamfer
//! weights), so an agent's centre may go anywhere that is left.
//!
//! Flat (2D) is the same grid on the XY plane with one floor per column: a column is blocked where
//! its middle is within half a cell of a 2D collider, every open column joins its open neighbours,
//! and the same wearing back keeps the agent's radius from what is in the way.
//!
//! Seen from the side (a platformer) the grid is one row of columns along X, each sampled up its
//! middle in steps: a floor is where solid space (or a one-way shape facing up) has room for the
//! agent above it, and floors side by side join as on the ground. Ledges are then joined by jumps:
//! from the end of a ledge across to the floors within Jump Distance (down any way, up as high as
//! Jump Height), and up through or down through one-way shapes, wherever the agent's body clears
//! what is solid on the way (going up first, or across first when it drops).

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use bayleaf_core::math::{DVec2, DVec3};

use crate::grid::{AgentShape, Cell, DIRECTIONS, MAX_CELLS, MAX_COLUMNS, NONE, NavGrid};

/// What an area is baked with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BakeSettings {
    pub flat: bool,
    pub agent_radius: f64,
    pub agent_height: f64,
    /// Degrees.
    pub max_slope: f64,
    pub step_height: f64,
    pub cell_size: f64,
    /// How far the area is turned about the up axis (Y on the ground, Z flat), in radians.
    pub turn: f64,
    /// Flat and seen from the side, Y up (not turned).
    pub side: bool,
    /// Seen from the side, how high and how far across agents jump, in world units.
    pub jump_height: f64,
    pub jump_distance: f64,
    /// How hard agents fall, in world units per second squared: with Jump Height it gives the
    /// time a jump is in the air, and so the running speed it needs to get across.
    pub gravity: f64,
}

/// The gravity areas are baked with unless the project gives its own (world units per second
/// squared).
pub const STANDARD_GRAVITY: f64 = 9.81;

/// The running speed (world units per second across) a jump from `from` to `to` needs: an agent
/// leaping as high as `jump_height` above where it starts, falling by `gravity`, is in the air
/// until it comes down to `to`'s height, and must cross the distance between them in that time.
/// 0 when it goes straight up or down; infinite when `to` is higher than the leap reaches.
pub fn jump_speed(from: DVec3, to: DVec3, jump_height: f64, gravity: f64) -> f64 {
    let across = DVec2::new(to.x - from.x, to.z - from.z).length();
    let rise = to.y - from.y;
    if across <= 1e-9 {
        return 0.0;
    }
    let g = if gravity.is_finite() && gravity > 0.0 { gravity } else { STANDARD_GRAVITY };
    let up = (2.0 * g * jump_height.max(0.0)).sqrt();
    let left = up * up - 2.0 * g * rise;
    if left < 0.0 {
        return f64::INFINITY;
    }
    let seconds = (up + left.sqrt()) / g;
    if seconds > 0.0 { across / seconds } else { f64::INFINITY }
}

/// A 2D shape in the way, on the XY plane.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape2 {
    /// A convex outline, in order.
    Polygon(Vec<DVec2>),
    /// A ball: centre and radius.
    Circle(DVec2, f64),
    /// A segment grown by a radius.
    Capsule(DVec2, DVec2, f64),
}

impl Shape2 {
    /// How far `p` is from the shape (0 inside).
    pub fn distance(&self, p: DVec2) -> f64 {
        match self {
            Self::Circle(c, r) => ((p - *c).length() - r).max(0.0),
            Self::Capsule(a, b, r) => (segment_distance(p, *a, *b) - r).max(0.0),
            Self::Polygon(points) => polygon_distance(p, points),
        }
    }

    /// The shape in the frame of a grid (see [`NavGrid::frame`]).
    fn framed(&self, grid: &NavGrid) -> Self {
        let f = |p: DVec2| grid.plane(DVec3::new(p.x, p.y, 0.0));
        match self {
            Self::Circle(c, r) => Self::Circle(f(*c), *r),
            Self::Capsule(a, b, r) => Self::Capsule(f(*a), f(*b), *r),
            Self::Polygon(points) => Self::Polygon(points.iter().map(|p| f(*p)).collect()),
        }
    }

    /// The smallest and largest corners of a box around the shape.
    pub fn bounds(&self) -> (DVec2, DVec2) {
        match self {
            Self::Circle(c, r) => (*c - DVec2::splat(*r), *c + DVec2::splat(*r)),
            Self::Capsule(a, b, r) => (a.min(*b) - DVec2::splat(*r), a.max(*b) + DVec2::splat(*r)),
            Self::Polygon(points) => points.iter().fold((DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)), |(lo, hi), p| (lo.min(*p), hi.max(*p))),
        }
    }
}

fn segment_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let t = if ab.length_squared() > 0.0 { ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
    (p - (a + ab * t)).length()
}

fn polygon_distance(p: DVec2, points: &[DVec2]) -> f64 {
    if points.len() < 3 {
        return points.iter().map(|q| (p - *q).length()).fold(f64::INFINITY, f64::min);
    }
    // Inside a convex outline the point is on the same side of every edge.
    let sides: Vec<f64> = (0..points.len()).map(|i| (points[(i + 1) % points.len()] - points[i]).perp_dot(p - points[i])).collect();
    if sides.iter().all(|s| *s >= 0.0) || sides.iter().all(|s| *s <= 0.0) {
        return 0.0;
    }
    (0..points.len()).map(|i| segment_distance(p, points[i], points[(i + 1) % points.len()])).fold(f64::INFINITY, f64::min)
}

/// What baking takes from the scene: triangles of 3D colliders, or 2D shapes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Geometry {
    pub triangles: Vec<[DVec3; 3]>,
    pub shapes: Vec<Shape2>,
    /// 2D shapes solid only from above (one-way, facing up): seen from the side agents stand on
    /// them and pass through them otherwise; from above they are in the way as other shapes are.
    pub one_way: Vec<Shape2>,
}

/// A run of solid space in a column, in steps of the cell height, walkable on top or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Span {
    lo: i32,
    hi: i32,
    walk: bool,
}

/// Bakes the walkable ground inside the box from `min` to `max`: world space turned back by the
/// settings' turn about the up axis through the world's origin (world space when not turned). The
/// geometry is in world space.
pub fn bake(settings: &BakeSettings, min: DVec3, max: DVec3, geometry: &Geometry) -> Result<NavGrid, String> {
    let cell = settings.cell_size;
    if !(cell.is_finite() && cell > 0.0) || !min.is_finite() || !max.is_finite() {
        return Err("the area's size and cell size must be numbers above 0".to_owned());
    }
    let size = max - min;
    if settings.flat && settings.side {
        return bake_side(settings, min, max, geometry);
    }
    let (along_a, along_b) = if settings.flat { (size.x, size.y) } else { (size.x, size.z) };
    let width = (along_a / cell).ceil().max(1.0);
    let depth = (along_b / cell).ceil().max(1.0);
    if width * depth > MAX_COLUMNS as f64 {
        return Err(format!("the area is {width} by {depth} cells, more than {MAX_COLUMNS}: make the cells larger or the area smaller"));
    }
    let (width, depth) = (width as u32, depth as u32);
    // Floors are kept to half a cell's height, or finer when steps are small.
    let step = if settings.flat { 1.0 } else { (cell * 0.5).min((settings.step_height * 0.5).max(0.01)) };
    let agent = AgentShape { radius: settings.agent_radius, height: settings.agent_height, climb: settings.step_height };
    // Flat, the grid's plane is the area's middle along Z, not its back face.
    let corner = if settings.flat { DVec3::new(min.x, min.y, (min.z + max.z) * 0.5) } else { min };
    let mut grid = NavGrid::empty(settings.flat, corner, cell, step, width, depth, agent);
    if !settings.turn.is_finite() {
        return Err("the area's turn must be a number".to_owned());
    }
    grid.turn = settings.turn;
    grid.origin = grid.unframe(corner);
    let floors = if settings.flat {
        let shapes: Vec<Shape2> = geometry.shapes.iter().chain(&geometry.one_way).map(|s| s.framed(&grid)).collect();
        flat_floors(&grid, &shapes)
    } else {
        let triangles: Vec<[DVec3; 3]> = geometry.triangles.iter().map(|t| t.map(|p| grid.frame(p))).collect();
        ground_floors(&grid, settings, size.y, &triangles)?
    };
    let joined = join(&grid, &floors, settings);
    let kept = wear(&grid, &floors, &joined, settings.agent_radius);
    compact(&mut grid, &floors, &joined, &kept)?;
    Ok(grid)
}

/// Bakes an area seen from the side: one row of columns along X, floors stacked up each.
fn bake_side(settings: &BakeSettings, min: DVec3, max: DVec3, geometry: &Geometry) -> Result<NavGrid, String> {
    let cell = settings.cell_size;
    let size = max - min;
    let width = (size.x / cell).ceil().max(1.0);
    if width > MAX_COLUMNS as f64 {
        return Err(format!("the area is {width} cells across, more than {MAX_COLUMNS}: make the cells larger or the area smaller"));
    }
    let step = (cell * 0.5).min((settings.step_height * 0.5).max(0.01));
    let top = (size.y / step).ceil();
    if top > f64::from(u16::MAX) - 1.0 {
        return Err("the area is too tall for its cell size: make it lower or the cells larger".to_owned());
    }
    let agent = AgentShape { radius: settings.agent_radius, height: settings.agent_height, climb: settings.step_height };
    let mut grid = NavGrid::empty(true, DVec3::new(min.x, min.y, (min.z + max.z) * 0.5), cell, step, width as u32, 1, agent);
    grid.side = true;
    let room = (settings.agent_height / step).ceil() as i32;
    let solid = Solid::new(&geometry.shapes);
    let thin = Solid::new(&geometry.one_way);
    let mut floors: Floors = Vec::with_capacity(width as usize);
    let mut on_thin: Vec<Vec<bool>> = Vec::with_capacity(width as usize);
    for a in 0..width as u32 {
        let x = min.x + (f64::from(a) + 0.5) * cell;
        let at = |k: i32| min.y + (f64::from(k) + 0.5) * step;
        let hard: Vec<bool> = (0..top as i32).map(|k| solid.at(DVec2::new(x, at(k)))).collect();
        let soft: Vec<bool> = (0..top as i32).map(|k| thin.at(DVec2::new(x, at(k)))).collect();
        let (mut column, mut thins) = (Vec::new(), Vec::new());
        for k in 1..top as i32 {
            let (below, here) = (k as usize - 1, k as usize);
            if hard[here] || soft[here] || !(hard[below] || soft[below]) {
                continue;
            }
            let ceiling = (here..hard.len()).find(|i| hard[*i]).map_or(i32::MAX, |i| i as i32);
            if ceiling.saturating_sub(k) >= room {
                column.push((k, ceiling));
                thins.push(!hard[below]);
            }
        }
        floors.push(column);
        on_thin.push(thins);
    }
    let joined = join(&grid, &floors, settings);
    let kept = wear(&grid, &floors, &joined, settings.agent_radius);
    compact(&mut grid, &floors, &joined, &kept)?;
    let thin_cells: Vec<bool> = on_thin.iter().zip(&kept).flat_map(|(t, k)| t.iter().zip(k).filter(|(_, k)| **k).map(|(t, _)| *t)).collect();
    grid.jumps = side_jumps(&grid, settings, &solid, &thin_cells);
    grid.jump_speeds = grid
        .jumps
        .iter()
        .map(|(from, to)| {
            let speed = jump_speed(grid.position(*from as usize), grid.position(*to as usize), settings.jump_height, settings.gravity);
            // A jump baked is within reach; a leap only just so is kept at a speed that is finite.
            speed.min(f64::from(f32::MAX)) as f32
        })
        .collect();
    Ok(grid)
}

/// Shapes looked up by where they are along X.
struct Solid<'a> {
    shapes: Vec<(f64, f64, &'a Shape2)>,
}

impl<'a> Solid<'a> {
    fn new(shapes: &'a [Shape2]) -> Self {
        Self {
            shapes: shapes
                .iter()
                .filter_map(|s| {
                    let (lo, hi) = s.bounds();
                    (lo.is_finite() && hi.is_finite()).then_some((lo.x, hi.x, s))
                })
                .collect(),
        }
    }

    /// Whether `p` is inside a shape.
    fn at(&self, p: DVec2) -> bool {
        self.shapes.iter().any(|(lo, hi, s)| *lo <= p.x && p.x <= *hi && s.distance(p) <= 0.0)
    }

    /// Whether an agent `height` tall goes from feet at `a` to feet at `b` in a straight line
    /// without its body (its middle up from a little over its feet to its head) going into a shape.
    fn clear(&self, a: DVec2, b: DVec2, height: f64, spacing: f64) -> bool {
        let samples = ((b - a).length() / spacing.max(1e-3)).ceil().clamp(1.0, 4096.0) as usize;
        (0..=samples).all(|i| {
            let p = a.lerp(b, i as f64 / samples as f64);
            [0.15, 0.5, 0.9].iter().all(|f| !self.at(p + DVec2::new(0.0, height * f)))
        })
    }
}

/// The jumps of a grid seen from the side: from each end of a ledge across to the floors within
/// Jump Distance beyond it (and back up where that is no higher than Jump Height), and from a
/// floor up through a one-way shape above it and down through one it stands on.
fn side_jumps(grid: &NavGrid, settings: &BakeSettings, solid: &Solid, thin: &[bool]) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let climb = settings.step_height;
    let feet = |c: usize| {
        let p = grid.position(c);
        DVec2::new(p.x, p.y)
    };
    let mut add = |from: usize, to: usize, out: &mut Vec<(u32, u32)>| {
        if from != to && seen.insert((from, to)) {
            out.push((from as u32, to as u32));
        }
    };
    // The way the body goes: up first and then across when it lands higher, across first and then
    // down when it lands lower.
    let way_clear = |from: usize, to: usize| {
        let (a, b) = (feet(from), feet(to));
        let corner = if b.y >= a.y { DVec2::new(a.x, b.y) } else { DVec2::new(b.x, a.y) };
        let lift = DVec2::new(0.0, grid.step);
        solid.clear(a + lift, corner + lift, settings.agent_height, grid.cell * 0.5)
            && solid.clear(corner + lift, b + lift, settings.agent_height, grid.cell * 0.5)
    };
    let reach = (settings.jump_distance / grid.cell).floor().max(1.0) as i64;
    for from in 0..grid.cells.len() {
        let Some(cell) = grid.cells.get(from) else { continue };
        let (a, _) = grid.coords(cell.column);
        let here = feet(from);
        for (d, (da, _)) in DIRECTIONS.iter().enumerate() {
            if *da == 0 || grid.neighbour(from, d).is_some() {
                continue;
            }
            // The end of a ledge facing `da`: the floors of the columns beyond.
            for k in 1..=reach {
                let Some(column) = grid.column(a + da * k, 0) else { break };
                for to in grid.column_cells(column) {
                    let rise = feet(to).y - here.y;
                    if rise > settings.jump_height || (k == 1 && rise.abs() <= climb) || !way_clear(from, to) {
                        continue;
                    }
                    add(from, to, &mut out);
                    if -rise <= settings.jump_height {
                        add(to, from, &mut out);
                    }
                }
            }
        }
        // Through one-way shapes: down from one it stands on, up to one above.
        let below = grid.column_cells(cell.column).filter(|c| feet(*c).y < here.y).max_by(|p, q| feet(*p).y.total_cmp(&feet(*q).y));
        if let Some(below) = below
            && thin.get(from).copied().unwrap_or(false)
            && way_clear(from, below)
        {
            add(from, below, &mut out);
            if here.y - feet(below).y <= settings.jump_height {
                add(below, from, &mut out);
            }
        }
    }
    out
}

/// Each column's floors: the height of each, in steps, and the room above it.
type Floors = Vec<Vec<(i32, i32)>>;

/// Flat floors, from shapes in the grid's frame.
fn flat_floors(grid: &NavGrid, shapes: &[Shape2]) -> Floors {
    let half = grid.cell * 0.5;
    let origin = grid.plane(grid.origin);
    let mut floors: Floors = vec![vec![(0, i32::MAX)]; grid.width as usize * grid.depth as usize];
    // Each shape blocks the columns whose middles are within half a cell of it, looked for only
    // among the columns its bounds cover.
    for shape in shapes {
        let (lo, hi) = shape.bounds();
        if !(lo.is_finite() && hi.is_finite()) {
            continue;
        }
        let (a0, b0) = grid.coords_at(lo - DVec2::splat(half));
        let (a1, b1) = grid.coords_at(hi + DVec2::splat(half));
        for b in b0.max(0)..=b1.min(i64::from(grid.depth) - 1) {
            for a in a0.max(0)..=a1.min(i64::from(grid.width) - 1) {
                let Some(column) = grid.column(a, b) else { continue };
                let middle = origin + DVec2::new(a as f64 + 0.5, b as f64 + 0.5) * grid.cell;
                if shape.distance(middle) < half {
                    floors[column as usize].clear();
                }
            }
        }
    }
    floors
}

fn ground_floors(grid: &NavGrid, settings: &BakeSettings, height: f64, triangles: &[[DVec3; 3]]) -> Result<Floors, String> {
    let top = (height / grid.step).ceil();
    if top > f64::from(u16::MAX) - 1.0 {
        return Err("the area is too tall for its cell size: make it lower or the cells larger".to_owned());
    }
    let top = top as i32;
    let columns = grid.width as usize * grid.depth as usize;
    let mut spans: Vec<Vec<Span>> = vec![Vec::new(); columns];
    let flat_enough = settings.max_slope.clamp(0.0, 90.0).to_radians().cos();
    let merge = (settings.step_height / grid.step).floor() as i32;
    for tri in triangles {
        let normal = (tri[1] - tri[0]).cross(tri[2] - tri[0]);
        if normal.length_squared() <= 0.0 || !normal.is_finite() {
            continue;
        }
        let walk = normal.normalize().y.abs() >= flat_enough;
        rasterize(grid, tri, top, |column, lo, hi| add_span(&mut spans[column], Span { lo, hi, walk }, merge));
    }
    let room = (settings.agent_height / grid.step).ceil() as i32;
    Ok(spans
        .iter()
        .map(|column| {
            let mut floors = Vec::new();
            for (i, span) in column.iter().enumerate() {
                let ceiling = column.get(i + 1).map_or(i32::MAX, |above| above.lo);
                if span.walk && span.hi >= 0 && span.hi <= top && ceiling.saturating_sub(span.hi) >= room {
                    floors.push((span.hi, ceiling));
                }
            }
            floors
        })
        .collect())
}

/// Cuts a triangle (in the grid's frame) into the grid's columns; `add` gets each column it covers
/// with the lowest and highest step of its piece there.
fn rasterize(grid: &NavGrid, tri: &[DVec3; 3], top: i32, mut add: impl FnMut(usize, i32, i32)) {
    let o = grid.frame(grid.origin);
    let lo = tri[0].min(tri[1]).min(tri[2]);
    let hi = tri[0].max(tri[1]).max(tri[2]);
    if hi.y < o.y || lo.y > o.y + f64::from(top) * grid.step {
        return;
    }
    let a0 = (((lo.x - o.x) / grid.cell).floor() as i64).max(0);
    let a1 = (((hi.x - o.x) / grid.cell).floor() as i64).min(i64::from(grid.width) - 1);
    let b0 = (((lo.z - o.z) / grid.cell).floor() as i64).max(0);
    let b1 = (((hi.z - o.z) / grid.cell).floor() as i64).min(i64::from(grid.depth) - 1);
    let poly = tri.to_vec();
    for b in b0..=b1 {
        let z0 = o.z + b as f64 * grid.cell;
        let row = clip(&clip(&poly, 2, z0, true), 2, z0 + grid.cell, false);
        if row.is_empty() {
            continue;
        }
        for a in a0..=a1 {
            let x0 = o.x + a as f64 * grid.cell;
            let piece = clip(&clip(&row, 0, x0, true), 0, x0 + grid.cell, false);
            if piece.is_empty() {
                continue;
            }
            let (ymin, ymax) = piece.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), p| (l.min(p.y), h.max(p.y)));
            let lo = ((ymin - o.y) / grid.step).floor().clamp(-1.0, f64::from(top) + 1.0) as i32;
            let hi = ((ymax - o.y) / grid.step).ceil().clamp(-1.0, f64::from(top) + 1.0) as i32;
            if let Some(column) = grid.column(a, b) {
                add(column as usize, lo, hi.max(lo));
            }
        }
    }
}

/// The part of a polygon on one side of the plane where coordinate `axis` is `value`: the side
/// above it when `keep_above`.
fn clip(poly: &[DVec3], axis: usize, value: f64, keep_above: bool) -> Vec<DVec3> {
    let side = |p: &DVec3| if keep_above { p[axis] - value } else { value - p[axis] };
    let mut out = Vec::with_capacity(poly.len() + 2);
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        let (sp, sq) = (side(&p), side(&q));
        if sp >= 0.0 {
            out.push(p);
        }
        if (sp >= 0.0) != (sq >= 0.0) {
            let t = sp / (sp - sq);
            out.push(p + (q - p) * t);
        }
    }
    out
}

/// Adds a span to a column, merging it with the spans it touches.
fn add_span(column: &mut Vec<Span>, mut new: Span, merge: i32) {
    let mut i = 0;
    while i < column.len() {
        let s = column[i];
        if s.hi < new.lo {
            i += 1;
            continue;
        }
        if s.lo > new.hi {
            break;
        }
        // They overlap or touch: one span, walkable as its top says.
        if (s.hi - new.hi).abs() <= merge {
            new.walk |= s.walk;
        } else if s.hi > new.hi {
            new.walk = s.walk;
        }
        new.lo = new.lo.min(s.lo);
        new.hi = new.hi.max(s.hi);
        column.remove(i);
    }
    column.insert(i, new);
}

/// For each floor, the floor of each neighbouring column it joins (its place there), or [`NONE`].
fn join(grid: &NavGrid, floors: &Floors, settings: &BakeSettings) -> Vec<Vec<[u8; 4]>> {
    let heights = !settings.flat || settings.side;
    let climb = if heights { (settings.step_height / grid.step).floor() as i32 } else { 0 };
    let room = if heights { (settings.agent_height / grid.step).ceil() as i32 } else { 0 };
    floors
        .iter()
        .enumerate()
        .map(|(column, here)| {
            let (a, b) = grid.coords(column as u32);
            here.iter()
                .map(|(y, ceiling)| {
                    let mut links = [NONE; 4];
                    for (d, (da, db)) in DIRECTIONS.iter().enumerate() {
                        let Some(other) = grid.column(a + da, b + db) else { continue };
                        let best = floors[other as usize]
                            .iter()
                            .enumerate()
                            .filter(|(_, (oy, oc))| (oy - y).abs() <= climb && (*oc).min(*ceiling).saturating_sub(*oy.max(y)) >= room)
                            .min_by_key(|(_, (oy, _))| (oy - y).abs());
                        if let Some((at, _)) = best {
                            links[d] = u8::try_from(at).unwrap_or(NONE);
                        }
                    }
                    links
                })
                .collect()
        })
        .collect()
}

/// Which floors are at least `radius` from every edge of the walkable ground.
fn wear(grid: &NavGrid, floors: &Floors, joined: &[Vec<[u8; 4]>], radius: f64) -> Vec<Vec<bool>> {
    // A floor's distance from the nearest edge in chamfer units: 2 a cell straight, 3 diagonally.
    let limit = 2.0 * (radius / grid.cell - 0.5);
    let mut distance: Vec<Vec<u32>> = floors.iter().map(|f| vec![u32::MAX; f.len()]).collect();
    if limit <= 0.0 {
        return floors.iter().map(|f| vec![true; f.len()]).collect();
    }
    let at = |column: usize, layer: usize, d: usize| -> Option<(usize, usize)> {
        let link = *joined.get(column)?.get(layer)?.get(d)?;
        if link == NONE {
            return None;
        }
        let (a, b) = grid.coords(column as u32);
        let (da, db) = DIRECTIONS[d];
        Some((grid.column(a + da, b + db)? as usize, usize::from(link)))
    };
    let mut queue = BinaryHeap::new();
    // Seen from the side only the ways along the row are edges: there are none across it.
    let edge = |l: &[u8; 4]| if grid.side { l[0] == NONE || l[2] == NONE } else { l.contains(&NONE) };
    for (column, links) in joined.iter().enumerate() {
        for (layer, l) in links.iter().enumerate() {
            if edge(l) {
                distance[column][layer] = 0;
                queue.push(Reverse((0u32, column, layer)));
            }
        }
    }
    while let Some(Reverse((d, column, layer))) = queue.pop() {
        if d > distance[column][layer] || f64::from(d) >= limit {
            continue;
        }
        for dir in 0..4 {
            let Some(next) = at(column, layer, dir) else { continue };
            let mut steps = vec![(next, d + 2)];
            if let Some(diag) = at(next.0, next.1, (dir + 1) % 4) {
                steps.push((diag, d + 3));
            }
            for ((c, l), nd) in steps {
                if nd < distance[c][l] {
                    distance[c][l] = nd;
                    queue.push(Reverse((nd, c, l)));
                }
            }
        }
    }
    distance.iter().map(|column| column.iter().map(|d| f64::from(*d) >= limit).collect()).collect()
}

/// Writes the floors that are kept into the grid, with their links to other kept floors.
fn compact(grid: &mut NavGrid, floors: &Floors, joined: &[Vec<[u8; 4]>], kept: &[Vec<bool>]) -> Result<(), String> {
    // Each floor's place among the kept floors of its column.
    let places: Vec<Vec<u8>> = kept
        .iter()
        .map(|column| {
            let mut n = 0u8;
            column
                .iter()
                .map(|k| {
                    if *k {
                        n = n.saturating_add(1);
                        n - 1
                    } else {
                        NONE
                    }
                })
                .collect()
        })
        .collect();
    let mut total = 0usize;
    for (column, here) in floors.iter().enumerate() {
        let (a, b) = grid.coords(column as u32);
        for (layer, (y, _)) in here.iter().enumerate() {
            if !kept[column][layer] {
                continue;
            }
            let mut links = [NONE; 4];
            for (d, (da, db)) in DIRECTIONS.iter().enumerate() {
                let link = joined[column][layer][d];
                if link == NONE {
                    continue;
                }
                if let Some(other) = grid.column(a + da, b + db) {
                    links[d] = places[other as usize].get(usize::from(link)).copied().unwrap_or(NONE);
                }
            }
            grid.cells.push(Cell { column: column as u32, y: u16::try_from(*y).unwrap_or(0), links });
            total += 1;
            if total > MAX_CELLS {
                return Err("the area has too many walkable cells: make the cells larger or the area smaller".to_owned());
            }
        }
        grid.starts[column + 1] = total as u32;
    }
    Ok(())
}

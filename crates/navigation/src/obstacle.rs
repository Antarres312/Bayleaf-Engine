//! Obstacles that move: boxes and round shapes in the agents' way that are not baked into the
//! ground. Agents step aside as they come (as for each other), and the ones that cut paths leave
//! the cells under them, grown by the agent's radius, out of the paths found and walked, wherever
//! they are now, so moving one needs no bake.

use std::collections::HashSet;

use bayleaf_core::math::{DQuat, DVec2, DVec3};

use crate::grid::NavGrid;

/// Something in the agents' way, as it stands now (world space).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Obstacle {
    pub centre: DVec3,
    /// Half its width, height and depth along its own axes (flat: width and height across the XY
    /// plane, then depth); round, the width is its diameter.
    pub half: DVec3,
    /// How it is turned: its footprint is its own XZ (flat, XY) box or disc, turned so.
    pub rotation: DQuat,
    pub round: bool,
    /// How fast it goes, in world units per second.
    pub velocity: DVec3,
    /// Paths go round where it is now.
    pub cuts: bool,
}

impl Obstacle {
    /// How far `p` is from the obstacle across the plane (the ground's XZ, or XY flat); 0 inside.
    /// The obstacle's shape is turned in full first, so a tilted or raised one is measured by the
    /// ground it stands over, not by its own turned axes.
    pub fn distance(&self, flat: bool, p: DVec3) -> f64 {
        let across = |q: DVec3| if flat { DVec2::new(q.x, q.y) } else { DVec2::new(q.x, q.z) };
        self.footprint(flat, across).distance(across(p))
    }

    /// The radius of a circle round it on the plane, from its centre.
    pub fn reach(&self, flat: bool) -> f64 {
        let across = |q: DVec3| if flat { DVec2::new(q.x, q.y) } else { DVec2::new(q.x, q.z) };
        let footprint = self.footprint(flat, across);
        let middle = across(self.centre);
        match footprint {
            Footprint::Circle { radius, .. } => radius,
            Footprint::Outline(points) => points.iter().map(|p| p.distance(middle)).fold(0.0, f64::max),
        }
    }

    /// The axis it is round about, and its points: the corners of its box, or two rings round its
    /// axis (its own Y; flat, its own Z) at its two ends.
    fn points(&self, flat: bool) -> Vec<DVec3> {
        let local: Vec<DVec3> = if self.round {
            let (radius, end) = if flat { (self.half.x, self.half.z) } else { (self.half.x, self.half.y) };
            (0..RING)
                .flat_map(|i| {
                    let turn = std::f64::consts::TAU * i as f64 / RING as f64;
                    let (a, b) = (radius * turn.cos(), radius * turn.sin());
                    if flat { [DVec3::new(a, b, end), DVec3::new(a, b, -end)] } else { [DVec3::new(a, end, b), DVec3::new(a, -end, b)] }
                })
                .collect()
        } else {
            (0..8)
                .map(|i| DVec3::new(if i & 1 == 0 { -1.0 } else { 1.0 }, if i & 2 == 0 { -1.0 } else { 1.0 }, if i & 4 == 0 { -1.0 } else { 1.0 }) * self.half)
                .collect()
        };
        local.into_iter().map(|p| self.centre + self.rotation * p).collect()
    }

    /// Its shadow straight down onto the plane, in the plane's coordinates (`across`): a circle
    /// when it is round and stands upright on the plane, else the outline round its points.
    fn footprint(&self, flat: bool, across: impl Fn(DVec3) -> DVec2) -> Footprint {
        if self.round {
            let axis = self.rotation * if flat { DVec3::Z } else { DVec3::Y };
            let upright = if flat { axis.z.abs() } else { axis.y.abs() };
            if upright > 0.9999 {
                return Footprint::Circle { centre: across(self.centre), radius: self.half.x };
            }
        }
        Footprint::Outline(hull(self.points(flat).into_iter().map(across).collect()))
    }

    /// Its lowest and highest points (along Y).
    fn heights(&self) -> (f64, f64) {
        self.points(false).iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), p| (low.min(p.y), high.max(p.y)))
    }

    /// Whether it is in the way of an agent standing on a floor at height `floor` (flat, always).
    fn in_the_way(heights: (f64, f64), grid: &NavGrid, floor: f64) -> bool {
        grid.flat || (heights.0 <= floor + grid.agent.height && heights.1 >= floor - grid.agent.climb)
    }

    fn sound(&self) -> bool {
        self.centre.is_finite() && self.half.is_finite() && self.rotation.is_finite() && self.rotation.is_normalized() && self.half.max_element() <= 1.0e5
    }
}

/// How many points stand for each ring of a round obstacle that leans over.
const RING: usize = 24;

/// An obstacle's ground across the plane.
enum Footprint {
    Circle {
        centre: DVec2,
        radius: f64,
    },
    /// A convex outline, its corners counter-clockwise (one or two points when it is that thin).
    Outline(Vec<DVec2>),
}

impl Footprint {
    /// How far `q` is from it; 0 inside.
    fn distance(&self, q: DVec2) -> f64 {
        match self {
            Footprint::Circle { centre, radius } => (q.distance(*centre) - radius).max(0.0),
            Footprint::Outline(points) => {
                let edge = |a: DVec2, b: DVec2| {
                    let ab = b - a;
                    let t = if ab.length_squared() > 0.0 { ((q - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
                    q.distance(a + ab * t)
                };
                match points.len() {
                    0 => f64::INFINITY,
                    1 => q.distance(points[0]),
                    n => {
                        let pairs = (0..n).map(|i| (points[i], points[(i + 1) % n]));
                        if n > 2 && pairs.clone().all(|(a, b)| (b - a).perp_dot(q - a) >= 0.0) {
                            return 0.0;
                        }
                        pairs.map(|(a, b)| edge(a, b)).fold(f64::INFINITY, f64::min)
                    }
                }
            }
        }
    }
}

/// The convex outline round `points`, counter-clockwise (Andrew's monotone chain).
fn hull(mut points: Vec<DVec2>) -> Vec<DVec2> {
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    points.dedup_by(|a, b| a.distance(*b) < 1e-12);
    if points.len() < 3 {
        return points;
    }
    let mut lower: Vec<DVec2> = Vec::new();
    for p in &points {
        while lower.len() >= 2 && (lower[lower.len() - 1] - lower[lower.len() - 2]).perp_dot(*p - lower[lower.len() - 2]) <= 0.0 {
            lower.pop();
        }
        lower.push(*p);
    }
    let mut upper: Vec<DVec2> = Vec::new();
    for p in points.iter().rev() {
        while upper.len() >= 2 && (upper[upper.len() - 1] - upper[upper.len() - 2]).perp_dot(*p - upper[upper.len() - 2]) <= 0.0 {
            upper.pop();
        }
        upper.push(*p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// The cells of `grid` that the obstacles cutting paths stand on, grown by the agent's radius.
/// Each obstacle's ground is its whole shape seen from straight above (as turned), and it is in
/// the way of a floor when its lowest point is below an agent's head there and its highest above
/// what the agent climbs.
pub fn blocked(grid: &NavGrid, obstacles: &[Obstacle]) -> HashSet<usize> {
    let mut out = HashSet::new();
    for o in obstacles.iter().filter(|o| o.cuts && o.sound()) {
        let grow = grid.agent.radius;
        let footprint = o.footprint(grid.flat, |p| grid.plane(p));
        let reach = o.reach(grid.flat) + grow + grid.cell;
        let heights = o.heights();
        let centre = grid.plane(o.centre);
        let (a0, b0) = grid.coords_at(centre - DVec2::splat(reach));
        let (a1, b1) = grid.coords_at(centre + DVec2::splat(reach));
        for b in b0.max(0)..=b1.min(i64::from(grid.depth) - 1) {
            for a in a0.max(0)..=a1.min(i64::from(grid.width) - 1) {
                let Some(column) = grid.column(a, b) else { continue };
                for cell in grid.column_cells(column) {
                    if Obstacle::in_the_way(heights, grid, grid.floor(cell)) && footprint.distance(grid.plane(grid.position(cell))) < grow {
                        out.insert(cell);
                    }
                }
            }
        }
    }
    out
}

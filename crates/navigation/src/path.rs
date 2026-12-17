//! Finding paths on baked ground: A* over the cells (straight and diagonal steps, a diagonal only
//! where both ways round are open), across links where they are open and from one area onto the
//! next where their edges meet, then pulled straight: each corner is dropped while the agent can go
//! straight past it across walkable cells.
//!
//! Areas are baked apart, each worn back from its box's sides by the agent's radius, so two areas
//! side by side (or overlapping) leave a strip between their grounds. A cell at the edge of its
//! ground that faces its box's side within the agent's radius (and a cell or so) is joined to the
//! nearest cell of another area just past that side, at a height the agent can step to: a path
//! walks straight across the strip from one to the other.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};

use bayleaf_core::math::{DVec2, DVec3};

use crate::grid::{DIRECTIONS, NavGrid};
use crate::obstacle::{Obstacle, blocked};

/// How agents cross a link.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LinkKind {
    /// Through the air.
    #[default]
    Jump,
    /// Walking, through something that may shut.
    Door,
}

/// A way between two places that baking does not join (world space).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub from: DVec3,
    pub to: DVec3,
    pub both_ways: bool,
    pub kind: LinkKind,
}

/// A corner of a path. `link` says the way to it from the corner before is across a link, and
/// `via` which link that is; `area` is the grid it is on (the way to a corner on another area than
/// the corner before, not across a link, steps from one area onto the next).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Waypoint {
    pub position: DVec3,
    pub link: Option<LinkKind>,
    pub via: Option<Link>,
    pub area: usize,
}

impl Waypoint {
    /// A corner reached over the ground of grid `area`.
    pub fn on_ground(position: DVec3, area: usize) -> Self {
        Self { position, link: None, via: None, area }
    }
}

/// How far from the ground a point may be and still find it, in world units.
pub const REACH: f64 = 3.0;

/// The grid a point is on: the first whose plane covers it with a walkable cell near.
pub fn grid_at(grids: &[NavGrid], p: DVec3) -> Option<(usize, usize)> {
    grids.iter().enumerate().filter(|(_, g)| g.covers(g.plane(p))).find_map(|(i, g)| g.nearest(p, link_reach(g)).map(|cell| (i, cell))).or_else(|| {
        // Off every grid: the nearest cell of any within reach.
        grids
            .iter()
            .enumerate()
            .filter_map(|(i, g)| g.nearest(p, REACH).map(|c| (i, c, g.position(c).distance_squared(p))))
            .min_by(|a, b| a.2.total_cmp(&b.2))
            .map(|(i, c, _)| (i, c))
    })
}

/// How far a link's end may be from the ground it joins.
pub(crate) fn link_reach(grid: &NavGrid) -> f64 {
    (grid.agent.radius + grid.cell * 2.0).max(REACH)
}

/// A path from `from` to `to` on the grids, across the open `links` and from area to area where
/// their edges meet. The first corner is where it starts, the last where it ends, each moved onto
/// the walkable ground nearest it (an agent closer to a wall than its radius starts at the edge of
/// the ground). Flat, every corner keeps the Z of `from`. `None` when there is none.
pub fn find_path(grids: &[NavGrid], from: DVec3, to: DVec3, links: &[Link]) -> Option<Vec<Waypoint>> {
    find_path_avoiding(grids, from, to, links, &[])
}

/// As [`find_path`], round the obstacles that cut paths, where they are now: it leaves out the
/// cells under them grown by the agent's radius (except where it starts and ends).
pub fn find_path_avoiding(grids: &[NavGrid], from: DVec3, to: DVec3, links: &[Link], obstacles: &[Obstacle]) -> Option<Vec<Waypoint>> {
    find_path_at(grids, from, to, links, obstacles, f64::INFINITY)
}

/// As [`find_path_avoiding`], for an agent running at `speed`: it takes only the baked jumps
/// that need no more speed than that (see [`NavGrid::jump_speeds`]).
pub fn find_path_at(grids: &[NavGrid], from: DVec3, to: DVec3, links: &[Link], obstacles: &[Obstacle], speed: f64) -> Option<Vec<Waypoint>> {
    let start = grid_at(grids, from)?;
    let goal = grid_at(grids, to)?;
    let jumps = link_edges(grids, links, speed);
    let shut: Vec<HashSet<usize>> = grids.iter().map(|g| blocked(g, obstacles)).collect();
    let open = |p: Place| p == start || p == goal || shut.get(p.0).is_none_or(|s| !s.contains(&p.1));
    let steps = search(grids, start, goal, &jumps, &open)?;
    let (first, last) = (grids.get(start.0)?, grids.get(goal.0)?);
    let start_point = first.onto(start.1, from);
    let end_point = last.onto(goal.1, to);
    let mut out = pull(grids, &steps, start_point, end_point, &open);
    if first.flat {
        for w in &mut out {
            w.position.z = from.z;
        }
    }
    Some(out)
}

/// A place on the grids: the grid, and the cell on it.
type Place = (usize, usize);

/// A crossing between places that are not side by side on one grid: how it is crossed and the
/// link of the scene it is (neither when stepping from one area onto the next; a jump baked into a
/// grid is no link of the scene), and from where to where.
type Crossed = (Option<LinkKind>, Option<Link>, DVec3, DVec3);

/// A step of a found way: to a place, across a crossing or not.
#[derive(Clone, Copy, Debug)]
struct Step {
    place: Place,
    link: Option<Crossed>,
}

type Jumps = HashMap<Place, Vec<(Place, f64, Crossed)>>;

/// The links as ways from place to place: each end's place, its cost the distance across; and the
/// jumps baked into the grids (seen from the side) that an agent running at `speed` makes, as
/// links that are always there.
fn link_edges(grids: &[NavGrid], links: &[Link], speed: f64) -> Jumps {
    let mut out: Jumps = HashMap::new();
    for (g, grid) in grids.iter().enumerate() {
        for (i, (from, to)) in grid.jumps.iter().enumerate() {
            if f64::from(grid.jump_speed(i)) > speed {
                continue;
            }
            let (a, b) = (*from as usize, *to as usize);
            let (pa, pb) = (grid.position(a), grid.position(b));
            out.entry((g, a)).or_default().push(((g, b), pa.distance(pb).max(grid.cell), (Some(LinkKind::Jump), None, pa, pb)));
        }
    }
    for link in links {
        let (Some(a), Some(b)) = (grid_at(grids, link.from), grid_at(grids, link.to)) else { continue };
        let (Some(ga), Some(gb)) = (grids.get(a.0), grids.get(b.0)) else { continue };
        if a == b {
            continue;
        }
        let cost = link.from.distance(link.to).max(ga.cell);
        let (pa, pb) = (ga.onto(a.1, link.from), gb.onto(b.1, link.to));
        out.entry(a).or_default().push((b, cost, (Some(link.kind), Some(*link), pa, pb)));
        if link.both_ways {
            out.entry(b).or_default().push((a, cost, (Some(link.kind), Some(*link), pb, pa)));
        }
    }
    out
}

/// The places of other areas a place at the edge of its ground steps onto: for each side of the
/// cell with no cell beside it that faces its box's side within the agent's radius and a cell and
/// a half, the nearest cell of another area of the same kind just past that side, at a height the
/// agent can step to.
fn joins(grids: &[NavGrid], place: Place) -> Vec<(Place, f64, Crossed)> {
    let mut out = Vec::new();
    let Some(g) = grids.get(place.0) else { return out };
    let Some(cell) = g.cells.get(place.1) else { return out };
    if grids.len() < 2 {
        return out;
    }
    let (a, b) = g.coords(cell.column);
    let here = g.position(place.1);
    for (d, (da, db)) in DIRECTIONS.iter().enumerate() {
        if g.neighbour(place.1, d).is_some() {
            continue;
        }
        let cells_to_side = match (da, db) {
            (1, _) => i64::from(g.width) - 1 - a,
            (-1, _) => a,
            (_, 1) => i64::from(g.depth) - 1 - b,
            _ => b,
        };
        let gap = (cells_to_side as f64 + 0.5) * g.cell;
        if gap > g.agent.radius + 1.5 * g.cell {
            continue;
        }
        let probe = here + g.along(DVec2::new(*da as f64, *db as f64)) * (gap + g.agent.radius + g.cell);
        for (h, other) in grids.iter().enumerate() {
            if h == place.0 || other.flat != g.flat || other.side != g.side {
                continue;
            }
            let Some(there_cell) = other.nearest(probe, g.agent.radius + 2.0 * g.cell) else { continue };
            let there = other.position(there_cell);
            if g.heights() && (there.y - here.y).abs() > g.agent.climb.max(other.agent.climb) + g.step.max(other.step) {
                continue;
            }
            out.push(((h, there_cell), here.distance(there), (None, None, here, there)));
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
struct Open(f64, Place);

impl Eq for Open {}
impl Ord for Open {
    fn cmp(&self, other: &Self) -> Ordering {
        other.0.total_cmp(&self.0).then(other.1.cmp(&self.1))
    }
}
impl PartialOrd for Open {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A* from `start` to `goal`: the steps, the first being `start`.
fn search(grids: &[NavGrid], start: Place, goal: Place, jumps: &Jumps, open_place: &dyn Fn(Place) -> bool) -> Option<Vec<Step>> {
    let at = |p: Place| grids.get(p.0).map_or(DVec3::ZERO, |g| g.position(p.1));
    let target = at(goal);
    let h = |p: Place| at(p).distance(target);
    let mut cost: HashMap<Place, f64> = HashMap::new();
    let mut came: HashMap<Place, Step> = HashMap::new();
    let mut open = BinaryHeap::new();
    cost.insert(start, 0.0);
    open.push(Open(h(start), start));
    while let Some(Open(_, place)) = open.pop() {
        if place == goal {
            return Some(walk_back(start, goal, &came));
        }
        let Some(grid) = grids.get(place.0) else { continue };
        let here = cost.get(&place).copied().unwrap_or(f64::INFINITY);
        let from = grid.position(place.1);
        let mut next: Vec<(Place, f64, Option<Crossed>)> = Vec::with_capacity(8);
        for d in 0..4 {
            if let Some(n) = grid.neighbour(place.1, d) {
                next.push(((place.0, n), from.distance(grid.position(n)), None));
            }
            if let Some(n) = grid.diagonal(place.1, d) {
                next.push(((place.0, n), from.distance(grid.position(n)), None));
            }
        }
        for (to, c, crossed) in jumps.get(&place).into_iter().flatten().copied().chain(joins(grids, place)) {
            next.push((to, c, Some(crossed)));
        }
        for (n, step, link) in next {
            if !open_place(n) {
                continue;
            }
            let total = here + step;
            if total < cost.get(&n).copied().unwrap_or(f64::INFINITY) {
                cost.insert(n, total);
                came.insert(n, Step { place, link });
                open.push(Open(total + h(n), n));
            }
        }
    }
    None
}

/// The steps from `start` to `goal`, from what each place was reached from.
fn walk_back(start: Place, goal: Place, came: &HashMap<Place, Step>) -> Vec<Step> {
    let mut out = vec![Step { place: goal, link: None }];
    let mut at = goal;
    while at != start {
        let Some(from) = came.get(&at) else { break };
        // The crossing (if any) is crossed on the way into `at`.
        if let Some(last) = out.last_mut() {
            last.link = from.link;
        }
        out.push(Step { place: from.place, link: None });
        at = from.place;
    }
    out.reverse();
    out
}

/// The corners of the way the steps go, pulled straight between crossings.
fn pull(grids: &[NavGrid], steps: &[Step], from: DVec3, to: DVec3, open: &dyn Fn(Place) -> bool) -> Vec<Waypoint> {
    let mut area = steps.first().map_or(0, |s| s.place.0);
    let mut out = vec![Waypoint::on_ground(from, area)];
    // Each stretch on the ground of one area: its cells; a crossing ends one and starts the next.
    let mut stretch: Vec<usize> = Vec::new();
    let mut start_point = from;
    for step in steps {
        if let Some((kind, via, a, b)) = step.link {
            if let Some(grid) = grids.get(area) {
                straighten(grid, area, &stretch, start_point, a, open, &mut out);
            }
            out.push(Waypoint { position: b, link: kind, via, area: step.place.0 });
            stretch.clear();
            start_point = b;
            area = step.place.0;
        }
        stretch.push(step.place.1);
    }
    if let Some(grid) = grids.get(area) {
        straighten(grid, area, &stretch, start_point, to, open, &mut out);
    }
    out.dedup_by(|b, a| b.link.is_none() && b.area == a.area && a.position.distance_squared(b.position) < 1e-12);
    out
}

/// Adds the corners of a stretch of cells of grid `area` from `from` to `to`, leaving out every
/// corner the agent can go straight past.
fn straighten(grid: &NavGrid, area: usize, cells: &[usize], from: DVec3, to: DVec3, open: &dyn Fn(Place) -> bool, out: &mut Vec<Waypoint>) {
    if cells.is_empty() {
        return;
    }
    let open_cell = |c: usize| open((area, c));
    let point = |i: usize| if i + 1 == cells.len() { to } else { grid.position(cells[i]) };
    let mut anchor = 0usize;
    let mut anchor_point = from;
    while anchor + 1 < cells.len() {
        let mut far = cells.len() - 1;
        while far > anchor + 1 && grid.straight_by(cells[anchor], anchor_point, point(far), &open_cell) != Some(cells[far]) {
            far -= 1;
        }
        anchor_point = point(far);
        out.push(Waypoint::on_ground(anchor_point, area));
        anchor = far;
    }
    if cells.len() == 1 {
        out.push(Waypoint::on_ground(to, area));
    }
}

/// The length of a path, in world units.
pub fn length(path: &[Waypoint]) -> f64 {
    path.windows(2).map(|w| w[0].position.distance(w[1].position)).sum()
}

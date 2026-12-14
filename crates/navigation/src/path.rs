//! Finding paths on baked ground: A* over the cells (straight and diagonal steps, a diagonal only
//! where both ways round are open), across links where they are open, then pulled straight: each
//! corner is dropped while the agent can go straight past it across walkable cells.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use bayleaf_core::math::DVec3;

use crate::grid::NavGrid;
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
/// `via` which link that is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Waypoint {
    pub position: DVec3,
    pub link: Option<LinkKind>,
    pub via: Option<Link>,
}

impl Waypoint {
    /// A corner reached over the ground.
    pub fn on_ground(position: DVec3) -> Self {
        Self { position, link: None, via: None }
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
fn link_reach(grid: &NavGrid) -> f64 {
    (grid.agent.radius + grid.cell * 2.0).max(REACH)
}

/// A path from `from` to `to` on the grids (both must be on the same one), across the open
/// `links`. The first corner is where it starts, the last where it ends, each moved onto the
/// walkable ground nearest it (an agent closer to a wall than its radius starts at the edge of
/// the ground). Flat, every corner keeps the Z of `from`. `None` when there is none.
pub fn find_path(grids: &[NavGrid], from: DVec3, to: DVec3, links: &[Link]) -> Option<Vec<Waypoint>> {
    find_path_avoiding(grids, from, to, links, &[])
}

/// As [`find_path`], round the obstacles that cut paths, where they are now: it leaves out the
/// cells under them grown by the agent's radius (except where it starts and ends).
pub fn find_path_avoiding(grids: &[NavGrid], from: DVec3, to: DVec3, links: &[Link], obstacles: &[Obstacle]) -> Option<Vec<Waypoint>> {
    let (index, start) = grid_at(grids, from)?;
    let grid = grids.get(index)?;
    let goal = grid.nearest(to, REACH)?;
    let jumps = link_edges(grid, links);
    let shut = blocked(grid, obstacles);
    let open = |c: usize| c == start || c == goal || !shut.contains(&c);
    let cells = search(grid, start, goal, &jumps, &open)?;
    let start_point = grid.onto(start, from);
    let end_point = grid.onto(goal, to);
    let mut out = pull(grid, &cells, start_point, end_point, &open);
    if grid.flat {
        for w in &mut out {
            w.position.z = from.z;
        }
    }
    Some(out)
}

/// A link crossed: which, and from where to where.
type Crossed = (Link, DVec3, DVec3);

/// A step of a found way: to a cell, across a link or not.
#[derive(Clone, Copy, Debug)]
struct Step {
    cell: usize,
    link: Option<Crossed>,
}

type Jumps = HashMap<usize, Vec<(usize, f64, Link, DVec3, DVec3)>>;

/// The links as ways from cell to cell: each end's nearest cell, its cost the distance across.
fn link_edges(grid: &NavGrid, links: &[Link]) -> Jumps {
    let mut out: Jumps = HashMap::new();
    let reach = link_reach(grid);
    for link in links {
        let (Some(a), Some(b)) = (grid.nearest(link.from, reach), grid.nearest(link.to, reach)) else { continue };
        if a == b {
            continue;
        }
        let cost = link.from.distance(link.to).max(grid.cell);
        let (pa, pb) = (grid.onto(a, link.from), grid.onto(b, link.to));
        out.entry(a).or_default().push((b, cost, *link, pa, pb));
        if link.both_ways {
            out.entry(b).or_default().push((a, cost, *link, pb, pa));
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
struct Open(f64, usize);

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
fn search(grid: &NavGrid, start: usize, goal: usize, jumps: &Jumps, open_cell: &dyn Fn(usize) -> bool) -> Option<Vec<Step>> {
    let target = grid.position(goal);
    let h = |cell: usize| grid.position(cell).distance(target);
    let mut cost: HashMap<usize, f64> = HashMap::new();
    let mut came: HashMap<usize, Step> = HashMap::new();
    let mut open = BinaryHeap::new();
    cost.insert(start, 0.0);
    open.push(Open(h(start), start));
    while let Some(Open(_, cell)) = open.pop() {
        if cell == goal {
            return Some(walk_back(start, goal, &came));
        }
        let here = cost.get(&cell).copied().unwrap_or(f64::INFINITY);
        let at = grid.position(cell);
        let mut next: Vec<(usize, f64, Option<Crossed>)> = Vec::with_capacity(8);
        for d in 0..4 {
            if let Some(n) = grid.neighbour(cell, d) {
                next.push((n, at.distance(grid.position(n)), None));
            }
            if let Some(n) = grid.diagonal(cell, d) {
                next.push((n, at.distance(grid.position(n)), None));
            }
        }
        for (to, c, link, a, b) in jumps.get(&cell).into_iter().flatten() {
            next.push((*to, *c, Some((*link, *a, *b))));
        }
        for (n, step, link) in next {
            if !open_cell(n) {
                continue;
            }
            let total = here + step;
            if total < cost.get(&n).copied().unwrap_or(f64::INFINITY) {
                cost.insert(n, total);
                came.insert(n, Step { cell, link });
                open.push(Open(total + h(n), n));
            }
        }
    }
    None
}

/// The steps from `start` to `goal`, from what each cell was reached from.
fn walk_back(start: usize, goal: usize, came: &HashMap<usize, Step>) -> Vec<Step> {
    let mut out = vec![Step { cell: goal, link: None }];
    let mut at = goal;
    while at != start {
        let Some(from) = came.get(&at) else { break };
        // The link (if any) is crossed on the way into `at`.
        if let Some(last) = out.last_mut() {
            last.link = from.link;
        }
        out.push(Step { cell: from.cell, link: None });
        at = from.cell;
    }
    out.reverse();
    out
}

/// The corners of the way the steps go, pulled straight between links.
fn pull(grid: &NavGrid, steps: &[Step], from: DVec3, to: DVec3, open: &dyn Fn(usize) -> bool) -> Vec<Waypoint> {
    let mut out = vec![Waypoint::on_ground(from)];
    // Each stretch on the ground: its cells; a link ends one and starts the next.
    let mut stretch: Vec<usize> = Vec::new();
    let mut start_point = from;
    for step in steps {
        if let Some((link, a, b)) = step.link {
            straighten(grid, &stretch, start_point, a, open, &mut out);
            out.push(Waypoint { position: b, link: Some(link.kind), via: Some(link) });
            stretch.clear();
            start_point = b;
        }
        stretch.push(step.cell);
    }
    straighten(grid, &stretch, start_point, to, open, &mut out);
    out.dedup_by(|b, a| b.link.is_none() && a.position.distance_squared(b.position) < 1e-12);
    out
}

/// Adds the corners of a stretch of cells from `from` to `to`, leaving out every corner the agent
/// can go straight past.
fn straighten(grid: &NavGrid, cells: &[usize], from: DVec3, to: DVec3, open: &dyn Fn(usize) -> bool, out: &mut Vec<Waypoint>) {
    if cells.is_empty() {
        return;
    }
    let point = |i: usize| if i + 1 == cells.len() { to } else { grid.position(cells[i]) };
    let mut anchor = 0usize;
    let mut anchor_point = from;
    while anchor + 1 < cells.len() {
        let mut far = cells.len() - 1;
        while far > anchor + 1 && grid.straight_by(cells[anchor], anchor_point, point(far), open) != Some(cells[far]) {
            far -= 1;
        }
        anchor_point = point(far);
        out.push(Waypoint::on_ground(anchor_point));
        anchor = far;
    }
    if cells.len() == 1 {
        out.push(Waypoint::on_ground(to));
    }
}

/// The length of a path, in world units.
pub fn length(path: &[Waypoint]) -> f64 {
    path.windows(2).map(|w| w[0].position.distance(w[1].position)).sum()
}

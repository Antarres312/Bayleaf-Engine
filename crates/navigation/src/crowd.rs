//! Agents: each follows its path at its speed, and steps aside for the others. Avoidance looks a
//! short time ahead: for each agent near, it works out when the two would come closest at their
//! present velocities, and if they would touch before then, turns away from where the other will
//! be, the more the sooner (head on, both keep to their right). Agents that overlap are pushed
//! apart. Obstacles that move are stepped round the same way; those that cut paths also close the
//! cells under them, which paths and moves keep off, and an agent whose way ahead they close finds
//! a new one. Every move stays on the walkable cells: one that would leave them slides along the
//! edge.

use std::collections::{BTreeMap, HashSet};

use bayleaf_core::math::{DVec2, DVec3};

use crate::grid::NavGrid;
use crate::obstacle::{Obstacle, blocked};
use crate::path::{self, Link, LinkKind, Waypoint};

/// How an agent moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AgentParams {
    pub speed: f64,
    pub acceleration: f64,
    pub radius: f64,
    pub stopping_distance: f64,
    pub avoid_others: bool,
}

/// Where an agent is in going somewhere.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// Not asked to go anywhere, or stopped.
    #[default]
    Idle,
    /// On its way.
    Moving,
    /// It reached the point it was asked to go to.
    Arrived,
    /// There is no way to the point it was asked to go to.
    NoPath,
}

impl Status {
    /// Its name in commands and the script ABI's number for it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Moving => "moving",
            Self::Arrived => "arrived",
            Self::NoPath => "noPath",
        }
    }

    pub fn code(self) -> i32 {
        match self {
            Self::Idle => 0,
            Self::Moving => 1,
            Self::Arrived => 2,
            Self::NoPath => 3,
        }
    }
}

/// A leap or walk across a link.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Crossing {
    from: DVec3,
    to: DVec3,
    kind: LinkKind,
    /// The link it crosses (none when it steps from one area onto the next).
    via: Option<Link>,
    /// The grid it lands on.
    area: usize,
    /// 0 to 1 along it.
    done: f64,
    seconds: f64,
    /// A jump the agent's body makes itself (physics leaps it): the crowd does not carry it, and
    /// the crossing ends when the body comes down at the far end.
    by_body: bool,
    /// The body has been off the ground since the jump began.
    flown: bool,
}

/// How many times as long as it should take a body's own jump may last before the agent gives it
/// up and finds a new way from where the body is.
const BODY_JUMP_PATIENCE: f64 = 3.0;

/// One agent.
#[derive(Clone, Debug, PartialEq)]
pub struct Agent {
    pub params: AgentParams,
    pub position: DVec3,
    pub velocity: DVec3,
    pub status: Status,
    pub target: Option<DVec3>,
    pub path: Vec<Waypoint>,
    /// The corner it heads for.
    next: usize,
    /// The grid and cell it stands on.
    grid: Option<(usize, usize)>,
    crossing: Option<Crossing>,
    /// Seconds since it last found its way, so obstacles moving about do not make it find a new
    /// one every step.
    since_found: f64,
    /// Its body makes its own jumps (see [`Crowd::set_jumps_by_body`]).
    jumps_by_body: bool,
    /// Its body's own jump did not come down where it should: it finds a new way from where it is.
    astray: bool,
    /// Its body stands on something (as last told; see [`Crowd::set_on_ground`]).
    on_ground: bool,
}

/// How long an agent goes on before an obstacle in its way makes it find a new way again.
const REFIND_SECONDS: f64 = 0.25;

impl Agent {
    pub fn new(params: AgentParams, position: DVec3) -> Self {
        Self {
            params,
            position,
            velocity: DVec3::ZERO,
            status: Status::Idle,
            target: None,
            path: Vec::new(),
            next: 0,
            grid: None,
            crossing: None,
            since_found: 0.0,
            jumps_by_body: false,
            astray: false,
            on_ground: true,
        }
    }

    /// Whether it is crossing a link now.
    pub fn is_crossing(&self) -> bool {
        self.crossing.is_some()
    }

    /// The jump its body is making itself now, from where to where (see
    /// [`Crowd::set_jumps_by_body`]); `None` when it is not making one.
    pub fn body_jump(&self) -> Option<(DVec3, DVec3)> {
        self.crossing.filter(|c| c.by_body).map(|c| (c.from, c.to))
    }

    /// The corners left to go, from where it is.
    pub fn remaining(&self) -> Vec<DVec3> {
        std::iter::once(self.position).chain(self.path.iter().skip(self.next).map(|w| w.position)).collect()
    }

    /// Whether the way ahead crosses a link that is not among `links` (one it is crossing now
    /// does not count: it is already on its way over).
    fn crosses_missing(&self, links: &[Link]) -> bool {
        let ahead = if self.crossing.is_some() { self.next + 1 } else { self.next };
        self.path.iter().skip(ahead).any(|w| w.via.is_some_and(|link| !links.contains(&link)))
    }

    /// Whether cells `shut` close the way ahead on the ground (where open ground would let it
    /// through); the cell it stands on and the one it ends on do not count.
    fn way_shut(&self, grids: &[NavGrid], shut: &[HashSet<usize>]) -> bool {
        let Some((g, here)) = self.grid else { return false };
        let (Some(grid), Some(shut)) = (grids.get(g), shut.get(g)) else { return false };
        if shut.is_empty() || self.crossing.is_some() || self.next == 0 || self.status != Status::Moving {
            return false;
        }
        let end = self.path.last().and_then(|w| grid.nearest(w.position, grid.cell * 2.0));
        let open = |c: usize| c == here || Some(c) == end || !shut.contains(&c);
        let mut at = (here, self.position);
        for w in self.path.iter().skip(self.next) {
            if w.area != g {
                // On another area: its cells are not these.
                return false;
            }
            if w.link.is_some() {
                // Past a link the way goes on from its far end.
                let Some(c) = grid.nearest(w.position, grid.cell * 2.0 + grid.agent.radius) else { return false };
                at = (c, w.position);
                continue;
            }
            match grid.straight_by(at.0, at.1, w.position, &open) {
                Some(reached) => at = (reached, w.position),
                None => return grid.straight(at.0, at.1, w.position).is_some(),
            }
        }
        false
    }
}

/// Every agent, by the key of its object, and the obstacles in their way.
#[derive(Clone, Debug, Default)]
pub struct Crowd<K: Ord + Copy> {
    pub agents: BTreeMap<K, Agent>,
    obstacles: Vec<Obstacle>,
    /// For each grid, the cells the obstacles that cut paths close.
    shut: Vec<HashSet<usize>>,
}

/// How far ahead avoidance looks, in seconds.
const HORIZON: f64 = 1.5;

impl<K: Ord + Copy> Crowd<K> {
    pub fn new() -> Self {
        Self { agents: BTreeMap::new(), obstacles: Vec::new(), shut: Vec::new() }
    }

    /// Tells the crowd where the obstacles are now: agents step round them, and those that cut
    /// paths close the cells under them to the paths found and the moves made from now on.
    pub fn set_obstacles(&mut self, grids: &[NavGrid], obstacles: Vec<Obstacle>) {
        self.shut = grids.iter().map(|g| blocked(g, &obstacles)).collect();
        self.obstacles = obstacles;
    }

    /// The obstacles as last told.
    pub fn obstacles(&self) -> &[Obstacle] {
        &self.obstacles
    }

    /// Adds an agent, or updates how it moves and where it is when it is not on its way (nor in
    /// the middle of crossing a link).
    pub fn place(&mut self, key: K, params: AgentParams, position: DVec3) {
        let agent = self.agents.entry(key).or_insert_with(|| Agent::new(params, position));
        agent.params = params;
        if agent.status != Status::Moving && agent.crossing.is_none() {
            agent.position = position;
        }
    }

    /// Where an agent whose object something else moves (physics, following the velocity the agent
    /// wants) is now: it goes on from there. One crossing a link is carried across by the crowd and
    /// keeps its place on the crossing.
    pub fn moved_to(&mut self, key: K, position: DVec3) {
        if let Some(agent) = self.agents.get_mut(&key)
            && agent.crossing.is_none_or(|c| c.by_body)
            && position.is_finite()
        {
            agent.position = position;
        }
    }

    /// Whether the agent `key`'s body makes its own jumps (a character physics leaps): it is not
    /// carried across a jump, but asked to make it (see [`Agent::body_jump`]) and followed with
    /// [`Crowd::moved_to`]; the jump is over when the body comes down at its far end. A body that
    /// comes down elsewhere, or not in time, finds a new way from there at the next
    /// [`Crowd::reroute`].
    pub fn set_jumps_by_body(&mut self, key: K, by_body: bool) {
        if let Some(agent) = self.agents.get_mut(&key) {
            agent.jumps_by_body = by_body;
        }
    }

    /// Whether the body of agent `key`, which makes its own jumps, stands on something now: its
    /// jump is over only once it has left the ground and come down again.
    pub fn set_on_ground(&mut self, key: K, on_ground: bool) {
        if let Some(agent) = self.agents.get_mut(&key) {
            agent.on_ground = on_ground;
        }
    }

    /// Asks the agent `key` to go to `to`: finds its path now. False when it has none. An agent just
    /// off the walkable ground (closer to a wall than its radius, give or take a cell) is put on the
    /// nearest edge of it first; one farther off walks straight onto it, to the path's first corner,
    /// instead of jumping there. One crossing a link finishes the crossing and goes on from where it
    /// lands.
    pub fn move_to(&mut self, key: K, to: DVec3, grids: &[NavGrid], links: &[Link]) -> bool {
        let obstacles = &self.obstacles;
        let Some(agent) = self.agents.get_mut(&key) else { return false };
        agent.target = Some(to);
        agent.next = 1;
        agent.since_found = 0.0;
        agent.astray = false;
        let speed = agent.params.speed;
        if let Some(c) = agent.crossing {
            // Mid-leap: the new way starts where it lands.
            return match path::find_path_at(grids, c.to, to, links, obstacles, speed) {
                Some(found) => {
                    agent.path = vec![Waypoint::on_ground(c.from, c.area), Waypoint { position: c.to, link: Some(c.kind), via: c.via, area: c.area }];
                    agent.path.extend(found.into_iter().skip(1));
                    agent.status = Status::Moving;
                    true
                }
                None => {
                    agent.path.clear();
                    agent.status = Status::NoPath;
                    false
                }
            };
        }
        match path::find_path_at(grids, agent.position, to, links, obstacles, speed) {
            Some(found) => {
                agent.grid = path::grid_at(grids, agent.position);
                let grid = agent.grid.and_then(|(g, _)| grids.get(g));
                if let (Some(start), Some(grid)) = (found.first(), grid) {
                    let off = grid.plane(start.position).distance(grid.plane(agent.position));
                    if off <= snap_reach(agent.params.radius, grid) {
                        agent.position = start.position;
                    } else {
                        // Too far to be put there: it walks to the first corner.
                        agent.next = 0;
                    }
                }
                agent.path = found;
                agent.status = Status::Moving;
                true
            }
            None => {
                agent.path.clear();
                agent.status = Status::NoPath;
                agent.velocity = DVec3::ZERO;
                false
            }
        }
    }

    /// The agents on their way whose path crosses a link no longer among the open `links` (a door
    /// that shut, a link turned off or moved), or whose way ahead an obstacle now closes, find a new
    /// way from where they are, as [`Crowd::move_to`] does; one that finds none stops with
    /// [`Status::NoPath`]. Returns the agents sent again.
    pub fn reroute(&mut self, grids: &[NavGrid], links: &[Link]) -> Vec<K> {
        let shut: Vec<K> = self
            .agents
            .iter()
            .filter(|(_, a)| {
                a.status == Status::Moving && (a.astray || a.crosses_missing(links) || (a.since_found >= REFIND_SECONDS && a.way_shut(grids, &self.shut)))
            })
            .map(|(k, _)| *k)
            .collect();
        for key in &shut {
            if let Some(target) = self.agents.get(key).and_then(|a| a.target) {
                self.move_to(*key, target, grids, links);
            }
        }
        shut
    }

    /// Stops the agent where it is; one crossing a link lands first.
    pub fn stop(&mut self, key: K) {
        if let Some(agent) = self.agents.get_mut(&key) {
            agent.status = Status::Idle;
            agent.path.clear();
            agent.target = None;
            agent.velocity = DVec3::ZERO;
        }
    }

    /// Moves every agent on by `dt` seconds.
    pub fn step(&mut self, grids: &[NavGrid], dt: f64) {
        if dt <= 0.0 {
            return;
        }
        let snapshot: Vec<(K, DVec3, DVec3, f64, bool)> =
            self.agents.iter().map(|(k, a)| (*k, a.position, a.velocity, a.params.radius, a.crossing.is_none())).collect();
        // Obstacles are stepped round as agents are: those that move, and those that do not cut
        // paths (a still one that cuts is kept off by the cells it closes).
        let flat = grids.first().is_some_and(|g| g.flat);
        let obstacles: Vec<(DVec3, DVec3, f64)> = self
            .obstacles
            .iter()
            .filter(|o| !o.cuts || o.velocity.length() > 0.05)
            .map(|o| (o.centre, o.velocity, o.reach(flat)))
            .filter(|(c, v, r)| c.is_finite() && v.is_finite() && r.is_finite())
            .collect();
        let shut = &self.shut;
        for (key, agent) in &mut self.agents {
            agent.since_found += dt;
            // A crossing is finished even when the agent was stopped or sent elsewhere on the way.
            if agent.crossing.is_some() {
                cross(agent, grids, dt);
                continue;
            }
            if agent.status != Status::Moving {
                agent.velocity = DVec3::ZERO;
                continue;
            }
            let Some(grid) = agent.grid.and_then(|(g, _)| grids.get(g)) else {
                agent.status = Status::NoPath;
                continue;
            };
            let desired = desired(agent, grid);
            let others =
                snapshot.iter().filter(|(k, _, _, _, ground)| k != key && *ground).map(|(_, p, v, r, _)| (*p, *v, *r)).chain(obstacles.iter().copied());
            let steer = if agent.params.avoid_others { avoid(agent, grid, desired, others) } else { desired };
            let change = steer - agent.velocity;
            let most = agent.params.acceleration * dt;
            agent.velocity += if change.length() > most { change.normalize() * most } else { change };
            advance(agent, grids, dt, shut);
        }
    }
}

/// The velocity that heads the agent for its next corner, slowing to stop at the last; it passes
/// corners it has reached, and starts across a link when the next corner is a link's far end (it
/// has reached the link's start, the corner before).
fn desired(agent: &mut Agent, grid: &NavGrid) -> DVec3 {
    let area = agent.grid.map_or(0, |(g, _)| g);
    loop {
        let Some(corner) = agent.path.get(agent.next).copied() else {
            agent.status = Status::Arrived;
            return DVec3::ZERO;
        };
        // A link, or a step onto another area across the strip between their grounds (walked).
        let crossing = corner.link.or((corner.area != area && agent.next > 0).then_some(LinkKind::Door));
        if let Some(kind) = crossing {
            let seconds = (agent.position.distance(corner.position) / agent.params.speed).max(0.3);
            // A body that jumps itself leaps where heights count (on the ground, seen from the side).
            let by_body = kind == LinkKind::Jump && agent.jumps_by_body && grid.heights();
            let (from, to, via, area) = (agent.position, corner.position, corner.via, corner.area);
            agent.crossing = Some(Crossing { from, to, kind, via, area, done: 0.0, seconds, by_body, flown: false });
            return DVec3::ZERO;
        }
        let last = agent.next + 1 == agent.path.len();
        let flat = grid.plane(corner.position) - grid.plane(agent.position);
        let distance = flat.length();
        let close = if last {
            agent.params.stopping_distance.max(0.01)
        } else if agent.next == 0 {
            // Walking onto the ground: it steps onto the first corner itself (see `advance`).
            0.0
        } else {
            (agent.params.radius * 0.5).max(grid.cell * 0.5)
        };
        if distance <= close {
            agent.next += 1;
            if last {
                agent.status = Status::Arrived;
                return DVec3::ZERO;
            }
            continue;
        }
        let mut speed = agent.params.speed;
        if last {
            // Slows down so it stops at the point, not past it.
            speed = speed.min((2.0 * agent.params.acceleration * distance).sqrt());
        }
        return grid.along(flat / distance * speed);
    }
}

/// The velocity `want` turned away from the agents it would run into within [`HORIZON`].
fn avoid(agent: &Agent, grid: &NavGrid, want: DVec3, others: impl Iterator<Item = (DVec3, DVec3, f64)>) -> DVec3 {
    let here = grid.plane(agent.position);
    let mine = grid.plane(want);
    let speed = agent.params.speed;
    let mut push = DVec2::ZERO;
    for (position, velocity, radius) in others {
        let apart = grid.plane(position) - here;
        let reach = agent.params.radius + radius;
        let distance = apart.length();
        if distance > reach + speed * HORIZON {
            continue;
        }
        if distance < reach {
            // Overlapping: straight apart (to the right when exactly on top of each other).
            let away = if distance > 1e-9 { -apart / distance } else { DVec2::new(1.0, 0.0) };
            push += away * speed * (reach - distance) / reach.max(1e-6) * 2.0;
            continue;
        }
        let relative = mine - grid.plane(velocity);
        let rel_sq = relative.length_squared();
        if rel_sq < 1e-9 {
            continue;
        }
        let t = (apart.dot(relative) / rel_sq).clamp(0.0, HORIZON);
        let miss = apart - relative * t;
        let gap = miss.length();
        if gap >= reach {
            continue;
        }
        // Away from where the other will be; head on, to the right of the way it goes.
        let side = if gap > reach * 0.05 { -miss / gap } else { DVec2::new(relative.y, -relative.x).normalize_or_zero() };
        push += side * speed * (1.0 - gap / reach) * (1.0 - t / HORIZON);
    }
    let out = mine + push;
    let out = if out.length() > speed { out.normalize() * speed } else { out };
    grid.along(out)
}

/// How far across the plane an agent may be from where its path starts and still be put there
/// when sent: as far as the ground is worn away for an agent's radius, and a cell more for where
/// the cells fall.
fn snap_reach(radius: f64, grid: &NavGrid) -> f64 {
    radius.max(grid.agent.radius) + grid.cell
}

/// Moves the agent by its velocity, keeping it on the walkable cells (sliding along an edge).
/// Before its path's first corner it is off the ground, walking onto it: it goes straight, its
/// height following the corner's as it nears it.
fn advance(agent: &mut Agent, grids: &[NavGrid], dt: f64, shut: &[HashSet<usize>]) {
    let Some((g, tracked)) = agent.grid else { return };
    let Some(grid) = grids.get(g) else { return };
    if agent.next == 0 {
        let Some(start) = agent.path.first() else { return };
        let moved = grid.plane(agent.velocity) * dt;
        let left = grid.plane(start.position).distance(grid.plane(agent.position));
        if left <= moved.length() {
            // Within this step of the ground: onto it, and on along the path from there.
            agent.position = start.position;
            agent.next = 1;
            return;
        }
        let mut at = agent.position + grid.along(moved);
        if grid.heights() {
            // `left` is more than the step, so not 0.
            at.y += (start.position.y - agent.position.y) * moved.length() / left;
        }
        agent.position = at;
        return;
    }
    // The cell is the one under where it is: the one it was on when it is still over that column,
    // else the floor of the column under it nearest its height; off the ground, it is put back on
    // the cell it was on.
    let cell = if grid.is_over(tracked, agent.position) {
        tracked
    } else if let Some(under) = grid.cell_under(agent.position) {
        under
    } else {
        agent.position = grid.onto(tracked, agent.position);
        tracked
    };
    agent.grid = Some((g, cell));
    // It keeps off cells obstacles close, unless it stands in one (then it may walk out).
    let closed = shut.get(g).filter(|s| !s.contains(&cell));
    let open = |c: usize| closed.is_none_or(|s| !s.contains(&c));
    let moved = grid.plane(agent.velocity) * dt;
    let from = agent.position;
    let tries = [moved, DVec2::new(moved.x, 0.0), DVec2::new(0.0, moved.y)];
    for (i, step) in tries.into_iter().enumerate() {
        if step.length_squared() <= 0.0 {
            continue;
        }
        let to = from + grid.along(step);
        if let Some(reached) = grid.straight_by(cell, from, to, &open) {
            agent.position = grid.on_floor(reached, to);
            agent.grid = Some((g, reached));
            if i > 0 {
                // Sliding along an edge keeps only the part of the velocity along it.
                agent.velocity = grid.along(step / dt);
            }
            return;
        }
    }
    agent.velocity = DVec3::ZERO;
}

/// Moves the agent along the link it is crossing; a jump goes up and down in an arc.
fn cross(agent: &mut Agent, grids: &[NavGrid], dt: f64) {
    let Some(mut c) = agent.crossing else { return };
    if c.by_body {
        body_jump(agent, c, grids, dt);
        return;
    }
    c.done = (c.done + dt / c.seconds).min(1.0);
    let mut at = c.from.lerp(c.to, c.done);
    let level = agent.grid.and_then(|(g, _)| grids.get(g)).is_some_and(|g| !g.heights());
    if c.kind == LinkKind::Jump && !level {
        let rise = 0.25 * c.from.distance(c.to) + 0.5 * (c.to.y - c.from.y).abs();
        at.y += 4.0 * rise * c.done * (1.0 - c.done);
    }
    agent.velocity = (c.to - c.from) / c.seconds;
    agent.position = at;
    if c.done >= 1.0 {
        agent.crossing = None;
        agent.next += 1;
        agent.grid = grids.get(c.area).and_then(|g| g.nearest(c.to, path::link_reach(g))).map(|cell| (c.area, cell)).or_else(|| path::grid_at(grids, c.to));
        if let Some((g, cell)) = agent.grid
            && let Some(grid) = grids.get(g)
        {
            agent.position = grid.onto(cell, c.to);
        }
        agent.velocity = DVec3::ZERO;
        if agent.status != Status::Moving {
            // Stopped, or sent where there is no way, while crossing: it stays where it landed.
            agent.path.clear();
        }
    } else {
        agent.crossing = Some(c);
    }
}

/// How much higher than the higher of its ends a body's own jump goes, in world units.
const LEAP_CLEARANCE: f64 = 0.5;

/// How a body leaps from `from` to `to` falling by `gravity` (world units per second squared,
/// down): its velocity across (up left out) and its speed up, so that it rises a little higher
/// than the higher end and comes down on `to`. `None` without gravity.
pub fn leap(from: DVec3, to: DVec3, gravity: f64) -> Option<(DVec3, f64)> {
    if !(gravity.is_finite() && gravity > 0.0 && from.is_finite() && to.is_finite()) {
        return None;
    }
    let rise = to.y - from.y;
    let up = (2.0 * gravity * (rise.max(0.0) + LEAP_CLEARANCE)).sqrt();
    let seconds = (up + (up * up - 2.0 * gravity * rise).max(0.0).sqrt()) / gravity;
    let across = DVec3::new(to.x - from.x, 0.0, to.z - from.z) / seconds;
    Some((across, up))
}

/// Follows a jump the agent's body makes itself: done when the body (where [`Crowd::moved_to`]
/// last put the agent) has left the ground and come down on it again at the far end (its middle
/// may stand as high as its height above the floor); given up, to find a new way from where the
/// body is, when it comes down elsewhere or takes [`BODY_JUMP_PATIENCE`] times as long as it
/// should.
fn body_jump(agent: &mut Agent, mut c: Crossing, grids: &[NavGrid], dt: f64) {
    c.done += dt / c.seconds;
    c.flown |= !agent.on_ground;
    let grid = grids.get(c.area);
    let reach = grid.map_or(agent.params.radius, |g| agent.params.radius.max(g.cell));
    let (climb, tall) = grid.map_or((0.5, 2.0), |g| (g.agent.climb.max(g.step), g.agent.height));
    let p = agent.position;
    let across = if grid.is_some_and(|g| g.flat) { (p.x - c.to.x).abs() } else { DVec2::new(p.x - c.to.x, p.z - c.to.z).length() };
    let down = c.flown && agent.on_ground;
    agent.velocity = DVec3::ZERO;
    if down && across <= reach && p.y >= c.to.y - climb && p.y <= c.to.y + climb + tall {
        agent.crossing = None;
        agent.next += 1;
        agent.grid = grid.and_then(|g| g.nearest(p, path::link_reach(g))).map(|cell| (c.area, cell)).or_else(|| path::grid_at(grids, p));
        if agent.status != Status::Moving {
            agent.path.clear();
        }
    } else if down || c.done >= BODY_JUMP_PATIENCE.max(1.5 / c.seconds) {
        agent.crossing = None;
        agent.grid = path::grid_at(grids, p);
        agent.astray = agent.status == Status::Moving;
    } else {
        agent.crossing = Some(c);
    }
}

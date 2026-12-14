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
    pub fn distance(&self, flat: bool, p: DVec3) -> f64 {
        let local = self.rotation.inverse() * (p - self.centre);
        let (a, b) = if flat { (local.x, local.y) } else { (local.x, local.z) };
        let (ha, hb) = self.footprint(flat);
        if self.round { (DVec2::new(a, b).length() - ha).max(0.0) } else { DVec2::new((a.abs() - ha).max(0.0), (b.abs() - hb).max(0.0)).length() }
    }

    /// Half its size across the plane.
    fn footprint(&self, flat: bool) -> (f64, f64) {
        if self.round {
            (self.half.x, self.half.x)
        } else if flat {
            (self.half.x, self.half.y)
        } else {
            (self.half.x, self.half.z)
        }
    }

    /// The radius of a circle round it on the plane.
    pub fn reach(&self, flat: bool) -> f64 {
        let (ha, hb) = self.footprint(flat);
        if self.round { ha } else { ha.hypot(hb) }
    }

    /// Whether it is in the way of an agent standing on a floor at height `floor` (flat, always).
    fn in_the_way(&self, grid: &NavGrid, floor: f64) -> bool {
        grid.flat || (self.centre.y - self.half.y <= floor + grid.agent.height && self.centre.y + self.half.y >= floor - grid.agent.climb)
    }

    fn sound(&self) -> bool {
        self.centre.is_finite() && self.half.is_finite() && self.rotation.is_finite() && self.rotation.is_normalized() && self.half.max_element() <= 1.0e5
    }
}

/// The cells of `grid` that the obstacles cutting paths stand on, grown by the agent's radius.
pub fn blocked(grid: &NavGrid, obstacles: &[Obstacle]) -> HashSet<usize> {
    let mut out = HashSet::new();
    for o in obstacles.iter().filter(|o| o.cuts && o.sound()) {
        let grow = grid.agent.radius;
        let reach = o.reach(grid.flat) + grow + grid.cell;
        let centre = grid.plane(o.centre);
        let (a0, b0) = grid.coords_at(centre - DVec2::splat(reach));
        let (a1, b1) = grid.coords_at(centre + DVec2::splat(reach));
        for b in b0.max(0)..=b1.min(i64::from(grid.depth) - 1) {
            for a in a0.max(0)..=a1.min(i64::from(grid.width) - 1) {
                let Some(column) = grid.column(a, b) else { continue };
                for cell in grid.column_cells(column) {
                    if o.in_the_way(grid, grid.floor(cell)) && o.distance(grid.flat, grid.position(cell)) < grow {
                        out.insert(cell);
                    }
                }
            }
        }
    }
    out
}

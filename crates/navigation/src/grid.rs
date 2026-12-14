//! The baked walkable ground: a grid of columns over the area's plane, each with the walkable cells
//! stacked in it (floors above floors), each cell joined to the cells beside it that an agent can
//! step to. Kept in a small binary file (`.bnav`).

use bayleaf_core::math::{DVec2, DVec3};

/// No cell beside this one that way.
pub const NONE: u8 = u8::MAX;

/// The four ways to a cell beside: along the plane's first axis down, its second up, the first up,
/// the second down.
pub const DIRECTIONS: [(i64, i64); 4] = [(-1, 0), (0, 1), (1, 0), (0, -1)];

/// Most columns a grid has (4096 × 4096).
pub const MAX_COLUMNS: u64 = 1 << 24;
/// Most walkable cells a grid has.
pub const MAX_CELLS: usize = 1 << 25;
/// Grid coordinates of points far off the grid are kept within this, so stepping from them cannot
/// overflow.
const FAR: f64 = (1u64 << 40) as f64;

/// One walkable place: a column's floor at a height, with the cells beside it an agent can step to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    /// The column it is in.
    pub column: u32,
    /// Its height above the grid's origin, in steps of [`NavGrid::step`].
    pub y: u16,
    /// For each of [`DIRECTIONS`], which cell of the column that way it joins (its place in that
    /// column), or [`NONE`].
    pub links: [u8; 4],
}

/// The agent a grid was baked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AgentShape {
    pub radius: f64,
    pub height: f64,
    pub climb: f64,
}

/// Walkable ground baked for one area.
#[derive(Clone, Debug, PartialEq)]
pub struct NavGrid {
    /// The XY plane (2D) instead of the ground (XZ, heights along Y).
    pub flat: bool,
    /// Flat and seen from the side (a platformer): one row of columns along X, each with the
    /// floors stacked in it at heights along Y, as on the ground; agents walk along the tops of
    /// things and leap between them by the grid's `jumps`.
    pub side: bool,
    /// The corner of the grid with the smallest coordinates, in world space. Flat, its Z is the
    /// plane's.
    pub origin: DVec3,
    /// The width of a cell, in world units.
    pub cell: f64,
    /// The height of a step of [`Cell::y`], in world units.
    pub step: f64,
    /// Columns along the plane's first axis (X) and second (Z, or Y flat).
    pub width: u32,
    pub depth: u32,
    /// Where each column's cells start in `cells`, and one more entry for the end.
    pub starts: Vec<u32>,
    pub cells: Vec<Cell>,
    pub agent: AgentShape,
    /// How far the grid is turned about the up axis (Y on the ground, Z flat), in radians, about
    /// the world's origin: the grid's rows and columns run along its own turned axes.
    pub turn: f64,
    /// Leaps baked between cells, from the first to the second: jumps up to ledges and falls from
    /// them (seen from the side).
    pub jumps: Vec<(u32, u32)>,
    /// The running speed each of `jumps` needs (world units per second across), in the same
    /// order; 0 for one any agent makes. Empty when the grid was baked before speeds were kept.
    pub jump_speeds: Vec<f32>,
}

/// `p` turned about the up axis (Y on the ground, Z flat) by `angle` radians, about the world's
/// origin.
pub fn turned(flat: bool, angle: f64, p: DVec3) -> DVec3 {
    if angle == 0.0 {
        return p;
    }
    let (s, c) = angle.sin_cos();
    if flat { DVec3::new(c * p.x - s * p.y, s * p.x + c * p.y, p.z) } else { DVec3::new(c * p.x + s * p.z, p.y, c * p.z - s * p.x) }
}

impl NavGrid {
    /// A grid of no cells over `width` × `depth` columns.
    pub fn empty(flat: bool, origin: DVec3, cell: f64, step: f64, width: u32, depth: u32, agent: AgentShape) -> Self {
        let columns = width as usize * depth as usize;
        Self {
            flat,
            side: false,
            origin,
            cell,
            step,
            width,
            depth,
            starts: vec![0; columns + 1],
            cells: Vec::new(),
            agent,
            turn: 0.0,
            jumps: Vec::new(),
            jump_speeds: Vec::new(),
        }
    }

    /// Whether its floors are at heights (on the ground, and seen from the side).
    pub fn heights(&self) -> bool {
        !self.flat || self.side
    }

    /// A world point (or direction) in the grid's own frame: turned back by [`NavGrid::turn`].
    pub fn frame(&self, p: DVec3) -> DVec3 {
        turned(self.flat, -self.turn, p)
    }

    /// A point (or direction) of the grid's own frame in world space.
    pub fn unframe(&self, p: DVec3) -> DVec3 {
        turned(self.flat, self.turn, p)
    }

    /// The point `p` on the grid's plane: its first and second coordinates there, along the grid's
    /// own axes.
    pub fn plane(&self, p: DVec3) -> DVec2 {
        if self.side {
            return DVec2::new(p.x, 0.0);
        }
        let p = self.frame(p);
        if self.flat { DVec2::new(p.x, p.y) } else { DVec2::new(p.x, p.z) }
    }

    /// The height of `p` above the plane (Y on the ground and seen from the side; 0 flat).
    pub fn height_of(&self, p: DVec3) -> f64 {
        if self.heights() { p.y } else { 0.0 }
    }

    /// The world point at plane coordinates `q` and height `h`.
    pub fn world(&self, q: DVec2, h: f64) -> DVec3 {
        if self.side {
            return DVec3::new(q.x, h, self.origin.z);
        }
        self.unframe(if self.flat { DVec3::new(q.x, q.y, self.origin.z) } else { DVec3::new(q.x, h, q.y) })
    }

    /// A direction or velocity across the plane `q`, in world space.
    pub fn along(&self, q: DVec2) -> DVec3 {
        if self.side {
            return DVec3::new(q.x, 0.0, 0.0);
        }
        self.unframe(if self.flat { DVec3::new(q.x, q.y, 0.0) } else { DVec3::new(q.x, 0.0, q.y) })
    }

    /// `p` moved across the plane to the plane point `q`, keeping its height (flat, its Z).
    fn at_plane(&self, p: DVec3, q: DVec2) -> DVec3 {
        if self.side {
            return DVec3::new(q.x, p.y, p.z);
        }
        let f = self.frame(p);
        self.unframe(if self.flat { DVec3::new(q.x, q.y, f.z) } else { DVec3::new(q.x, f.y, q.y) })
    }

    fn origin_plane(&self) -> DVec2 {
        self.plane(self.origin)
    }

    /// The column at grid coordinates `(a, b)`, if it is on the grid.
    pub fn column(&self, a: i64, b: i64) -> Option<u32> {
        (a >= 0 && b >= 0 && a < i64::from(self.width) && b < i64::from(self.depth)).then(|| (b * i64::from(self.width) + a) as u32)
    }

    /// The grid coordinates of a column.
    pub fn coords(&self, column: u32) -> (i64, i64) {
        let w = i64::from(self.width.max(1));
        (i64::from(column) % w, i64::from(column) / w)
    }

    /// The grid coordinates of the column a plane point is over (perhaps off the grid).
    pub fn coords_at(&self, q: DVec2) -> (i64, i64) {
        let local = (q - self.origin_plane()) / self.cell;
        (local.x.floor().clamp(-FAR, FAR) as i64, local.y.floor().clamp(-FAR, FAR) as i64)
    }

    /// The cells of a column, as a range of indices into `cells`.
    pub fn column_cells(&self, column: u32) -> std::ops::Range<usize> {
        let at = column as usize;
        match (self.starts.get(at), self.starts.get(at + 1)) {
            (Some(start), Some(end)) => *start as usize..*end as usize,
            _ => 0..0,
        }
    }

    /// The cell beside `cell` the way `direction` goes, if an agent can step to it.
    pub fn neighbour(&self, cell: usize, direction: usize) -> Option<usize> {
        let c = self.cells.get(cell)?;
        let layer = *c.links.get(direction)?;
        if layer == NONE {
            return None;
        }
        let (a, b) = self.coords(c.column);
        let (da, db) = DIRECTIONS[direction % 4];
        let column = self.column(a + da, b + db)?;
        let range = self.column_cells(column);
        let at = range.start + usize::from(layer);
        (at < range.end).then_some(at)
    }

    /// The cell diagonally beside `cell`, between `first` and the direction after it, when both
    /// ways round reach it (so a path does not cut a corner).
    pub fn diagonal(&self, cell: usize, first: usize) -> Option<usize> {
        let second = (first + 1) % 4;
        let one = self.neighbour(self.neighbour(cell, first)?, second)?;
        let other = self.neighbour(self.neighbour(cell, second)?, first)?;
        (one == other).then_some(one)
    }

    /// The middle of a cell's floor, in world space.
    pub fn position(&self, cell: usize) -> DVec3 {
        let Some(c) = self.cells.get(cell) else { return self.origin };
        let (a, b) = self.coords(c.column);
        let q = self.origin_plane() + DVec2::new(a as f64 + 0.5, b as f64 + 0.5) * self.cell;
        self.world(q, self.floor(cell))
    }

    /// The height of a cell's floor in world units (0 flat, not seen from the side).
    pub fn floor(&self, cell: usize) -> f64 {
        if !self.heights() { 0.0 } else { self.origin.y + self.cells.get(cell).map_or(0.0, |c| f64::from(c.y) * self.step) }
    }

    /// The point `p` moved onto the floor of `cell`, keeping where it is across the plane (flat, `p`
    /// itself: it keeps its own Z).
    pub fn on_floor(&self, cell: usize, p: DVec3) -> DVec3 {
        if self.heights() { DVec3::new(p.x, self.floor(cell), p.z) } else { p }
    }

    /// Whether `p` is over the column of `cell`.
    pub fn is_over(&self, cell: usize, p: DVec3) -> bool {
        self.cells.get(cell).is_some_and(|c| {
            let (a, b) = self.coords_at(self.plane(p));
            self.column(a, b) == Some(c.column)
        })
    }

    /// The point of `cell`'s floor nearest `p`: `p` on the floor when it is over the cell, else the
    /// nearest point just inside the cell's edge (flat, keeping `p`'s Z).
    pub fn onto(&self, cell: usize, p: DVec3) -> DVec3 {
        let Some(c) = self.cells.get(cell) else { return p };
        let (a, b) = self.coords(c.column);
        let lo = self.origin_plane() + DVec2::new(a as f64, b as f64) * self.cell;
        let inset = self.cell * 0.01;
        let q = self.plane(p).max(lo + DVec2::splat(inset)).min(lo + DVec2::splat(self.cell - inset));
        self.on_floor(cell, self.at_plane(p, q))
    }

    /// Whether the plane point `q` is over the grid.
    pub fn covers(&self, q: DVec2) -> bool {
        let (a, b) = self.coords_at(q);
        self.column(a, b).is_some()
    }

    /// The cell of the column under `p` whose floor is nearest its height, if that column has any.
    pub fn cell_under(&self, p: DVec3) -> Option<usize> {
        let (a, b) = self.coords_at(self.plane(p));
        let column = self.column(a, b)?;
        let h = self.height_of(p);
        self.column_cells(column).min_by(|x, y| (self.floor(*x) - h).abs().total_cmp(&(self.floor(*y) - h).abs()))
    }

    /// The walkable cell nearest `p` within `reach` world units across the plane, its floor's height
    /// difference counted as distance too.
    pub fn nearest(&self, p: DVec3, reach: f64) -> Option<usize> {
        let q = self.plane(p);
        let h = self.height_of(p);
        let (a, b) = self.coords_at(q);
        let rings = (reach / self.cell).ceil().clamp(0.0, 512.0) as i64;
        let mut best: Option<(f64, usize)> = None;
        for ring in 0..=rings {
            // A ring further out than the best found so far cannot hold a nearer cell.
            if let Some((d, _)) = best
                && ((ring - 1).max(0) as f64 * self.cell).powi(2) > d
            {
                break;
            }
            for (ca, cb) in ring_columns(a, b, ring) {
                let Some(column) = self.column(ca, cb) else { continue };
                for cell in self.column_cells(column) {
                    let at = self.position(cell);
                    let d = (self.plane(at) - q).length_squared() + (self.floor(cell) - h).powi(2);
                    if d <= reach * reach + self.cell * self.cell && best.is_none_or(|(b, _)| d < b) {
                        best = Some((d, cell));
                    }
                }
            }
        }
        best.map(|(_, cell)| cell)
    }

    /// Whether an agent at `from` (on cell `start`) can go straight to the plane point of `to`
    /// across the grid's cells, and the cell it ends on.
    pub fn straight(&self, start: usize, from: DVec3, to: DVec3) -> Option<usize> {
        self.straight_by(start, from, to, &|_| true)
    }

    /// As [`NavGrid::straight`], crossing only cells `open` lets through (the start always).
    pub fn straight_by(&self, start: usize, from: DVec3, to: DVec3, open: &dyn Fn(usize) -> bool) -> Option<usize> {
        let (q0, q1) = (self.plane(from), self.plane(to));
        let (a0, b0) = self.coords_at(q0);
        let (a1, b1) = self.coords_at(q1);
        let (mut a, mut b) = (a0, b0);
        let mut cell = start;
        let d = q1 - q0;
        let origin = self.origin_plane();
        // Steps through each column the line crosses (both, where it crosses a corner exactly).
        let step_a = d.x.signum() as i64;
        let step_b = d.y.signum() as i64;
        let next = |at: i64, step: i64, o: f64| o + (at + i64::from(step > 0)) as f64 * self.cell;
        let mut t_a = if step_a != 0 { (next(a, step_a, origin.x) - q0.x) / d.x } else { f64::INFINITY };
        let mut t_b = if step_b != 0 { (next(b, step_b, origin.y) - q0.y) / d.y } else { f64::INFINITY };
        let dt_a = if step_a != 0 { self.cell / d.x.abs() } else { f64::INFINITY };
        let dt_b = if step_b != 0 { self.cell / d.y.abs() } else { f64::INFINITY };
        let dir = |da: i64, db: i64| DIRECTIONS.iter().position(|d| *d == (da, db)).unwrap_or(0);
        let mut guard = (a1 - a0).abs() + (b1 - b0).abs() + 2;
        while (a, b) != (a1, b1) && guard > 0 {
            guard -= 1;
            if (t_a - t_b).abs() < 1e-12 {
                // Through a corner: both ways round must be open, to the same cell.
                cell = self.diagonal(cell, diagonal_first(step_a, step_b))?;
                a += step_a;
                b += step_b;
                t_a += dt_a;
                t_b += dt_b;
            } else if t_a < t_b {
                cell = self.neighbour(cell, dir(step_a, 0))?;
                a += step_a;
                t_a += dt_a;
            } else {
                cell = self.neighbour(cell, dir(0, step_b))?;
                b += step_b;
                t_b += dt_b;
            }
            if !open(cell) {
                return None;
            }
        }
        ((a, b) == (a1, b1)).then_some(cell)
    }
}

/// The first of the two directions whose diagonal goes `(sa, sb)`.
fn diagonal_first(sa: i64, sb: i64) -> usize {
    match (sa, sb) {
        (-1, 1) => 0,
        (1, 1) => 1,
        (1, -1) => 2,
        _ => 3,
    }
}

/// The columns at chessboard distance `ring` from `(a, b)`.
fn ring_columns(a: i64, b: i64, ring: i64) -> Vec<(i64, i64)> {
    if ring == 0 {
        return vec![(a, b)];
    }
    let mut out = Vec::with_capacity((ring * 8) as usize);
    for i in -ring..=ring {
        out.push((a + i, b - ring));
        out.push((a + i, b + ring));
    }
    for i in (-ring + 1)..ring {
        out.push((a - ring, b + i));
        out.push((a + ring, b + i));
    }
    out
}

/// The file's first bytes, and the version of its layout.
const MAGIC: &[u8; 4] = b"BNAV";
/// Version 2 added the turn about the up axis (after the agent); version 1 files read as not turned.
/// Version 3 keeps seen from the side as the flat word's second bit, and the baked jumps after the
/// cells (a count, then each jump's two cells); older files have neither. Version 4 follows each
/// jump's cells with the running speed it needs (a 32-bit float); older jumps need none.
const FILE_VERSION: u32 = 4;
/// What a file holds before its columns.
const HEADER: usize = 4 + 4 + 4 + 8 * 3 + 8 * 2 + 4 * 2 + 8 * 3 + 8 + 4;

impl NavGrid {
    /// The grid as a `.bnav` file's bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER + self.starts.len() * 4 + self.cells.len() * 10);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&FILE_VERSION.to_le_bytes());
        out.extend_from_slice(&(u32::from(self.flat) | (u32::from(self.side) << 1)).to_le_bytes());
        for v in [self.origin.x, self.origin.y, self.origin.z, self.cell, self.step] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&self.width.to_le_bytes());
        out.extend_from_slice(&self.depth.to_le_bytes());
        for v in [self.agent.radius, self.agent.height, self.agent.climb, self.turn] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&(self.cells.len() as u32).to_le_bytes());
        // Each column's count of cells; the starts follow from them.
        for pair in self.starts.windows(2) {
            out.extend_from_slice(&(pair[1].saturating_sub(pair[0]) as u16).to_le_bytes());
        }
        for cell in &self.cells {
            out.extend_from_slice(&cell.y.to_le_bytes());
            out.extend_from_slice(&cell.links);
        }
        out.extend_from_slice(&(self.jumps.len() as u32).to_le_bytes());
        for (i, (from, to)) in self.jumps.iter().enumerate() {
            out.extend_from_slice(&from.to_le_bytes());
            out.extend_from_slice(&to.to_le_bytes());
            out.extend_from_slice(&self.jump_speed(i).to_le_bytes());
        }
        out
    }

    /// The running speed jump `i` of `jumps` needs; 0 when it needs none.
    pub fn jump_speed(&self, i: usize) -> f32 {
        self.jump_speeds.get(i).copied().unwrap_or(0.0)
    }

    /// Reads a `.bnav` file's bytes; refuses anything that is not a whole, consistent grid.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let mut r = Reader { bytes, at: 0 };
        if r.take(4)? != MAGIC {
            return Err("not a baked navigation file".to_owned());
        }
        let version = r.u32()?;
        if !(1..=FILE_VERSION).contains(&version) {
            return Err(format!("baked navigation version {version} is not known (this engine reads {FILE_VERSION}); bake it again"));
        }
        let kind = r.u32()?;
        let (flat, side) = if version >= 3 { (kind & 1 != 0, kind & 2 != 0) } else { (kind != 0, false) };
        let origin = DVec3::new(r.f64()?, r.f64()?, r.f64()?);
        let (cell, step) = (r.f64()?, r.f64()?);
        let (width, depth) = (r.u32()?, r.u32()?);
        let agent = AgentShape { radius: r.f64()?, height: r.f64()?, climb: r.f64()? };
        let turn = if version >= 2 { r.f64()? } else { 0.0 };
        if !(turn.is_finite() && turn.abs() <= std::f64::consts::TAU) {
            return Err("the baked navigation's turn is not valid".to_owned());
        }
        let count = r.u32()? as usize;
        let fine = |v: f64| v.is_finite() && v > 0.0 && v <= 1.0e4;
        if !origin.is_finite() || !fine(cell) || !fine(step) || ![agent.radius, agent.height, agent.climb].iter().all(|v| v.is_finite() && *v >= 0.0) {
            return Err("the baked navigation's sizes are not valid".to_owned());
        }
        let columns = u64::from(width) * u64::from(depth);
        if columns > MAX_COLUMNS || count > MAX_CELLS {
            return Err("the baked navigation is larger than the engine reads".to_owned());
        }
        let body = columns * 2 + count as u64 * 6;
        let left = (bytes.len() - r.at) as u64;
        if (version < 3 && left != body) || (version >= 3 && left < body + 4) {
            return Err("the baked navigation's size does not match its grid".to_owned());
        }
        let mut grid = Self::empty(flat, origin, cell, step, width, depth, agent);
        grid.turn = turn;
        grid.side = side && flat;
        let mut total = 0u32;
        for column in 0..columns as usize {
            total = total.checked_add(u32::from(r.u16()?)).ok_or("too many cells")?;
            grid.starts[column + 1] = total;
        }
        if total as usize != count {
            return Err("the baked navigation's cells do not add up".to_owned());
        }
        grid.cells.reserve(count);
        for column in 0..columns as u32 {
            for _ in grid.column_cells(column) {
                let y = r.u16()?;
                let links = r.take(4)?;
                grid.cells.push(Cell { column, y, links: [links[0], links[1], links[2], links[3]] });
            }
        }
        if version >= 3 {
            let jumps = r.u32()? as usize;
            let each = if version >= 4 { 12 } else { 8 };
            if (bytes.len() - r.at) as u64 != jumps as u64 * each {
                return Err("the baked navigation's jumps do not match its size".to_owned());
            }
            grid.jumps.reserve(jumps);
            for _ in 0..jumps {
                let (from, to) = (r.u32()?, r.u32()?);
                if from as usize >= count || to as usize >= count {
                    return Err("the baked navigation has a jump to a cell it does not have".to_owned());
                }
                grid.jumps.push((from, to));
                if version >= 4 {
                    let speed = f32::from_le_bytes(r.u32()?.to_le_bytes());
                    if !(speed.is_finite() && speed >= 0.0) {
                        return Err("the baked navigation has a jump with a speed that is not valid".to_owned());
                    }
                    grid.jump_speeds.push(speed);
                }
            }
        }
        if r.at != bytes.len() {
            return Err("the baked navigation has bytes after its end".to_owned());
        }
        Ok(grid)
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.at.checked_add(n).filter(|end| *end <= self.bytes.len()).ok_or("the baked navigation file is cut short")?;
        let out = &self.bytes[self.at..end];
        self.at = end;
        Ok(out)
    }
    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn f64(&mut self) -> Result<f64, String> {
        let b = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(f64::from_le_bytes(a))
    }
}

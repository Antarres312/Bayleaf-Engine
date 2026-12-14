//! Where a Tile Map's cells lie on each kind of grid, in the map's own space (X right, Y up), and
//! painting with a tile set's joined groups, whose tiles are picked by their neighbours.
//!
//! - Square: cell (x, y) is the rectangle from (x w, y h) to ((x + 1) w, (y + 1) h).
//! - Isometric: diamonds as wide as w and as tall as h; cell (x, y)'s middle is at
//!   ((x - y) w / 2, (x + y + 1) h / 2), so cell (0, 0)'s lowest corner is the origin, +x goes up
//!   and right and +y up and left. Neighbours are those of the square grid.
//! - Isometric, staggered: the same diamonds in rows half a cell tall apart, odd rows half a cell
//!   to the right, so the cells of a rectangle of x and y fill a rectangle: cell (x, y)'s middle
//!   is at ((x + odd(y) / 2 + 1/2) w, (y + 1) h / 2). Neighbours lie as on the isometric grid:
//!   north is up and left, east up and right.
//! - Hexagonal, pointy top: rows of hexagons w wide and h tall, each row 3/4 h above the one
//!   below, odd rows half a cell to the right.
//! - Hexagonal, flat top: columns of hexagons, each 3/4 w right of the one before, odd columns
//!   half a cell up.
//!
//! Cells farther up the screen draw first ([`draw_rank`]), so a tall tile in front covers the ones
//! behind it.

use crate::components::{TileGrid, TileMap};
use crate::tiles::{OneWayTile, TileGroup, TileSet};

/// √3.
const ROOT_3: f32 = 1.732_050_8;

fn odd(n: i32) -> f32 {
    n.rem_euclid(2) as f32
}

/// The middle of cell (x, y) on `grid` with cells of `size`.
pub fn centre(grid: TileGrid, size: [f32; 2], x: i32, y: i32) -> [f32; 2] {
    let ([w, h], fx, fy) = (size, x as f32, y as f32);
    match grid {
        TileGrid::Square => [(fx + 0.5) * w, (fy + 0.5) * h],
        TileGrid::Isometric => [(fx - fy) * w * 0.5, (fx + fy + 1.0) * h * 0.5],
        TileGrid::IsometricStaggered => [(fx + 0.5 * odd(y) + 0.5) * w, (fy + 1.0) * h * 0.5],
        TileGrid::HexPointyTop => [(fx + 0.5 * odd(y) + 0.5) * w, (fy * 0.75 + 0.5) * h],
        TileGrid::HexFlatTop => [(fx * 0.75 + 0.5) * w, (fy + 0.5 * odd(x) + 0.5) * h],
    }
}

/// The corners of cell (x, y), counter-clockwise from the right.
pub fn outline(grid: TileGrid, size: [f32; 2], x: i32, y: i32) -> Vec<[f32; 2]> {
    let [cx, cy] = centre(grid, size, x, y);
    let [w, h] = [size[0] * 0.5, size[1] * 0.5];
    let corners: &[[f32; 2]] = match grid {
        TileGrid::Square => &[[1.0, -1.0], [1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0]],
        TileGrid::Isometric | TileGrid::IsometricStaggered => &[[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]],
        TileGrid::HexPointyTop => &[[1.0, -0.5], [1.0, 0.5], [0.0, 1.0], [-1.0, 0.5], [-1.0, -0.5], [0.0, -1.0]],
        TileGrid::HexFlatTop => &[[1.0, 0.0], [0.5, 1.0], [-0.5, 1.0], [-1.0, 0.0], [-0.5, -1.0], [0.5, -1.0]],
    };
    corners.iter().map(|[a, b]| [cx + a * w, cy + b * h]).collect()
}

/// The cell a point falls in.
pub fn cell_at(grid: TileGrid, size: [f32; 2], point: [f32; 2]) -> (i32, i32) {
    let [w, h] = size;
    let [px, py] = point;
    match grid {
        TileGrid::Square => ((px / w).floor() as i32, (py / h).floor() as i32),
        TileGrid::Isometric => ((px / w + py / h).floor() as i32, (py / h - px / w).floor() as i32),
        // The diamond a point is in is the one whose middle is nearest by |dx| / w + |dy| / h.
        TileGrid::IsometricStaggered => {
            let row = (py / h * 2.0 - 1.0).round() as i32;
            let mut best = ((0, 0), f32::INFINITY);
            for y in row - 1..=row + 1 {
                let column = (px / w - 0.5 * odd(y) - 0.5).round() as i32;
                for x in column - 1..=column + 1 {
                    let [mx, my] = centre(grid, size, x, y);
                    let d = ((px - mx) / w).abs() + ((py - my) / h).abs();
                    if d < best.1 {
                        best = ((x, y), d);
                    }
                }
            }
            best.0
        }
        // Stretched until the hexagons are regular, the nearest middle is the cell's.
        TileGrid::HexPointyTop => {
            let p = [px / w * ROOT_3, py / h * 2.0];
            let middle = |x: i32, y: i32| [(x as f32 + 0.5 * odd(y) + 0.5) * ROOT_3, (y as f32 * 0.75 + 0.5) * 2.0];
            let row = ((py / h - 0.5) / 0.75).round() as i32;
            nearest(
                p,
                middle,
                (row - 1..=row + 1).flat_map(|y| {
                    let column = (px / w - 0.5 * odd(y) - 0.5).round() as i32;
                    (column - 1..=column + 1).map(move |x| (x, y))
                }),
            )
        }
        TileGrid::HexFlatTop => {
            let p = [px / w * 2.0, py / h * ROOT_3];
            let middle = |x: i32, y: i32| [(x as f32 * 0.75 + 0.5) * 2.0, (y as f32 + 0.5 * odd(x) + 0.5) * ROOT_3];
            let column = ((px / w - 0.5) / 0.75).round() as i32;
            nearest(
                p,
                middle,
                (column - 1..=column + 1).flat_map(|x| {
                    let row = (py / h - 0.5 * odd(x) - 0.5).round() as i32;
                    (row - 1..=row + 1).map(move |y| (x, y))
                }),
            )
        }
    }
}

/// Of `cells`, the one whose `middle` is nearest `p`; the first on a tie.
fn nearest(p: [f32; 2], middle: impl Fn(i32, i32) -> [f32; 2], cells: impl Iterator<Item = (i32, i32)>) -> (i32, i32) {
    let mut best = ((0, 0), f32::INFINITY);
    for (x, y) in cells {
        let [mx, my] = middle(x, y);
        let d = (mx - p[0]).powi(2) + (my - p[1]).powi(2);
        if d < best.1 {
            best = ((x, y), d);
        }
    }
    best.0
}

/// Where cell (x, y) draws among its layer's others: lowest first. Square cells do not cover one
/// another, so all draw alike; on the other grids, cells farther up draw first.
pub fn draw_rank(grid: TileGrid, x: i32, y: i32) -> i32 {
    match grid {
        TileGrid::Square => 0,
        TileGrid::Isometric => -(x.saturating_add(y)),
        TileGrid::IsometricStaggered | TileGrid::HexPointyTop => -y,
        TileGrid::HexFlatTop => -(y.saturating_mul(2).saturating_add(x.rem_euclid(2))),
    }
}

/// A solid part of a Tile Map, in its own space.
#[derive(Clone, Debug, PartialEq)]
pub enum SolidPiece {
    /// A box from its lowest corner to its highest.
    Box([f64; 2], [f64; 2]),
    /// A cell's outline, counter-clockwise.
    Outline(Vec<[f64; 2]>),
}

/// The cells of the layers that collide whose painted tile `set` makes solid (an animated tile's
/// own, whatever frame shows): on a square grid a box for each row's run of such cells side by
/// side, on the others each cell's outline. One-way tiles are solid here from every side, as
/// rays meet them.
pub fn solid_pieces(map: &TileMap, set: &TileSet) -> Vec<SolidPiece> {
    solid_parts(map, set).into_iter().map(|(piece, _)| piece).collect()
}

/// As [`solid_pieces`], each piece with the one-way tile its cells are, if they are: a run joins
/// only cells solid alike, and a cell solid on two layers is solid from every side if either
/// layer's tile is.
pub fn solid_parts(map: &TileMap, set: &TileSet) -> Vec<(SolidPiece, Option<OneWayTile>)> {
    let mut cells: Vec<(i32, i32, Option<OneWayTile>)> = map
        .tile_layers
        .iter()
        .filter(|l| l.collides)
        .flat_map(|l| l.cells.iter())
        .filter_map(|[x, y, tile]| {
            let tile = u32::try_from(*tile).ok().filter(|t| set.is_solid(*t))?;
            Some((*y, *x, set.one_way(tile).copied()))
        })
        .collect();
    // Solid from every side first, so it is the one kept.
    cells.sort_unstable_by_key(|(y, x, one_way)| (*y, *x, one_way.is_some()));
    cells.dedup_by_key(|(y, x, _)| (*y, *x));
    let [w, h] = map.cell_size.map(f64::from);
    if map.grid != TileGrid::Square {
        return cells
            .into_iter()
            .map(|(y, x, one_way)| (SolidPiece::Outline(map.cell_outline(x, y).into_iter().map(|c| c.map(f64::from)).collect()), one_way))
            .collect();
    }
    let mut runs: Vec<(i32, i32, i32, Option<OneWayTile>)> = Vec::new();
    for (y, x, one_way) in cells {
        match runs.last_mut() {
            Some((row, _, last, kind)) if *row == y && *last + 1 == x && kind.map(|k| k.angle) == one_way.map(|k| k.angle) => *last = x,
            _ => runs.push((y, x, x, one_way)),
        }
    }
    runs.into_iter()
        .map(|(y, from, to, one_way)| (SolidPiece::Box([f64::from(from) * w, f64::from(y) * h], [f64::from(to + 1) * w, f64::from(y + 1) * h]), one_way))
        .collect()
}

/// The outline of the solid cells of the layers that collide (one-way tiles too): each cell's
/// sides but those it shares with another solid cell, joined where they run on in a line, in the
/// map's own space. Each edge goes counter-clockwise round the solid part it bounds (clockwise
/// round a hole in it), so what is solid lies on its left.
pub fn solid_outline(map: &TileMap, set: &TileSet) -> Vec<[[f64; 2]; 2]> {
    let mut cells: Vec<(i32, i32)> = map
        .tile_layers
        .iter()
        .filter(|l| l.collides)
        .flat_map(|l| l.cells.iter())
        .filter(|[_, _, tile]| u32::try_from(*tile).is_ok_and(|t| set.is_solid(t)))
        .map(|[x, y, _]| (*x, *y))
        .collect();
    cells.sort_unstable();
    cells.dedup();
    let [w, h] = map.cell_size.map(f64::from);
    if !(w > 0.0 && h > 0.0) {
        return Vec::new();
    }
    // Corners in whole 1024ths of a cell, so the corner two cells share is one point.
    type Point = (i64, i64);
    let key = |[x, y]: [f32; 2]| -> Point { ((f64::from(x) / w * 1024.0).round() as i64, (f64::from(y) / h * 1024.0).round() as i64) };
    let mut sides: Vec<(Point, Point)> = Vec::new();
    for (x, y) in cells {
        let corners: Vec<Point> = map.cell_outline(x, y).into_iter().map(key).collect();
        sides.extend((0..corners.len()).map(|i| (corners[i], corners[(i + 1) % corners.len()])));
    }
    let all: std::collections::HashSet<(Point, Point)> = sides.iter().copied().collect();
    let outer: Vec<(Point, Point)> = sides.into_iter().filter(|(a, b)| a != b && !all.contains(&(*b, *a))).collect();
    let mut starting: std::collections::HashMap<Point, Vec<usize>> = std::collections::HashMap::new();
    for (i, (a, _)) in outer.iter().enumerate() {
        starting.entry(*a).or_default().push(i);
    }
    let way = |(a, b): (Point, Point)| (b.0 - a.0, b.1 - a.1);
    let in_line = |p: (i64, i64), q: (i64, i64)| p.0 * q.1 == p.1 * q.0 && p.0 * q.0 + p.1 * q.1 > 0;
    // The side that runs on from side `i` in the same line, if there is one.
    let next = |i: usize| starting.get(&outer[i].1).and_then(|after| after.iter().copied().find(|j| in_line(way(outer[i]), way(outer[*j]))));
    let mut has_before = vec![false; outer.len()];
    for i in 0..outer.len() {
        if let Some(j) = next(i) {
            has_before[j] = true;
        }
    }
    let mut used = vec![false; outer.len()];
    let mut joined: Vec<(Point, Point)> = Vec::new();
    for i in 0..outer.len() {
        if used[i] || has_before[i] {
            continue;
        }
        used[i] = true;
        let mut last = i;
        while let Some(j) = next(last).filter(|j| !used[*j]) {
            used[j] = true;
            last = j;
        }
        joined.push((outer[i].0, outer[last].1));
    }
    // Any left over (never: a closed outline turns somewhere) stay as they are.
    joined.extend((0..outer.len()).filter(|i| !used[*i]).map(|i| outer[i]));
    let place = |(x, y): Point| [x as f64 / 1024.0 * w, y as f64 / 1024.0 * h];
    joined.into_iter().map(|(a, b)| [place(a), place(b)]).collect()
}

/// The eight cells around a cell, as (dx, dy), in the order of a joined group's pattern bits:
/// north (+y), north-east, east, south-east, south, south-west, west, north-west.
pub const AROUND: [(i32, i32); 8] = [(0, 1), (1, 1), (1, 0), (1, -1), (0, -1), (-1, -1), (-1, 0), (-1, 1)];

/// The six cells around a hexagonal cell, as (dx, dy), in the order of a hexagonal group's pattern
/// bits ([`crate::tiles::JoinKind::Hex`]), for an even row (pointy top) or column (flat top) and
/// an odd one.
const HEX_POINTY: [[(i32, i32); 6]; 2] = [[(1, 0), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1)], [(1, 0), (1, 1), (0, 1), (-1, 0), (0, -1), (1, -1)]];
const HEX_FLAT: [[(i32, i32); 6]; 2] = [[(1, 0), (0, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)], [(1, 1), (0, 1), (-1, 1), (-1, 0), (0, -1), (1, 0)]];

/// The eight cells around a staggered isometric cell, as (dx, dy), in [`AROUND`]'s order as the
/// isometric grid lies (north up and left, north-east straight up, east up and right, and so
/// round), for an even row and an odd one.
const STAGGERED: [[(i32, i32); 8]; 2] =
    [[(-1, 1), (0, 2), (0, 1), (1, 0), (0, -1), (0, -2), (-1, -1), (-1, 0)], [(0, 1), (0, 2), (1, 1), (1, 0), (1, -1), (0, -2), (0, -1), (-1, 0)]];

/// The cells around cell (x, y) on `grid`, in the order of a joined group's pattern bits: eight on
/// square and isometric grids ([`AROUND`], or as they lie on a staggered one), six on hexagonal
/// ones.
pub fn neighbours(grid: TileGrid, x: i32, y: i32) -> Vec<(i32, i32)> {
    let offsets: &[(i32, i32)] = match grid {
        TileGrid::Square | TileGrid::Isometric => &AROUND,
        TileGrid::IsometricStaggered => &STAGGERED[y.rem_euclid(2) as usize],
        TileGrid::HexPointyTop => &HEX_POINTY[y.rem_euclid(2) as usize],
        TileGrid::HexFlatTop => &HEX_FLAT[x.rem_euclid(2) as usize],
    };
    offsets.iter().map(|(dx, dy)| (x.saturating_add(*dx), y.saturating_add(*dy))).collect()
}

/// Whether joined groups paint on `grid`: on every grid, each with groups of a kind that fits it.
pub fn joins_on(grid: TileGrid) -> bool {
    matches!(grid, TileGrid::Square | TileGrid::Isometric | TileGrid::IsometricStaggered | TileGrid::HexPointyTop | TileGrid::HexFlatTop)
}

/// Whether `tile` counts as of `group` around its cells: one of its own, or of a group it joins.
fn counts_as(set: &TileSet, group: &TileGroup, tile: u32) -> bool {
    group.has(tile) || group.joins.iter().any(|name| set.group(name).is_some_and(|g| g.has(tile)))
}

/// The pattern of cell (x, y)'s neighbours on layer `layer` whose tiles count as of `group`.
fn pattern(map: &TileMap, layer: usize, set: &TileSet, group: &TileGroup, x: i32, y: i32) -> u32 {
    neighbours(map.grid, x, y).into_iter().enumerate().fold(0, |bits, (bit, (nx, ny))| match map.tile(layer, nx, ny) {
        Some(tile) if counts_as(set, group, tile) => bits | 1 << bit,
        _ => bits,
    })
}

/// Paints `cells` of layer `layer` with the tiles of `set`'s group `group` (or empties them with
/// `None`), then gives each painted cell, and each neighbour of a changed cell whose tile is of a
/// group that fits the grid, the tile of its group matching which of its neighbours count as of
/// it (a variant of that tile by the cell's place, when the pattern has some). Painting with a
/// group turns the neighbours of that group and of the groups that join it; erasing, of any group.
/// Returns how many cells changed; refused for a group whose kind does not fit the grid
/// (hexagonal groups on hexagonal grids, the others on square and isometric ones), for a layer the
/// map does not have, and for a cell out of reach or a full map (then the map is as it was).
pub fn paint_joined(map: &mut TileMap, layer: usize, set: &TileSet, group: Option<&TileGroup>, cells: &[[i32; 2]]) -> Result<usize, String> {
    if let Some(group) = group.filter(|g| !g.kind.fits(map.grid)) {
        let fits = if group.kind == crate::tiles::JoinKind::Hex { "hexagonal grids" } else { "square and isometric grids" };
        return Err(format!("the group {} paints on {fits}", group.name));
    }
    if layer >= map.tile_layers.len() {
        return Err(format!("the map has no tile layer {layer}"));
    }
    let before = map.tile_layers[layer].clone();
    let first = match group {
        Some(group) => Some(group.tiles.first().map(|[_, tile]| *tile).ok_or_else(|| format!("the group {} has no tiles", group.name))?),
        None => None,
    };
    for &[x, y] in cells {
        if !map.paint(layer, x, y, first) {
            map.tile_layers[layer] = before;
            return Err(format!("cell ({x}, {y}) is past the {} cells a map reaches either way, or the map is full", crate::components::MAX_TILE_REACH));
        }
    }
    // The painted cells and those around them, each once.
    let grid = map.grid;
    let mut touched: Vec<[i32; 2]> =
        cells.iter().flat_map(|&[x, y]| std::iter::once([x, y]).chain(neighbours(grid, x, y).into_iter().map(|(nx, ny)| [nx, ny]))).collect();
    touched.sort_unstable();
    touched.dedup();
    let mut fixed = Vec::new();
    for [x, y] in touched {
        let Some(tile) = map.tile(layer, x, y) else { continue };
        let painted = cells.contains(&[x, y]);
        let own = if painted { group } else { set.group_of(tile) };
        // Painting with a group refreshes its own tiles around and those of groups joining it;
        // erasing, any group's.
        let refreshed = |g: &TileGroup| group.is_none_or(|p| p.name == g.name || g.joins.contains(&p.name));
        let Some(own) = own.filter(|g| g.kind.fits(grid) && (painted || refreshed(g))) else { continue };
        if let Some(picked) = own.pick_at(pattern(map, layer, set, own, x, y), x, y) {
            fixed.push((x, y, picked));
        }
    }
    // Picked from the neighbours as painted, then put down together.
    for (x, y, tile) in fixed {
        map.paint(layer, x, y, Some(tile));
    }
    let after = &map.tile_layers[layer];
    let changed = before.cells.iter().filter(|[x, y, tile]| after.tile(*x, *y) != Some(*tile as u32)).count()
        + after.cells.iter().filter(|[x, y, _]| before.tile(*x, *y).is_none()).count();
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRIDS: [TileGrid; 5] = [TileGrid::Square, TileGrid::Isometric, TileGrid::IsometricStaggered, TileGrid::HexPointyTop, TileGrid::HexFlatTop];

    #[test]
    fn each_cell_s_middle_and_points_inside_its_outline_fall_in_it_on_every_grid() {
        for grid in GRIDS {
            for size in [[1.0, 1.0], [2.0, 0.75], [0.5, 1.5]] {
                for (x, y) in [(0, 0), (1, 0), (0, 1), (-3, 2), (5, -7), (-1, -1)] {
                    let middle = centre(grid, size, x, y);
                    assert_eq!(cell_at(grid, size, middle), (x, y), "{grid:?} {size:?}: the middle of ({x}, {y})");
                    // Most of the way from the middle to each corner is still inside.
                    for corner in outline(grid, size, x, y) {
                        let inside = [middle[0] + (corner[0] - middle[0]) * 0.9, middle[1] + (corner[1] - middle[1]) * 0.9];
                        assert_eq!(cell_at(grid, size, inside), (x, y), "{grid:?} {size:?}: near a corner of ({x}, {y})");
                    }
                }
            }
        }
    }

    #[test]
    fn every_point_falls_in_a_cell_whose_box_holds_it_and_outlines_go_counter_clockwise() {
        let area = |corners: &[[f32; 2]]| corners.iter().zip(corners.iter().cycle().skip(1)).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f32>() * 0.5;
        for grid in GRIDS {
            let size = [2.0, 1.0];
            assert!(area(&outline(grid, size, 3, -2)) > 0.0, "{grid:?}: counter-clockwise");
            // Points over a large box fall in cells whose middles are within half a cell of them.
            for i in 0..400 {
                let p = [(i % 20) as f32 * 0.37 - 3.0, (i / 20) as f32 * 0.29 - 2.0];
                let (x, y) = cell_at(grid, size, p);
                let m = centre(grid, size, x, y);
                assert!((m[0] - p[0]).abs() <= 1.0 + 1e-4 && (m[1] - p[1]).abs() <= 0.5 + 1e-4, "{grid:?}: {p:?} in ({x}, {y}) at {m:?}");
            }
        }
    }

    #[test]
    fn only_solid_tiles_of_layers_that_collide_are_solid_in_runs_on_square_grids_and_outlines_on_others() {
        use crate::components::TileLayer;
        let set = TileSet { solid: vec![1], ..TileSet::cut("tiles.png", 32, 16, [16, 16]).unwrap() };
        let mut map = TileMap::default();
        map.tile_layers[0].cells = vec![[0, 0, 1], [1, 0, 1], [2, 0, 0], [3, 0, 1]];
        map.tile_layers.push(TileLayer { collides: false, ..TileLayer::new("Above", vec![[5, 0, 1]]) });
        map.tile_layers.push(TileLayer::new("Again", vec![[1, 0, 1]]));
        let pieces = solid_pieces(&map, &set);
        assert_eq!(pieces, [SolidPiece::Box([0.0, 0.0], [2.0, 1.0]), SolidPiece::Box([3.0, 0.0], [4.0, 1.0])], "a cell solid on two layers counts once");
        map.grid = TileGrid::Isometric;
        let pieces = solid_pieces(&map, &set);
        assert_eq!(pieces.len(), 3, "each solid cell on its own");
        assert!(pieces.iter().all(|p| matches!(p, SolidPiece::Outline(c) if c.len() == 4)), "diamonds: {pieces:?}");
    }

    #[test]
    fn one_way_tiles_make_runs_of_their_own_and_a_cell_solid_from_every_side_on_another_layer_stays_so() {
        use crate::components::TileLayer;
        let up = OneWayTile { tile: 2, angle: 0.0 };
        let set = TileSet { solid: vec![1, 2], one_way: vec![up], ..TileSet::cut("tiles.png", 48, 16, [16, 16]).unwrap() };
        assert!(set.validate().is_ok());
        let mut map = TileMap::default();
        map.tile_layers[0].cells = vec![[0, 0, 1], [1, 0, 1], [2, 0, 2], [3, 0, 2], [5, 0, 2]];
        map.tile_layers.push(TileLayer::new("Over", vec![[5, 0, 1]]));
        let parts = solid_parts(&map, &set);
        assert_eq!(
            parts,
            [
                (SolidPiece::Box([0.0, 0.0], [2.0, 1.0]), None),
                (SolidPiece::Box([2.0, 0.0], [4.0, 1.0]), Some(up)),
                (SolidPiece::Box([5.0, 0.0], [6.0, 1.0]), None),
            ],
            "solid and one-way cells side by side are separate runs"
        );
        assert_eq!(solid_pieces(&map, &set).len(), parts.len(), "rays meet one-way tiles too");
        let not_solid = TileSet { solid: vec![1], ..set.clone() };
        assert!(not_solid.validate().is_err(), "a one-way tile is a solid one");
    }

    #[test]
    fn the_solid_outline_leaves_out_shared_sides_joins_straight_runs_and_goes_counter_clockwise() {
        let area = |edges: &[[[f64; 2]; 2]]| edges.iter().map(|[a, b]| a[0] * b[1] - b[0] * a[1]).sum::<f64>() * 0.5;
        let set = TileSet { solid: vec![1], ..TileSet::cut("tiles.png", 32, 16, [16, 16]).unwrap() };
        let mut map = TileMap { cell_size: [2.0, 1.0], ..TileMap::default() };
        // An L of three solid cells, a cell that is not solid beside it, and a lone solid cell.
        map.tile_layers[0].cells = vec![[0, 0, 1], [1, 0, 1], [2, 0, 0], [5, 0, 1], [0, 1, 1]];
        let edges = solid_outline(&map, &set);
        assert_eq!(edges.len(), 6 + 4, "the L's six sides and the lone cell's four: {edges:?}");
        assert!((area(&edges) - 4.0 * 2.0).abs() < 1e-9, "four cells of 2 by 1, counter-clockwise: {}", area(&edges));
        assert!(edges.contains(&[[0.0, 0.0], [4.0, 0.0]]), "the L's foot is one edge: {edges:?}");
        // Two hexagons side by side share one side.
        map.grid = TileGrid::HexPointyTop;
        map.tile_layers[0].cells = vec![[0, 0, 1], [1, 0, 1]];
        let edges = solid_outline(&map, &set);
        assert_eq!(edges.len(), 10, "{edges:?}");
        assert!(area(&edges) > 0.0);
    }

    #[test]
    fn a_staggered_isometric_map_fills_a_rectangle_and_its_neighbours_lie_as_on_the_isometric_grid() {
        let size = [2.0, 1.0];
        // Rows half a cell apart, odd rows half a cell right: a rectangle of cells covers a rectangle.
        let middles: Vec<[f32; 2]> = (0..6).flat_map(|y| (0..4).map(move |x| centre(TileGrid::IsometricStaggered, size, x, y))).collect();
        assert!(middles.iter().all(|[x, y]| (1.0..=8.0).contains(x) && (0.5..=3.0).contains(y)), "{middles:?}");
        let mut map = TileMap { grid: TileGrid::IsometricStaggered, cell_size: size, ..TileMap::default() };
        for (x, y) in [(0, 0), (3, 1), (-2, -3), (1, 4)] {
            let here = centre(TileGrid::IsometricStaggered, size, x, y);
            let iso = centre(TileGrid::Isometric, size, 0, 0);
            for ((nx, ny), (dx, dy)) in neighbours(TileGrid::IsometricStaggered, x, y).into_iter().zip(AROUND) {
                let there = centre(TileGrid::IsometricStaggered, size, nx, ny);
                let want = centre(TileGrid::Isometric, size, dx, dy);
                let (got, want) = ([there[0] - here[0], there[1] - here[1]], [want[0] - iso[0], want[1] - iso[1]]);
                assert!((got[0] - want[0]).abs() < 1e-5 && (got[1] - want[1]).abs() < 1e-5, "({x}, {y}) to ({nx}, {ny}): {got:?}, not {want:?}");
            }
        }
        // Joined groups paint on it, picking the tile the same neighbours pick on the isometric grid.
        let mut set = TileSet::cut("tiles.png", 8 * 16, 8 * 16, [16, 16]).unwrap();
        set.groups.push(TileGroup::laid_out("Grass", crate::tiles::JoinKind::Sides, 0, set.count()).unwrap());
        let group = set.group("Grass").unwrap().clone();
        // On the odd row, (0, 1) has (0, 2) up and left of it (north) and (0, 0) down and left (west).
        assert_eq!(paint_joined(&mut map, 0, &set, Some(&group), &[[0, 0], [0, 1], [0, 2]]), Ok(3));
        assert_eq!(map.tile(0, 0, 1), group.pick(crate::tiles::NORTH | crate::tiles::WEST));
        assert_eq!(map.tile(0, 0, 0), group.pick(crate::tiles::EAST), "(0, 1) is up and right of (0, 0)");
    }

    #[test]
    fn farther_up_cells_draw_before_nearer_ones_on_grids_whose_tiles_overlap() {
        for grid in [TileGrid::Isometric, TileGrid::IsometricStaggered, TileGrid::HexPointyTop, TileGrid::HexFlatTop] {
            for (a, b) in [((0, 0), (1, 1)), ((2, 0), (2, 1)), ((0, 0), (1, 0)), ((-2, 3), (4, 3))] {
                let (ya, yb) = (centre(grid, [1.0, 1.0], a.0, a.1)[1], centre(grid, [1.0, 1.0], b.0, b.1)[1]);
                let (ra, rb) = (draw_rank(grid, a.0, a.1), draw_rank(grid, b.0, b.1));
                if ya > yb + 1e-4 {
                    assert!(ra < rb, "{grid:?}: {a:?} is higher, so it draws first");
                } else if yb > ya + 1e-4 {
                    assert!(rb < ra, "{grid:?}: {b:?} is higher, so it draws first");
                }
            }
        }
    }
}

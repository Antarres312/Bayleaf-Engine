//! Hiding shapes behind others (occlusion culling), on the CPU, so it works the same on every
//! device, in the web player and in tests. Each frame the largest solid shapes in view that are
//! closed and convex (boxes, wedges, a model's walls) cover a small picture of [`COLUMNS`] by
//! [`ROWS`] cells: a cell keeps how far away the nearest of them is at most, over the whole cell. A
//! shape is then hidden when every cell its box covers on screen has a shape in front that is
//! nearer than the nearest corner of its box.
//!
//! A cell is only covered where an occluder covers all of it, and its depth is the farthest of the
//! occluder's surface over the cell (for a convex shape in front of the camera, at one of the cell's
//! corners), so a shape is hidden only where every ray through every cell it covers meets an
//! occluder first: nothing that shows is ever hidden. Shapes hidden this way still cast shadows.

use std::collections::HashMap;
use std::sync::Arc;

use bayleaf_core::math::{Mat4, Vec2, Vec3, Vec4};
use bayleaf_scene::components::Shape;

use crate::extract::{DrawItem, Frame};

/// Cells across the picture of what covers the view.
pub const COLUMNS: usize = 128;
/// Cells down it.
pub const ROWS: usize = 72;
/// Most shapes that cover a frame: the largest on screen.
pub const MAX_OCCLUDERS: usize = 32;
/// Most faces a convex shape may have to cover others: rounder shapes cost more than they hide.
const MAX_PLANES: usize = 48;
/// Most vertices of a model checked for whether it is closed and convex.
const MAX_HULL_VERTICES: usize = 4096;
/// Cells an occluder must cover on screen (by its box) to be worth drawing into the picture.
const MIN_CELLS: usize = 6;

/// A closed convex mesh as the planes around it, in its own space: a point `p` is inside where
/// `n.dot(p) <= d` for every plane `(n, d)`.
#[derive(Debug)]
struct Hull {
    planes: Vec<(Vec3, f32)>,
}

/// Which mesh a hull is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum HullKey {
    Shape(Shape),
    /// A model's id and version.
    Model(u64, u64),
}

/// Kept between frames: which meshes are closed and convex, worked out once each.
#[derive(Default)]
pub struct Occlusion {
    hulls: HashMap<HullKey, Option<Arc<Hull>>>,
}

/// What the frame's occluders cover: for each cell, the farthest their nearest surface is over it
/// (view depth, world units in front of the eye), infinite where none covers all of it.
pub struct Cover {
    depth: Vec<f32>,
    view: Mat4,
    view_proj: Mat4,
    /// Shapes drawn into it.
    pub occluders: usize,
}

impl Occlusion {
    pub fn new() -> Self {
        Self::default()
    }

    /// What `frame`'s largest closed, convex, solid shapes cover of its view.
    pub fn cover(&mut self, frame: &Frame) -> Cover {
        let view = frame.camera.view;
        let view_proj = frame.camera.view_proj();
        let mut cover = Cover { depth: vec![f32::INFINITY; COLUMNS * ROWS], view, view_proj, occluders: 0 };
        let inverse = view_proj.inverse();
        if !inverse.is_finite() {
            return cover;
        }
        // The largest occluders on screen, with their hulls and the cells their boxes cover.
        let mut candidates: Vec<(usize, Arc<Hull>, &DrawItem, Cells)> = Vec::new();
        for item in frame.items.iter().filter(|i| can_occlude(i)) {
            let Some(cells) = box_cells(item, view_proj, true) else { continue };
            let area = cells.area();
            if area < MIN_CELLS {
                continue;
            }
            let Some(hull) = self.hull(item) else { continue };
            candidates.push((area, hull, item, cells));
        }
        candidates.sort_by_key(|(area, ..)| std::cmp::Reverse(*area));
        candidates.truncate(MAX_OCCLUDERS);
        if candidates.is_empty() {
            return cover;
        }
        // The camera's ray through each corner of each cell: from the near plane to the far one.
        let rays: Vec<(Vec3, Vec3)> = (0..=ROWS)
            .flat_map(|row| (0..=COLUMNS).map(move |column| (column, row)))
            .map(|(column, row)| {
                let (x, y) = corner_ndc(column, row);
                let near = inverse.project_point3(Vec3::new(x, y, 0.0));
                let far = inverse.project_point3(Vec3::new(x, y, 1.0));
                (near, far - near)
            })
            .collect();
        for (_, hull, item, cells) in &candidates {
            let to_local = item.model.inverse();
            if !to_local.is_finite() {
                continue;
            }
            // How far each corner's ray goes before it meets the hull's near side, as view depth.
            let width = cells.columns.1 - cells.columns.0 + 2;
            let mut corners = Vec::with_capacity(width * (cells.rows.1 - cells.rows.0 + 2));
            for row in cells.rows.0..=cells.rows.1 + 1 {
                for column in cells.columns.0..=cells.columns.1 + 1 {
                    let (origin, along) = rays[row * (COLUMNS + 1) + column];
                    let local = (to_local.transform_point3(origin), to_local.transform_vector3(along));
                    corners.push(hull.enters(local.0, local.1).map(|t| -view.transform_point3(origin + along * t).z));
                }
            }
            for row in cells.rows.0..=cells.rows.1 {
                for column in cells.columns.0..=cells.columns.1 {
                    let at = |c: usize, r: usize| corners[(r - cells.rows.0) * width + (c - cells.columns.0)];
                    let four = [at(column, row), at(column + 1, row), at(column, row + 1), at(column + 1, row + 1)];
                    let Some(farthest) = four.iter().try_fold(f32::NEG_INFINITY, |most, d| d.map(|d| most.max(d))) else { continue };
                    let cell = &mut cover.depth[row * COLUMNS + column];
                    *cell = cell.min(farthest);
                }
            }
            cover.occluders += 1;
        }
        cover
    }

    /// `item`'s mesh as a hull, when it is closed and convex.
    fn hull(&mut self, item: &DrawItem) -> Option<Arc<Hull>> {
        let key = match &item.mesh {
            Some(mesh) => HullKey::Model(mesh.id, mesh.version),
            None => HullKey::Shape(item.shape),
        };
        self.hulls
            .entry(key)
            .or_insert_with(|| match &item.mesh {
                Some(mesh) => Hull::of(&mesh.positions, &mesh.indices).map(Arc::new),
                None => {
                    let built = crate::mesh::build(item.shape);
                    let positions: Vec<[f32; 3]> = built.vertices.iter().map(|v| v.position).collect();
                    Hull::of(&positions, &built.indices).map(Arc::new)
                }
            })
            .clone()
    }
}

impl Cover {
    /// Whether every cell `item`'s box covers on screen is covered by an occluder nearer than the
    /// nearest corner of the box: then nothing of it shows. Shapes whose look reaches past their
    /// box (an outline, the wind's sway) and shapes partly behind the eye are never hidden.
    pub fn hides(&self, item: &DrawItem) -> bool {
        if self.occluders == 0 || !can_be_hidden(item) {
            return false;
        }
        let Some(cells) = box_cells(item, self.view_proj, false) else { return false };
        let nearest = box_corners(item).map(|c| -self.view.transform_point3(c).z).into_iter().fold(f32::INFINITY, f32::min);
        if !nearest.is_finite() || nearest <= 0.0 {
            return false;
        }
        // A little nearer, so a shape touching an occluder's face is not hidden by rounding.
        let limit = nearest * (1.0 - 1e-4) - 1e-4;
        (cells.rows.0..=cells.rows.1).all(|row| (cells.columns.0..=cells.columns.1).all(|column| self.depth[row * COLUMNS + column] < limit))
    }

    /// How many cells are covered: for tests and the profiler's curious.
    pub fn covered_cells(&self) -> usize {
        self.depth.iter().filter(|d| d.is_finite()).count()
    }
}

/// Whether `item` can hide others: a solid 3D shape drawn with the built-in surface (a material
/// graph may leave holes), whole, still in shape and not fading.
fn can_occlude(item: &DrawItem) -> bool {
    item.sprite.is_none()
        && item.text.is_none()
        && item.material.is_none()
        && item.skin.is_none()
        && item.part.is_none()
        && !item.additive
        && !item.is_transparent()
        && !matches!(item.look.alpha, Some(bayleaf_assets::AlphaMode::Mask(_)))
        && item.fade.is_none()
        && item.look.wind == 0.0
}

/// Whether `item` may be hidden: a 3D shape that draws inside its box.
fn can_be_hidden(item: &DrawItem) -> bool {
    item.sprite.is_none() && item.text.is_none() && item.look.wind == 0.0 && item.material.as_ref().is_none_or(|m| m.outline.is_none())
}

/// The eight corners of `item`'s box, in the frame's space.
fn box_corners(item: &DrawItem) -> [Vec3; 8] {
    let (lo, hi) = item.local_bounds();
    std::array::from_fn(|i| {
        let local = Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z });
        item.model.transform_point3(local)
    })
}

/// A span of cells: first and last column, first and last row.
#[derive(Clone, Copy, Debug)]
struct Cells {
    columns: (usize, usize),
    rows: (usize, usize),
}

impl Cells {
    fn area(&self) -> usize {
        (self.columns.1 - self.columns.0 + 1) * (self.rows.1 - self.rows.0 + 1)
    }
}

/// The cells `item`'s box covers on screen. `None` when a corner of it is behind the eye (or, for
/// an occluder, `inside`, nearer than the near plane), or the box is off screen.
fn box_cells(item: &DrawItem, view_proj: Mat4, inside: bool) -> Option<Cells> {
    let (mut lo, mut hi) = (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY));
    for corner in box_corners(item) {
        let clip: Vec4 = view_proj * corner.extend(1.0);
        if !clip.is_finite() || clip.w <= 1e-6 || (inside && clip.z < 0.0) {
            return None;
        }
        let ndc = clip.truncate().truncate() / clip.w;
        lo = lo.min(ndc);
        hi = hi.max(ndc);
    }
    if hi.x < -1.0 || hi.y < -1.0 || lo.x > 1.0 || lo.y > 1.0 {
        return None;
    }
    let column = |x: f32| ((x + 1.0) * 0.5 * COLUMNS as f32).clamp(0.0, COLUMNS as f32);
    let row = |y: f32| ((y + 1.0) * 0.5 * ROWS as f32).clamp(0.0, ROWS as f32);
    let span = |from: f32, to: f32, count: usize| {
        let first = (from.floor() as usize).min(count - 1);
        let last = ((to.ceil() as usize).max(first + 1) - 1).min(count - 1);
        (first, last)
    };
    Some(Cells { columns: span(column(lo.x), column(hi.x), COLUMNS), rows: span(row(lo.y), row(hi.y), ROWS) })
}

/// Where the corner `(column, row)` of the cells is, in normalized device coordinates.
fn corner_ndc(column: usize, row: usize) -> (f32, f32) {
    (column as f32 / COLUMNS as f32 * 2.0 - 1.0, row as f32 / ROWS as f32 * 2.0 - 1.0)
}

impl Hull {
    /// The planes around a mesh of `positions` and triangles `indices`, when it is closed (every
    /// edge between two triangles) and convex (every vertex inside every triangle's plane) and has
    /// no more than [`MAX_PLANES`] faces.
    fn of(positions: &[[f32; 3]], indices: &[u32]) -> Option<Hull> {
        if positions.len() > MAX_HULL_VERTICES || indices.len() < 12 {
            return None;
        }
        let points: Vec<Vec3> = positions.iter().map(|p| Vec3::from(*p)).collect();
        if !points.iter().all(|p| p.is_finite()) {
            return None;
        }
        let (lo, hi) = points.iter().fold((Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        let size = (hi - lo).max_element();
        if size <= 0.0 {
            return None;
        }
        let tolerance = size * 1e-4;
        // Vertices at one place are one (a cube's faces each have their own).
        let mut welded: HashMap<[i64; 3], u32> = HashMap::new();
        let ids: Vec<u32> = points
            .iter()
            .map(|p| {
                let key = ((*p - lo) / tolerance).round().to_array().map(|v| v as i64);
                let next = welded.len() as u32;
                *welded.entry(key).or_insert(next)
            })
            .collect();
        let mut unique = vec![Vec3::ZERO; welded.len()];
        for (point, id) in points.iter().zip(&ids) {
            unique[*id as usize] = *point;
        }
        let centre = unique.iter().copied().sum::<Vec3>() / unique.len().max(1) as f32;
        let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
        let mut planes: Vec<(Vec3, f32)> = Vec::new();
        for triangle in indices.as_chunks::<3>().0 {
            let id = triangle.map(|i| ids.get(i as usize).copied());
            let [Some(a), Some(b), Some(c)] = id else { return None };
            if a == b || b == c || a == c {
                continue;
            }
            for (from, to) in [(a, b), (b, c), (c, a)] {
                *edges.entry((from.min(to), from.max(to))).or_insert(0) += 1;
            }
            let [pa, pb, pc] = [a, b, c].map(|i| unique[i as usize]);
            let Some(mut normal) = (pb - pa).cross(pc - pa).try_normalize() else { continue };
            let mut d = normal.dot(pa);
            // Facing out, whichever way the triangle winds.
            if normal.dot(centre) > d {
                normal = -normal;
                d = -d;
            }
            if !planes.iter().any(|(n, e)| n.dot(normal) > 1.0 - 1e-4 && (e - d).abs() <= tolerance) {
                planes.push((normal, d));
                if planes.len() > MAX_PLANES {
                    return None;
                }
            }
        }
        let closed = !edges.is_empty() && edges.values().all(|n| *n == 2);
        let convex = unique.iter().all(|p| planes.iter().all(|(n, d)| n.dot(*p) <= d + tolerance));
        (closed && convex && planes.len() >= 4).then_some(Hull { planes })
    }

    /// Where along the ray from `origin` along `along` (0 at its start, 1 at its end) it enters the
    /// hull; `None` when it misses it, or starts inside it.
    fn enters(&self, origin: Vec3, along: Vec3) -> Option<f32> {
        let (mut enter, mut leave) = (f32::NEG_INFINITY, f32::INFINITY);
        for (n, d) in &self.planes {
            let (towards, height) = (n.dot(along), d - n.dot(origin));
            if towards.abs() < 1e-12 {
                if height < 0.0 {
                    return None;
                }
                continue;
            }
            let t = height / towards;
            if towards < 0.0 {
                enter = enter.max(t);
            } else {
                leave = leave.min(t);
            }
        }
        (enter >= 0.0 && enter <= leave && enter <= 1.0).then_some(enter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::CameraView;

    fn frame_with(scene: &bayleaf_scene::Scene) -> Frame {
        let options =
            crate::FrameOptions { show_grid: false, selected: None, time: 0.0, shadows: crate::ShadowSettings::DEFAULT, effects: crate::Effects::DEFAULT };
        crate::extract(scene, CameraView::look_at(Vec3::new(0.0, 1.0, 10.0), Vec3::new(0.0, 1.0, 0.0), 60.0, 16.0 / 9.0), options)
    }

    fn place(scene: &mut bayleaf_scene::Scene, name: &str, shape: &str, position: [f32; 3], scale: [f32; 3]) -> bayleaf_core::StableId {
        let id = scene.create_object(None, name).unwrap();
        scene.add_component(id, "mesh").unwrap();
        let model = Shape::named(shape).unwrap().model();
        scene.set_component(id, "mesh", serde_json::json!({"model": model, "color": [1, 1, 1, 1], "metallic": 0, "roughness": 1})).unwrap();
        scene.set_component(id, "transform", serde_json::json!({"position": position, "rotation": [0, 0, 0], "scale": scale})).unwrap();
        id
    }

    fn hidden(frame: &Frame, id: bayleaf_core::StableId) -> bool {
        let cover = Occlusion::new().cover(frame);
        frame.items.iter().filter(|i| i.object == id).all(|i| cover.hides(i))
    }

    #[test]
    fn a_box_wholly_behind_a_wall_is_hidden_and_one_peeking_past_its_edge_is_not() {
        let mut scene = bayleaf_scene::Scene::new();
        place(&mut scene, "Wall", "cube", [0.0, 1.0, 0.0], [8.0, 6.0, 0.5]);
        let behind = place(&mut scene, "Behind", "cube", [0.0, 1.0, -4.0], [1.0, 1.0, 1.0]);
        // Past the wall's edge, seen beside it.
        let beside = place(&mut scene, "Beside", "cube", [9.0, 1.0, -4.0], [1.0, 1.0, 1.0]);
        // In front of the wall.
        let front = place(&mut scene, "Front", "cube", [0.0, 1.0, 3.0], [1.0, 1.0, 1.0]);
        let frame = frame_with(&scene);
        assert!(hidden(&frame, behind), "the box behind the wall is hidden");
        assert!(!hidden(&frame, beside), "the box seen past the wall's edge shows");
        assert!(!hidden(&frame, front), "the box in front shows");
        let wall = frame.items.iter().find(|i| i.model.w_axis.z.abs() < 0.01).unwrap();
        assert!(!Occlusion::new().cover(&frame).hides(wall), "the wall does not hide itself");
    }

    #[test]
    fn a_tall_box_reaching_above_a_low_wall_shows_and_see_through_or_open_shapes_hide_nothing() {
        let mut scene = bayleaf_scene::Scene::new();
        place(&mut scene, "Low wall", "cube", [0.0, 0.0, 0.0], [8.0, 2.0, 0.5]);
        let tall = place(&mut scene, "Tall", "cube", [0.0, 1.0, -3.0], [1.0, 6.0, 1.0]);
        assert!(!hidden(&frame_with(&scene), tall), "the part above the wall shows, so the box is drawn");

        // A plane is open, and a see-through wall lets what is behind show.
        let mut scene = bayleaf_scene::Scene::new();
        let quad = place(&mut scene, "Sheet", "plane", [0.0, 1.0, 0.0], [8.0, 1.0, 8.0]);
        scene.set_component(quad, "transform", serde_json::json!({"position": [0, 1, 0], "rotation": [90, 0, 0], "scale": [8, 1, 8]})).unwrap();
        let behind = place(&mut scene, "Behind", "cube", [0.0, 1.0, -4.0], [1.0, 1.0, 1.0]);
        assert!(!hidden(&frame_with(&scene), behind), "an open sheet hides nothing");
        let mut scene = bayleaf_scene::Scene::new();
        let glass = place(&mut scene, "Glass", "cube", [0.0, 1.0, 0.0], [8.0, 6.0, 0.5]);
        scene.set_component(glass, "mesh", serde_json::json!({"model": "shapes/Cube.glb", "color": [1, 1, 1, 0.5], "metallic": 0, "roughness": 1})).unwrap();
        let behind = place(&mut scene, "Behind", "cube", [0.0, 1.0, -4.0], [1.0, 1.0, 1.0]);
        assert!(!hidden(&frame_with(&scene), behind), "a see-through wall hides nothing");
    }

    #[test]
    fn a_slanted_wall_hides_a_box_behind_it_and_not_one_in_front_of_its_far_side() {
        // A wall turned to the camera, and two small boxes on either side of its middle at the same
        // depth: where the wall comes nearer the camera the box is behind it, where it goes away
        // the box is in front of it, though both are inside the wall's outline on screen.
        let mut scene = bayleaf_scene::Scene::new();
        let wall = place(&mut scene, "Wall", "cube", [0.0, 1.0, 0.0], [10.0, 6.0, 0.2]);
        scene.set_component(wall, "transform", serde_json::json!({"position": [0, 1, 0], "rotation": [0, 60, 0], "scale": [10, 6, 0.2]})).unwrap();
        let boxes = [-1.2f32, 1.2].map(|x| (x, place(&mut scene, "Box", "cube", [x, 1.0, -1.0], [0.3, 0.3, 0.3])));
        let frame = frame_with(&scene);
        let wall = frame.items.iter().find(|i| i.object == wall).unwrap();
        let slope = wall.model.x_axis.z / wall.model.x_axis.x;
        for (x, id) in boxes {
            let wall_z = slope * x;
            assert!((wall_z + 1.0).abs() > 0.5, "the wall is well away from the box at x {x}");
            assert_eq!(hidden(&frame, id), wall_z > -1.0, "the box at x {x} is hidden only behind the wall (wall at z {wall_z})");
        }
    }

    #[test]
    fn in_scenes_of_many_turned_boxes_every_point_of_a_hidden_box_is_behind_another() {
        // Random walls and boxes (a fixed sequence). For each box hidden, rays from the eye to points
        // all over its box must meet another box before them: nothing that shows is left out.
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut random = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 40) as f32 / (1u64 << 24) as f32
        };
        let mut hidden_in_all = 0;
        for _ in 0..12 {
            let mut scene = bayleaf_scene::Scene::new();
            for _ in 0..24 {
                let id = place(&mut scene, "Box", "cube", [0.0; 3], [1.0; 3]);
                let position = [random() * 16.0 - 8.0, random() * 4.0 - 1.0, random() * -14.0];
                let scale = [random() * 5.0 + 0.2, random() * 4.0 + 0.2, random() * 3.0 + 0.2];
                let rotation = [random() * 40.0 - 20.0, random() * 360.0, random() * 40.0 - 20.0];
                scene.set_component(id, "transform", serde_json::json!({"position": position, "rotation": rotation, "scale": scale})).unwrap();
            }
            let frame = frame_with(&scene);
            let cover = Occlusion::new().cover(&frame);
            let eye = frame.camera.position;
            let hulls: Vec<(Mat4, Hull)> = frame
                .items
                .iter()
                .map(|i| {
                    let cube = crate::mesh::build(Shape::Cube);
                    let positions: Vec<[f32; 3]> = cube.vertices.iter().map(|v| v.position).collect();
                    (i.model.inverse(), Hull::of(&positions, &cube.indices).unwrap())
                })
                .collect();
            for (index, item) in frame.items.iter().enumerate() {
                if !cover.hides(item) {
                    continue;
                }
                hidden_in_all += 1;
                for corner in 0..27 {
                    let local = Vec3::new((corner % 3) as f32 - 1.0, (corner / 3 % 3) as f32 - 1.0, (corner / 9) as f32 - 1.0) * 0.5;
                    let point = item.model.transform_point3(local);
                    let blocked = hulls.iter().enumerate().filter(|(other, _)| *other != index).any(|(_, (to_local, hull))| {
                        hull.enters(to_local.transform_point3(eye), to_local.transform_vector3(point - eye)).is_some_and(|t| t < 0.999)
                    });
                    assert!(blocked, "a point of a hidden box at {point} is seen from the eye");
                }
            }
        }
        assert!(hidden_in_all > 10, "the scenes hide some boxes: {hidden_in_all}");
    }

    #[test]
    fn only_closed_convex_meshes_make_hulls() {
        let cube = crate::mesh::build(Shape::Cube);
        let positions: Vec<[f32; 3]> = cube.vertices.iter().map(|v| v.position).collect();
        let hull = Hull::of(&positions, &cube.indices).expect("a cube is closed and convex");
        assert_eq!(hull.planes.len(), 6, "a cube's two triangles a face make one plane each");
        // Half the triangles: open.
        assert!(Hull::of(&positions, &cube.indices[..cube.indices.len() / 2]).is_none(), "an open box is no hull");
        let plane = crate::mesh::build(Shape::Plane);
        let flat: Vec<[f32; 3]> = plane.vertices.iter().map(|v| v.position).collect();
        assert!(Hull::of(&flat, &plane.indices).is_none(), "a plane is no hull");
        // An L of two boxes joined: closed but not convex.
        let mut l_positions = positions.clone();
        l_positions.extend(positions.iter().map(|p| [p[0] + 1.0, p[1], p[2]]));
        l_positions.extend(positions.iter().map(|p| [p[0], p[1] + 1.0, p[2]]));
        let n = positions.len() as u32;
        let mut l_indices = cube.indices.clone();
        l_indices.extend(cube.indices.iter().map(|i| i + n));
        l_indices.extend(cube.indices.iter().map(|i| i + 2 * n));
        assert!(Hull::of(&l_positions, &l_indices).is_none(), "boxes stuck together are no hull");
    }
}

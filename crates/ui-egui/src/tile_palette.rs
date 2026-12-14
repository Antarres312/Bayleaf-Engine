//! Tile sets in the editor: their pictures, the palette a tile is picked from (and solid tiles are
//! marked in), the Tile Map card's brush, and where the 2D Scene view's pointer meets a map's cells.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use bayleaf_core::math::{DMat4, Vec3};
use bayleaf_engine::scene::tiles::TileSet;
use serde_json::{Value, json};

use crate::gizmo::Projector;
use crate::i18n::{tf, tl, tn};
use crate::theme::{self, ROW_HEIGHT};

/// Smallest and largest a tile shows in the palette, in points.
const MIN_TILE: f32 = 20.0;
const MAX_TILE: f32 = 48.0;
/// How tall the palette gets before it scrolls.
const PALETTE_HEIGHT: f32 = 260.0;

/// What painting does.
#[derive(Clone, Debug, Default)]
pub(crate) struct Brush {
    /// Dragging in the 2D Scene view paints the selected tile map instead of moving the view.
    pub painting: bool,
    /// The tile painted.
    pub tile: u32,
    /// Painting empties cells instead.
    pub erase: bool,
    /// The corners of the rectangle Fill paints, for painting without a mouse.
    pub from: [i32; 2],
    pub to: [i32; 2],
}

impl Brush {
    /// The tile a paint command puts down: none when erasing.
    pub(crate) fn tile_param(&self) -> Value {
        if self.erase { Value::Null } else { json!(self.tile) }
    }
}

struct Loaded {
    /// When the file and its image last changed, as read.
    stamp: (Option<SystemTime>, Option<SystemTime>),
    set: Result<Arc<TileSet>, String>,
    texture: Option<egui::TextureHandle>,
}

/// The tile sets shown so far, and the brush.
#[derive(Default)]
pub(crate) struct Tiles {
    pub brush: Brush,
    /// What the Tile Map card last did, read out by screen readers.
    pub said: String,
    sets: HashMap<PathBuf, Loaded>,
}

/// A tile set as shown: the set and its picture (none when the image does not load).
#[derive(Clone)]
pub(crate) struct Shown {
    pub set: Arc<TileSet>,
    pub texture: Option<egui::TextureHandle>,
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl Tiles {
    /// The tile set at `path` (relative to `base`) and its picture, read again when either changed.
    pub(crate) fn get(&mut self, ctx: &egui::Context, base: &Path, path: &str) -> Result<Shown, String> {
        let file = base.join(path);
        let image_of = |set: &Result<Arc<TileSet>, String>| set.as_ref().ok().map(|s| base.join(&s.image));
        let file_time = modified(&file);
        let fresh = self.sets.get(&file).is_some_and(|l| l.stamp.0 == file_time && l.stamp.1 == image_of(&l.set).and_then(|p| modified(&p)));
        if !fresh {
            let set = TileSet::load(&file).map(Arc::new).map_err(|e| e.to_string());
            let image = image_of(&set);
            let texture = image.as_ref().and_then(|p| bayleaf_engine::render::assets::load_image(p).ok()).map(|image| {
                let pixels = egui::ColorImage::from_rgba_unmultiplied([image.width as usize, image.height as usize], &image.rgba);
                ctx.load_texture(format!("tile set {}", file.display()), pixels, egui::TextureOptions::NEAREST)
            });
            let stamp = (file_time, image.as_deref().and_then(modified));
            self.sets.insert(file.clone(), Loaded { stamp, set, texture });
        }
        let loaded = &self.sets[&file];
        loaded.set.clone().map(|set| Shown { set, texture: loaded.texture.clone() })
    }
}

/// What the palette was asked for.
#[derive(Default)]
pub(crate) struct Picked {
    /// A tile was right-clicked: make it solid or not.
    pub toggle: Option<u32>,
}

/// Every tile of `shown` in a grid, as cut from its image. `selected` is outlined and follows
/// clicks and the arrow keys; solid tiles carry a corner mark. `label` names it and is shown above.
pub(crate) fn palette(ui: &mut egui::Ui, shown: &Shown, selected: &mut u32, label: &str) -> Picked {
    let t = theme::tokens(ui);
    let set = &shown.set;
    let mut picked = Picked::default();
    let (columns, rows) = (set.columns.max(1), set.rows.max(1));
    *selected = (*selected).min(set.count().saturating_sub(1));
    let heading = ui.label(egui::RichText::new(label).small().color(t.text_muted));
    let aspect = (set.tile_size[1] as f32 / set.tile_size[0].max(1) as f32).clamp(0.25, 4.0);
    let width = (ui.available_width() / columns as f32).clamp(MIN_TILE, MAX_TILE);
    let tile = egui::vec2(width, width * aspect);
    let size = egui::vec2(tile.x * columns as f32, tile.y * rows as f32);
    egui::ScrollArea::both().id_salt(("tile palette", label)).max_height(PALETTE_HEIGHT).auto_shrink([false, true]).show(ui, |ui| {
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        let response = response.labelled_by(heading.id);
        let at = |n: u32| {
            let min = rect.min + egui::vec2((n % columns) as f32 * tile.x, (n / columns) as f32 * tile.y);
            egui::Rect::from_min_size(min, tile)
        };
        let under = |pos: egui::Pos2| {
            let local = pos - rect.min;
            let (column, row) = ((local.x / tile.x).floor(), (local.y / tile.y).floor());
            (column >= 0.0 && row >= 0.0 && (column as u32) < columns && (row as u32) < rows).then(|| row as u32 * columns + column as u32)
        };
        if response.clicked()
            && let Some(n) = response.interact_pointer_pos().and_then(under)
        {
            *selected = n;
            response.request_focus();
        }
        if response.secondary_clicked()
            && let Some(n) = response.interact_pointer_pos().and_then(under)
        {
            *selected = n;
            picked.toggle = Some(n);
        }
        if response.has_focus() {
            let (x, y) = ui.input(|i| {
                let pressed = |key| i32::from(i.key_pressed(key));
                (pressed(egui::Key::ArrowRight) - pressed(egui::Key::ArrowLeft), pressed(egui::Key::ArrowDown) - pressed(egui::Key::ArrowUp))
            });
            if x != 0 || y != 0 {
                let column = ((*selected % columns) as i32 + x).clamp(0, columns as i32 - 1) as u32;
                let row = ((*selected / columns) as i32 + y).clamp(0, rows as i32 - 1) as u32;
                *selected = row * columns + column;
                ui.scroll_to_rect(at(*selected), None);
            }
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, tab: false, escape: false })
            });
        }

        // Only the tiles in sight are drawn.
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, t.field);
        let clip = ui.clip_rect().intersect(rect);
        let first = ((clip.top() - rect.top()) / tile.y).floor().max(0.0) as u32;
        let last = (((clip.bottom() - rect.top()) / tile.y).ceil() as u32).min(rows);
        let left = ((clip.left() - rect.left()) / tile.x).floor().max(0.0) as u32;
        let right = (((clip.right() - rect.left()) / tile.x).ceil() as u32).min(columns);
        for row in first..last {
            for column in left..right {
                let n = row * columns + column;
                let cell = at(n);
                match (&shown.texture, set.uv_rect(n)) {
                    (Some(texture), Some([u, v, du, dv])) => {
                        let uv = egui::Rect::from_min_max(egui::pos2(u, v), egui::pos2(u + du, v + dv));
                        painter.image(texture.id(), cell, uv, egui::Color32::WHITE);
                    }
                    _ => {
                        painter.text(cell.center(), egui::Align2::CENTER_CENTER, n.to_string(), egui::FontId::proportional(10.0), t.text_muted);
                    }
                }
                painter.rect_stroke(cell, 0.0, egui::Stroke::new(1.0, t.guide), egui::StrokeKind::Inside);
                if set.is_solid(n) {
                    // A corner mark, so solid tiles differ by shape as well as colour.
                    let mark = (tile.x.min(tile.y) * 0.35).max(6.0);
                    let corner = vec![cell.right_top(), cell.right_top() + egui::vec2(0.0, mark), cell.right_top() - egui::vec2(mark, 0.0)];
                    painter.add(egui::Shape::convex_polygon(corner, t.warning, egui::Stroke::new(1.0, t.on_warning)));
                }
            }
        }
        let chosen = at(*selected);
        painter.rect_stroke(chosen, 0.0, egui::Stroke::new(3.0, t.accent), egui::StrokeKind::Inside);
        painter.rect_stroke(chosen.shrink(3.0), 0.0, egui::Stroke::new(1.0, t.on_accent), egui::StrokeKind::Inside);
        if response.has_focus() {
            painter.rect_stroke(rect, 0.0, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Inside);
        }
        let solid = if set.is_solid(*selected) { tl(", solid") } else { "" };
        let name = tf(
            "{label}: tile {tile} of {count}{solid}",
            &[("label", label), ("tile", &selected.to_string()), ("count", &set.count().to_string()), ("solid", solid)],
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, &name));
        response.on_hover_text(tl("Click a tile to choose it, or use the arrow keys; right-click makes it solid or not"));
    });
    picked
}

/// The Tile Map card's own rows, under its fields.
pub(crate) struct MapCard {
    pub id: bayleaf_core::StableId,
    /// The tile set, relative to the project folder; empty when none is chosen.
    pub tile_set: String,
    pub shown: Option<Result<Shown, String>>,
    pub cells: usize,
    pub brush: Brush,
    pub said: String,
}

/// How many cells are painted, the tile set's palette and the brush. Returns the command its
/// buttons ask for, with its params.
pub(crate) fn map_card(ui: &mut egui::Ui, card: &mut MapCard) -> Option<(&'static str, Value)> {
    let t = theme::tokens(ui);
    let mut ask = None;
    ui.label(egui::RichText::new(tn(card.cells as u64, "1 cell painted", "{n} cells painted")).small().color(t.text_muted));
    let shown = match &card.shown {
        None => {
            let hint = tl("Choose a tile set above to paint with its tiles. To make one, select an image in the Project panel and choose Make Tile Set.");
            ui.add(egui::Label::new(egui::RichText::new(hint).small().color(t.text_muted)).wrap());
            return None;
        }
        Some(Err(problem)) => {
            ui.add(egui::Label::new(egui::RichText::new(tf("The tile set does not read: {problem}", &[("problem", problem)])).color(t.warning)).wrap());
            return None;
        }
        Some(Ok(shown)) => shown.clone(),
    };
    let brush = &mut card.brush;
    ui.horizontal(|ui| {
        let paint = ui
            .add(egui::Button::selectable(brush.painting, tl("Paint in Scene View")).min_size(egui::vec2(0.0, ROW_HEIGHT)))
            .on_hover_text(tl("In the 2D Scene view, drag to paint the chosen tile and right-drag to erase; the middle button moves the view"));
        if paint.clicked() {
            brush.painting = !brush.painting;
        }
        ui.radio_value(&mut brush.erase, false, tl("Paint"));
        ui.radio_value(&mut brush.erase, true, tl("Erase"));
    });
    let picked = palette(ui, &shown, &mut brush.tile, tl("Tiles"));
    let mut toggle = picked.toggle;
    ui.horizontal(|ui| {
        ui.label(tf("Tile {tile}", &[("tile", &brush.tile.to_string())]));
        let mut solid = shown.set.is_solid(brush.tile);
        if ui.checkbox(&mut solid, tl("Solid")).on_hover_text(tl("2D Physics gives this tile a collider wherever it is painted")).changed() {
            toggle = Some(brush.tile);
        }
    });
    if let Some(tile) = toggle {
        let solid = !shown.set.is_solid(tile);
        ask = Some(("tileset.solid.set", json!({ "path": card.tile_set, "tiles": [tile], "solid": solid })));
        card.said =
            if solid { tf("Tile {tile} is solid", &[("tile", &tile.to_string())]) } else { tf("Tile {tile} is not solid", &[("tile", &tile.to_string())]) };
    }
    // A rectangle of cells, for painting without a mouse.
    ui.horizontal_wrapped(|ui| {
        let corner = |ui: &mut egui::Ui, label: &str, cell: &mut [i32; 2]| {
            let text = ui.label(label);
            ui.add(crate::number::whole(&mut cell[0], |d| d.speed(0.1).prefix("x "))).labelled_by(text.id);
            ui.add(crate::number::whole(&mut cell[1], |d| d.speed(0.1).prefix("y "))).labelled_by(text.id);
        };
        corner(ui, tl("From"), &mut brush.from);
        corner(ui, tl("To"), &mut brush.to);
        let label = if brush.erase { tl("Erase Cells") } else { tl("Fill Cells") };
        if ui.button(label).on_hover_text(tl("Paint or erase every cell from one corner to the other")).clicked() {
            ask = Some(("tilemap.paint", json!({ "id": card.id, "tile": brush.tile_param(), "from": brush.from, "to": brush.to })));
            let (from, to) = (format!("{}, {}", brush.from[0], brush.from[1]), format!("{}, {}", brush.to[0], brush.to[1]));
            card.said = if brush.erase {
                tf("Erased from {from} to {to}", &[("from", &from), ("to", &to)])
            } else {
                tf("Filled from {from} to {to}", &[("from", &from), ("to", &to)])
            };
        }
    });
    let said = ui.add(egui::Label::new(egui::RichText::new(card.said.clone()).small().color(t.text_muted)));
    ui.ctx().accesskit_node_builder(said.id, |node| node.set_live(egui::accesskit::Live::Polite));
    ask
}

/// The cell of a tile map at `world` under screen point `pos`, by cells of `cell_size`; `None` off
/// the map's plane or past its reach.
pub(crate) fn cell_under(projector: &Projector, world: DMat4, cell_size: [f32; 2], pos: egui::Pos2) -> Option<[i32; 2]> {
    let relative = projector.relative(world);
    let normal = relative.transform_vector3(Vec3::Z);
    let hit = projector.on_plane(pos, relative.w_axis.truncate(), normal)?;
    let local = relative.inverse().transform_point3(hit);
    let (x, y) = ((local.x / cell_size[0]).floor(), (local.y / cell_size[1]).floor());
    let reach = bayleaf_engine::scene::components::MAX_TILE_REACH as f32;
    (x.is_finite() && y.is_finite() && x.abs() <= reach && y.abs() <= reach).then_some([x as i32, y as i32])
}

/// The cells on a straight line from `a` to `b`, both included, so a fast drag leaves no gaps.
pub(crate) fn line(a: [i32; 2], b: [i32; 2]) -> Vec<[i32; 2]> {
    let (dx, dy) = ((b[0] - a[0]).abs(), -(b[1] - a[1]).abs());
    let (sx, sy) = ((b[0] - a[0]).signum(), (b[1] - a[1]).signum());
    let (mut x, mut y, mut error) = (a[0], a[1], dx + dy);
    let mut cells = vec![[x, y]];
    while [x, y] != b && cells.len() <= 4096 {
        let twice = 2 * error;
        if twice >= dy {
            error += dy;
            x += sx;
        }
        if twice <= dx {
            error += dx;
            y += sy;
        }
        cells.push([x, y]);
    }
    cells
}

/// Outlines the cell `cell` of a tile map at `world`.
pub(crate) fn paint_cell(painter: &egui::Painter, projector: &Projector, world: DMat4, cell_size: [f32; 2], cell: [i32; 2], stroke: egui::Stroke) {
    let relative = projector.relative(world);
    let [w, h] = cell_size;
    let (x, y) = (cell[0] as f32 * w, cell[1] as f32 * h);
    let corners: Option<Vec<egui::Pos2>> = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
        .iter()
        .map(|(cx, cy)| projector.project(relative.transform_point3(Vec3::new(*cx, *cy, 0.0))))
        .collect();
    if let Some(corners) = corners {
        painter.add(egui::Shape::closed_line(corners, stroke));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_cells_has_no_gaps_and_ends_where_asked() {
        for (a, b) in [([0, 0], [7, 3]), ([5, -2], [-4, 6]), ([3, 3], [3, 3]), ([0, 0], [0, -9])] {
            let cells = line(a, b);
            assert_eq!((cells.first(), cells.last()), (Some(&a), Some(&b)));
            for pair in cells.windows(2) {
                let step = ((pair[1][0] - pair[0][0]).abs(), (pair[1][1] - pair[0][1]).abs());
                assert!(step.0 <= 1 && step.1 <= 1 && step != (0, 0), "{a:?} to {b:?} steps {pair:?}");
            }
        }
    }
}

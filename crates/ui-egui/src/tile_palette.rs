//! Tile sets in the editor: their pictures, the palette a tile is picked from (and solid tiles are
//! marked in), the Tile Map card's brush, and where the 2D Scene view's pointer meets a map's cells.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use bayleaf_core::math::{DMat4, Vec3};
use bayleaf_engine::scene::components::TileMap;
use bayleaf_engine::scene::tiles::{JoinKind, MAX_WEIGHT, TileFrame, TileGroup, TileSet, TileVariant};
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
    /// The tile layer painted, from 0.
    pub tile_layer: usize,
    /// The joined group painted instead of one tile, by name.
    pub group: Option<String>,
}

impl Brush {
    /// The command and params that paint `cells` of map `id` (or empty them when `erase`): one
    /// tile, or the joined group, whose painting turns the neighbours too.
    pub(crate) fn paint_command(&self, id: bayleaf_core::StableId, cells: &[[i32; 2]], erase: bool) -> (&'static str, Value) {
        match &self.group {
            Some(group) => {
                let group = if erase { Value::Null } else { json!(group) };
                ("tilemap.joined.paint", json!({ "id": id, "group": group, "cells": cells, "tileLayer": self.tile_layer }))
            }
            None => {
                let tile = if erase { Value::Null } else { json!(self.tile) };
                ("tilemap.paint", json!({ "id": id, "tile": tile, "cells": cells, "tileLayer": self.tile_layer }))
            }
        }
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

    /// Reads every tile set again when next shown. The editor's own changes can land within the
    /// same tick of the file clock as the read before them, so the file's time alone can miss them.
    pub(crate) fn forget(&mut self) {
        self.sets.clear();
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
                if set.animation(n).is_some() {
                    // A play mark in the bottom left corner.
                    let mark = (tile.x.min(tile.y) * 0.35).max(6.0);
                    let corner = cell.left_bottom() + egui::vec2(2.0, -2.0);
                    let play = vec![corner, corner - egui::vec2(0.0, mark), corner + egui::vec2(mark * 0.8, -mark * 0.5)];
                    painter.add(egui::Shape::convex_polygon(play, t.accent, egui::Stroke::new(1.0, t.on_accent)));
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
        let mut name = tf(
            "{label}: tile {tile} of {count}{solid}",
            &[("label", label), ("tile", &selected.to_string()), ("count", &set.count().to_string()), ("solid", solid)],
        );
        if set.animation(*selected).is_some() {
            name.push_str(tl(", animated"));
        }
        if let Some(group) = set.group_of(*selected) {
            name.push_str(&tf(", in the group {group}", &[("group", &group.name)]));
        }
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, &name));
        response.on_hover_text(tl("Click a tile to choose it, or use the arrow keys; right-click makes it solid or not"));
    });
    picked
}

/// The Tile Map card's own rows, under its fields.
pub(crate) struct MapCard {
    pub id: bayleaf_core::StableId,
    pub map: TileMap,
    pub shown: Option<Result<Shown, String>>,
    pub brush: Brush,
    pub said: String,
    /// A change made by dragging (a layer's tint) ended this frame.
    pub ended: bool,
}

/// What a card asks for: a command and its params, and whether it is a step of a drag, which
/// undoes as one with the steps before it.
pub(crate) type CardAsk = (&'static str, Value, bool);

/// How many cells are painted, the map's tile layers, the tile set's palette and the brush.
/// Returns the command its buttons ask for.
pub(crate) fn map_card(ui: &mut egui::Ui, card: &mut MapCard) -> Option<CardAsk> {
    let t = theme::tokens(ui);
    ui.label(egui::RichText::new(tn(card.map.cell_count() as u64, "1 cell painted", "{n} cells painted")).small().color(t.text_muted));
    let mut ask = layer_rows(ui, card);
    let shown = match &card.shown {
        None => {
            let hint = tl("Choose a tile set above to paint with its tiles. To make one, select an image in the Project panel and choose Make Tile Set.");
            ui.add(egui::Label::new(egui::RichText::new(hint).small().color(t.text_muted)).wrap());
            return ask;
        }
        Some(Err(problem)) => {
            ui.add(egui::Label::new(egui::RichText::new(tf("The tile set does not read: {problem}", &[("problem", problem)])).color(t.warning)).wrap());
            return ask;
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
    // One tile, or a joined group whose tiles follow their neighbours.
    if brush.group.as_deref().is_some_and(|name| shown.set.group(name).is_none()) {
        brush.group = None;
    }
    if !shown.set.groups.is_empty() {
        ui.horizontal(|ui| {
            let label = ui.label(tl("Paint with"));
            let current = brush.group.clone().unwrap_or_else(|| tl("One Tile").to_owned());
            let response = craft_ui::ComboBox::from_id_salt(("paint with", card.id)).selected_text(current).show_ui(ui, |ui| {
                if ui.selectable_label(brush.group.is_none(), tl("One Tile")).clicked() {
                    brush.group = None;
                }
                for group in &shown.set.groups {
                    if ui.selectable_label(brush.group.as_deref() == Some(group.name.as_str()), &group.name).clicked() {
                        brush.group = Some(group.name.clone());
                    }
                }
            });
            response.response.labelled_by(label.id).on_hover_text(tl("A joined group picks each cell's tile by which of its neighbours are of the group"));
        });
        let chosen = brush.group.as_deref().and_then(|name| shown.set.group(name));
        if let Some(group) = chosen.filter(|g| !g.kind.fits(card.map.grid)) {
            let note = if group.kind == JoinKind::Hex {
                tl("Hexagon groups paint on hexagonal grids only.")
            } else {
                tl("This group paints on square and isometric grids, not hexagonal ones: make a Hexagon group for those.")
            };
            ui.add(egui::Label::new(egui::RichText::new(note).small().color(t.warning)).wrap());
        }
    }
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
        ask = Some(("tileset.solid.set", json!({ "path": card.map.tile_set, "tiles": [tile], "solid": solid }), false));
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
            let (command, mut params) = brush.paint_command(card.id, &[], brush.erase);
            params["from"] = json!(brush.from);
            params["to"] = json!(brush.to);
            ask = Some((command, params, false));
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

/// The map's tile layers, the top one first: which one is painted, whether each shows and
/// collides, and the chosen one's name and tint, with buttons to add, remove and move layers.
fn layer_rows(ui: &mut egui::Ui, card: &mut MapCard) -> Option<CardAsk> {
    let t = theme::tokens(ui);
    let mut ask = None;
    let id = card.id;
    let count = card.map.tile_layers.len();
    let brush = &mut card.brush;
    brush.tile_layer = brush.tile_layer.min(count.saturating_sub(1));
    ui.label(egui::RichText::new(tl("Tile Layers")).small().color(t.text_muted));
    for (index, layer) in card.map.tile_layers.iter().enumerate().rev() {
        ui.horizontal(|ui| {
            let chosen = brush.tile_layer == index;
            let pick = ui.add(egui::Button::selectable(chosen, &layer.name).min_size(egui::vec2(0.0, ROW_HEIGHT))).on_hover_text(tl("Paint on this layer"));
            let name = layer.name.clone();
            pick.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, chosen, &name));
            if pick.clicked() {
                brush.tile_layer = index;
                card.said = tf("Painting on {layer}", &[("layer", &layer.name)]);
            }
            let mut visible = layer.visible;
            let shows = ui.checkbox(&mut visible, tl("Visible")).on_hover_text(tl("Draw this layer's tiles"));
            let label = tf("Visible: {layer}", &[("layer", &layer.name)]);
            shows.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, visible, &label));
            if shows.changed() {
                ask = Some(("tilemap.layer.set", json!({ "id": id, "tileLayer": index, "visible": visible }), false));
            }
            let mut collides = layer.collides;
            let hits = ui.checkbox(&mut collides, tl("Collides")).on_hover_text(tl("With 2D Physics, this layer's solid tiles collide"));
            let label = tf("Collides: {layer}", &[("layer", &layer.name)]);
            hits.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, collides, &label));
            if hits.changed() {
                ask = Some(("tilemap.layer.set", json!({ "id": id, "tileLayer": index, "collides": collides }), false));
            }
            ui.label(egui::RichText::new(tn(layer.cells.len() as u64, "1 cell", "{n} cells")).small().color(t.text_muted));
        });
    }
    let chosen = brush.tile_layer;
    let Some(layer) = card.map.tile_layers.get(chosen) else { return ask };
    // The chosen layer's name, kept as typed until Enter or leaving the field; Escape keeps the old.
    ui.horizontal(|ui| {
        let label = ui.label(tl("Name"));
        let key = egui::Id::unique(("tile layer name", id, chosen));
        let mut text = ui.data_mut(|d| d.get_temp::<String>(key)).unwrap_or_else(|| layer.name.clone());
        let field = ui.add(egui::TextEdit::singleline(&mut text).desired_width(140.0)).labelled_by(label.id);
        if field.changed() {
            ui.data_mut(|d| d.insert_temp(key, text.clone()));
        }
        if field.lost_focus() {
            let escaped = ui.input(|i| i.key_pressed(egui::Key::Escape));
            if !escaped && !text.trim().is_empty() && text != layer.name {
                ask = Some(("tilemap.layer.set", json!({ "id": id, "tileLayer": chosen, "name": text }), false));
            }
            ui.data_mut(|d| d.remove::<String>(key));
        } else if !field.has_focus() {
            ui.data_mut(|d| d.remove::<String>(key));
        }
        let tint = ui.label(tl("Tint"));
        let [r, g, b, a] = layer.color;
        let mut rgba = egui::Rgba::from_rgba_unmultiplied(r, g, b, a);
        let picker = egui::color_picker::color_edit_button_rgba(ui, &mut rgba, egui::color_picker::Alpha::OnlyBlend).labelled_by(tint.id);
        let picker = picker.on_hover_text(tl("Tints the layer's tiles; its alpha fades them"));
        if picker.changed() {
            let alpha = rgba.a();
            let color = if alpha > 0.0 { [rgba.r() / alpha, rgba.g() / alpha, rgba.b() / alpha, alpha] } else { [0.0; 4] };
            let color = color.map(|c| c.clamp(0.0, 1.0));
            ask = Some(("tilemap.layer.set", json!({ "id": id, "tileLayer": chosen, "color": color }), true));
        } else if picker.clicked_elsewhere() {
            card.ended = true;
        }
    });
    // The chosen layer's own draw depth among sprites, apart from the map's.
    ui.horizontal_wrapped(|ui| {
        let mut own = layer.depth.is_some();
        let toggle = ui.checkbox(&mut own, tl("Own Draw Depth")).on_hover_text(tl(
            "Draw this layer's tiles at a layer and order among sprites of its own, such as treetops over the characters, instead of the map's",
        ));
        if toggle.changed() {
            let depth = own.then(|| layer.draw_depth(&card.map));
            ask = Some(("tilemap.layer.set", json!({ "id": id, "tileLayer": chosen, "depth": depth }), false));
        }
        if let Some(depth) = layer.depth {
            let limit = bayleaf_engine::scene::components::MAX_SPRITE_ORDER;
            let (mut layer_value, mut order) = (depth.layer, depth.order);
            let label = ui.label(tl("Draw Layer"));
            let first = ui.add(crate::number::whole(&mut layer_value, |d| d.range(-limit..=limit))).labelled_by(label.id);
            let label = ui.label(tl("Draw Order"));
            let second = ui.add(crate::number::whole(&mut order, |d| d.range(-limit..=limit))).labelled_by(label.id);
            if first.changed() || second.changed() {
                let depth = json!({ "layer": layer_value, "order": order });
                ask = Some(("tilemap.layer.set", json!({ "id": id, "tileLayer": chosen, "depth": depth }), true));
            } else if first.drag_stopped() || second.drag_stopped() || first.lost_focus() || second.lost_focus() {
                card.ended = true;
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        if ui.button(tl("Add Layer")).on_hover_text(tl("A new empty layer over the others")).clicked() {
            ask = Some(("tilemap.layer.add", json!({ "id": id }), false));
            brush.tile_layer = count;
        }
        let remove = ui.add_enabled(count > 1, egui::Button::new(tl("Remove Layer"))).on_hover_text(tl("Remove the chosen layer and its tiles"));
        if remove.clicked() {
            ask = Some(("tilemap.layer.remove", json!({ "id": id, "tileLayer": chosen }), false));
        }
        let up = ui.add_enabled(chosen + 1 < count, egui::Button::new(tl("Move Layer Up"))).on_hover_text(tl("Draw the chosen layer over the one above it"));
        if up.clicked() {
            ask = Some(("tilemap.layer.move", json!({ "id": id, "tileLayer": chosen, "to": chosen + 1 }), false));
            brush.tile_layer = chosen + 1;
        }
        let down = ui.add_enabled(chosen > 0, egui::Button::new(tl("Move Layer Down"))).on_hover_text(tl("Draw the chosen layer under the one below it"));
        if down.clicked() {
            ask = Some(("tilemap.layer.move", json!({ "id": id, "tileLayer": chosen, "to": chosen - 1 }), false));
            brush.tile_layer = chosen - 1;
        }
    });
    ask
}

/// What the tile set card's joined groups and animation rows are making.
#[derive(Clone, Debug)]
pub(crate) struct RulesForm {
    /// The name of a group Add Group makes.
    pub group_name: String,
    pub kind: JoinKind,
    /// The tile a frame Add Frame adds shows, and for how long.
    pub frame_tile: u32,
    pub frame_seconds: f32,
    /// The tile the chosen tile becomes a variant of, and how often it shows against it.
    pub variant_of: u32,
    pub variant_weight: f32,
}

impl Default for RulesForm {
    fn default() -> Self {
        Self { group_name: String::new(), kind: JoinKind::Sides, frame_tile: 0, frame_seconds: 0.25, variant_of: 0, variant_weight: 1.0 }
    }
}

/// A join kind as shown.
fn kind_label(kind: JoinKind) -> &'static str {
    match kind {
        JoinKind::Sides => tl("Sides (16 tiles)"),
        JoinKind::SidesAndCorners => tl("Sides and Corners (47 tiles)"),
        JoinKind::Hex => tl("Hexagon (64 tiles)"),
    }
}

/// `group` as `tileset.group.set` takes it, with its variants and joins as given.
fn group_params(group: &TileGroup, variants: &[TileVariant], joins: &[String]) -> Value {
    json!({ "name": group.name, "kind": group.kind, "tiles": group.tiles, "variants": variants, "joins": joins })
}

/// A tile set's joined groups, with a group made from the chosen tile on, and the chosen tile's
/// animation frames. Returns the `tileset.*` command its buttons ask for, without the path.
pub(crate) fn rules_rows(ui: &mut egui::Ui, set: &TileSet, tile: u32, form: &mut RulesForm) -> Option<(&'static str, Value)> {
    let t = theme::tokens(ui);
    let mut ask = None;
    ui.label(egui::RichText::new(tl("Joined Groups")).small().color(t.text_muted));
    if set.groups.is_empty() {
        let hint = tl("None yet. A joined group's tiles follow their neighbours when painted: its kind's tiles lie in order from the chosen tile.");
        ui.add(egui::Label::new(egui::RichText::new(hint).small().color(t.text_muted)).wrap());
    }
    for group in &set.groups {
        ui.horizontal(|ui| {
            let summary =
                tf("{group}: {kind}, {count} tiles", &[("group", &group.name), ("kind", kind_label(group.kind)), ("count", &group.tiles.len().to_string())]);
            ui.label(&summary);
            let remove = ui.button(tl("Remove")).on_hover_text(tl("Remove this group; the tiles painted with it stay"));
            let name = tf("Remove {group}", &[("group", &group.name)]);
            remove.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
            if remove.clicked() {
                ask = Some(("tileset.group.remove", json!({ "name": group.name })));
            }
        });
        // The other groups it runs on into without an edge.
        let others: Vec<&TileGroup> = set.groups.iter().filter(|g| g.name != group.name && g.kind == group.kind).collect();
        if !others.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(tl("Joins")).small().color(t.text_muted));
                for other in others {
                    let mut joined = group.joins.contains(&other.name);
                    let hint = tf("{group} runs on into {other} without an edge", &[("group", &group.name), ("other", &other.name)]);
                    let name = tf("{other}, joined by {group}", &[("other", &other.name), ("group", &group.name)]);
                    let check = ui.checkbox(&mut joined, &other.name).on_hover_text(hint);
                    check.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, joined, &name));
                    if check.changed() {
                        let mut joins: Vec<String> = group.joins.iter().filter(|n| **n != other.name).cloned().collect();
                        if joined {
                            joins.push(other.name.clone());
                        }
                        ask = Some(("tileset.group.set", group_params(group, &group.variants, &joins)));
                    }
                }
            });
        }
    }
    // The chosen tile as a variant: shown now and then in place of a group's tile.
    if let Some(group) = set.groups.iter().find(|g| g.variants.iter().any(|v| v.tile == tile)) {
        ui.horizontal_wrapped(|ui| {
            let of: Vec<String> = group.variants.iter().filter(|v| v.tile == tile).map(|v| v.pattern.to_string()).collect();
            ui.label(tf(
                "Tile {tile} is a variant in {group} (pattern {patterns})",
                &[("tile", &tile.to_string()), ("group", &group.name), ("patterns", &of.join(", "))],
            ));
            let remove = ui.button(tl("Remove Variant")).on_hover_text(tl("The group stops showing this tile in place of its own"));
            if remove.clicked() {
                let left: Vec<TileVariant> = group.variants.iter().filter(|v| v.tile != tile).copied().collect();
                ask = Some(("tileset.group.set", group_params(group, &left, &group.joins)));
            }
        });
    } else if !set.groups.is_empty() {
        ui.horizontal_wrapped(|ui| {
            let of = ui.label(tl("Variant of tile"));
            ui.add(crate::number::whole(&mut form.variant_of, |d| d.range(0..=set.count().saturating_sub(1)))).labelled_by(of.id);
            let weight = ui.label(tl("Weight"));
            ui.add(egui::DragValue::new(&mut form.variant_weight).range(0.01..=MAX_WEIGHT).speed(0.05).max_decimals(2))
                .labelled_by(weight.id)
                .on_hover_text(tl("How often it shows against that tile, which weighs 1"));
            let target = set.groups.iter().find_map(|g| g.tiles.iter().find(|[_, own]| *own == form.variant_of).map(|[pattern, _]| (g, *pattern)));
            let text = tf("Add Tile {tile} as Variant", &[("tile", &tile.to_string())]);
            let add = ui
                .add_enabled(target.is_some() && form.variant_of != tile, egui::Button::new(text))
                .on_hover_text(tl("Cells that would show that tile sometimes show this one, by weight, the same each time"))
                .on_disabled_hover_text(tl("Name a tile that is a joined group's own"));
            if let (true, Some((group, pattern))) = (add.clicked(), target) {
                let mut variants = group.variants.clone();
                variants.push(TileVariant { pattern, tile, weight: form.variant_weight });
                ask = Some(("tileset.group.set", group_params(group, &variants, &group.joins)));
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        let label = ui.label(tl("Group name"));
        ui.add(egui::TextEdit::singleline(&mut form.group_name).desired_width(110.0)).labelled_by(label.id);
        let kind = ui.label(tl("Kind"));
        craft_ui::ComboBox::from_id_salt("joined group kind")
            .selected_text(kind_label(form.kind))
            .show_ui(ui, |ui| {
                for choice in [JoinKind::Sides, JoinKind::SidesAndCorners, JoinKind::Hex] {
                    ui.selectable_value(&mut form.kind, choice, kind_label(choice));
                }
            })
            .response
            .labelled_by(kind.id);
        let named = !form.group_name.trim().is_empty();
        let add = ui
            .add_enabled(named, egui::Button::new(tf("Add Group from Tile {tile}", &[("tile", &tile.to_string())])))
            .on_hover_text(tl("The kind's tiles, in order from the chosen tile, become a group"));
        if add.clicked() {
            ask = Some(("tileset.group.set", json!({ "name": form.group_name.trim(), "kind": form.kind, "first": tile })));
        }
    });
    ui.add_space(4.0);
    ui.label(egui::RichText::new(tf("Animation of Tile {tile}", &[("tile", &tile.to_string())])).small().color(t.text_muted));
    let frames: Vec<TileFrame> = set.animation(tile).map(|a| a.frames.clone()).unwrap_or_default();
    if frames.is_empty() {
        ui.label(egui::RichText::new(tl("Not animated: add frames for the tile to show in turn.")).small().color(t.text_muted));
    }
    for (index, frame) in frames.iter().enumerate() {
        ui.horizontal(|ui| {
            let number = (index + 1).to_string();
            let (tile_text, seconds) = (frame.tile.to_string(), format!("{:.2}", frame.seconds));
            ui.label(tf("Frame {n}: tile {tile} for {seconds} s", &[("n", &number), ("tile", &tile_text), ("seconds", &seconds)]));
            let remove = ui.button(tl("Remove"));
            let name = tf("Remove frame {n}", &[("n", &number)]);
            remove.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
            if remove.clicked() {
                let mut left = frames.clone();
                left.remove(index);
                ask = Some(("tileset.animation.set", json!({ "tile": tile, "frames": left })));
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        let shows = ui.label(tl("Shows tile"));
        ui.add(crate::number::whole(&mut form.frame_tile, |d| d.range(0..=set.count().saturating_sub(1)))).labelled_by(shows.id);
        let lasts = ui.label(tl("Seconds"));
        ui.add(egui::DragValue::new(&mut form.frame_seconds).range(0.01..=60.0).speed(0.01).max_decimals(2)).labelled_by(lasts.id);
        if ui.button(tl("Add Frame")).on_hover_text(tl("Add a frame showing this tile for these seconds")).clicked() {
            let mut more = frames.clone();
            more.push(TileFrame { tile: form.frame_tile, seconds: form.frame_seconds });
            ask = Some(("tileset.animation.set", json!({ "tile": tile, "frames": more })));
        }
    });
    ask
}

/// The cell of `map` at `world` under screen point `pos`, on its grid; `None` off the map's plane
/// or past its reach.
pub(crate) fn cell_under(projector: &Projector, world: DMat4, map: &TileMap, pos: egui::Pos2) -> Option<[i32; 2]> {
    let relative = projector.relative(world);
    let normal = relative.transform_vector3(Vec3::Z);
    let hit = projector.on_plane(pos, relative.w_axis.truncate(), normal)?;
    let local = relative.inverse().transform_point3(hit);
    let reach = bayleaf_engine::scene::components::MAX_TILE_REACH;
    // Far points are left out before their cell is worked out, which saturates there.
    let far = (reach as f32 + 2.0) * map.cell_size[0].max(map.cell_size[1]);
    if !(local.x.is_finite() && local.y.is_finite() && local.x.abs() <= far && local.y.abs() <= far) {
        return None;
    }
    let (x, y) = map.cell_at(local.x, local.y);
    (x.abs() <= reach && y.abs() <= reach).then_some([x, y])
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

/// Outlines the cell `cell` of `map` at `world`: a rectangle, diamond or hexagon as its grid has.
/// It is the painting tool's cursor, so it shows whole whatever covers it.
pub(crate) fn paint_cell(painter: &egui::Painter, projector: &Projector, world: DMat4, map: &TileMap, cell: [i32; 2], stroke: egui::Stroke) {
    let relative = projector.relative(world);
    let mut corners: Vec<Vec3> = map.cell_outline(cell[0], cell[1]).iter().map(|[cx, cy]| relative.transform_point3(Vec3::new(*cx, *cy, 0.0))).collect();
    if let Some(&first) = corners.first() {
        corners.push(first);
    }
    crate::overlay::whole_path(painter, projector, &corners, stroke);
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

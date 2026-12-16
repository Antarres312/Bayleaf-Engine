//! Files from the Project panel, objects from the hierarchy and a visual script's lists and maps
//! from its panel dropped on the graph's canvas: the node that uses one, already naming it, or a
//! small menu at the pointer when several fit, the likeliest first. The Project panel's Add to
//! Graph reaches the same menu from the keyboard. Nodes are made by `graph.node.fromFile`, one undo
//! step each.

use bayleaf_engine::graph::{Catalog, Graph};
use bayleaf_engine::graph_drop::{self, Dropped};
use egui::{Pos2, Rect};
use serde_json::{Value, json};

use super::{GraphView, node_rect};
use crate::Editor;
use crate::i18n::{tf, tl};
use crate::theme;

/// Room for the menu's list before it scrolls.
const MENU_HEIGHT: f32 = 280.0;
const MENU_WIDTH: f32 = 260.0;

/// The menu of nodes a dropped file or object can make.
pub(super) struct DropMenu {
    /// Canvas position of the new nodes.
    at: Pos2,
    /// Screen position of the menu.
    screen: Pos2,
    /// What `graph.node.fromFile` is given besides the position and choice: `{path}` or `{object}`.
    what: Value,
    /// The file's or object's name, as the menu's heading says it.
    name: String,
    /// Each choice's shown name and its note, in the order the command numbers them.
    choices: Vec<(String, Option<String>)>,
    /// True on the frame the menu opens: its first choice takes the keyboard.
    fresh: bool,
}

/// The name a choice shows: the node's label, translated, and what it names.
fn shown(choice: &graph_drop::DropChoice) -> String {
    match &choice.detail {
        Some(detail) => tf("{node}: {name}", &[("node", tl(choice.label)), ("name", detail)]),
        None => tl(choice.label).to_owned(),
    }
}

/// The last part of a path, for the menu's heading and the status bar.
fn file_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_owned()
}

/// Offers what a graph makes of `dropped` at canvas point `at` (`screen` on the screen): makes the
/// node at once when one fits, else opens the menu; says why when none does.
pub(super) fn offer(editor: &mut Editor, view: &mut GraphView, (what, dropped): (Value, Dropped), at: Pos2, screen: Pos2) {
    let Some(doc) = editor.session.graph() else { return };
    let name = match &dropped {
        Dropped::File(path) => file_name(path),
        Dropped::Object(name) | Dropped::Collection(name) => name.clone(),
    };
    match graph_drop::choices(&editor.session, &doc.graph, &dropped) {
        Err(reason) => editor.status = tf("{name}: {reason}", &[("name", &name), ("reason", &reason)]),
        Ok(found) if found.len() == 1 => make(editor, view, &what, 0, at),
        Ok(found) => {
            let choices = found.iter().map(|c| (shown(c), c.note.map(|n| tl(n).to_owned()))).collect();
            view.drop_menu = Some(DropMenu { at, screen, what, name, choices, fresh: true });
        }
    }
}

/// Makes choice `index` for `what` at `at`, and selects the new nodes.
fn make(editor: &mut Editor, view: &mut GraphView, what: &Value, index: usize, at: Pos2) {
    let mut params = what.clone();
    params["position"] = json!([at.x, at.y]);
    params["choice"] = json!(index);
    if let Some(made) = editor.dispatch("graph.node.fromFile", &params, None) {
        view.selected = made["nodes"].as_array().into_iter().flatten().filter_map(|v| v.as_u64().and_then(|n| u32::try_from(n).ok())).collect();
        view.focus_node = view.selected.first().copied();
        view.active = true;
        let label = made["label"].as_str().unwrap_or_default();
        editor.status = tf("Added {node}", &[("node", label)]);
    }
}

/// What is dragged over the editor now, if a file of the project (alone) or an object: the params
/// that name it and what it is. Several files dragged together are refused with the reason.
fn dragged(editor: &Editor, ctx: &egui::Context) -> Option<(Value, Dropped)> {
    if let Some(asset) = egui::DragAndDrop::payload::<crate::project::DraggedAsset>(ctx) {
        if crate::project::refuse_many(ctx, &asset) {
            return None;
        }
        return Some((json!({ "path": asset.relative }), Dropped::File(asset.relative.clone())));
    }
    if let Some(list) = egui::DragAndDrop::payload::<crate::script_panel::DraggedCollection>(ctx) {
        return Some((json!({ "variable": list.0 }), Dropped::Collection(list.0.clone())));
    }
    let id = crate::hierarchy::dragged_object(ctx)?;
    let name = editor.session.scene().name(id)?.to_owned();
    Some((json!({ "object": id }), Dropped::Object(name)))
}

/// While a file or object is dragged over the canvas (`canvas`, which `area` on the screen shows
/// through `to_scene`): rings the canvas when the graph takes it and says why when it does
/// not; on release, offers its nodes. Over a node it is left to the node's fields.
pub(super) fn canvas(
    editor: &mut Editor,
    ui: &egui::Ui,
    (graph, catalog): (&Graph, &Catalog),
    (canvas, area, to_scene): (&egui::Response, Rect, egui::emath::TSTransform),
    view: &mut GraphView,
) {
    let ctx = ui.ctx().clone();
    // Only where the canvas shows: not under a window or menu over it.
    let Some(pointer) = ctx.pointer_latest_pos().filter(|p| area.contains(*p) && canvas.contains_pointer()) else { return };
    let Some((what, dropped)) = dragged(editor, &ctx) else { return };
    let file = matches!(dropped, Dropped::File(_));
    let at = to_scene * pointer;
    if graph.nodes.iter().any(|n| catalog.def_of(n).is_some_and(|d| node_rect(n, d).contains(at))) {
        if file && !crate::project::feedback_given(&ctx) {
            let reason = tl("Drop it on the canvas to add a node for it, or on a field that takes it");
            crate::project::drop_feedback(&ctx, egui::CursorIcon::NoDrop, Some(reason.to_owned()));
        }
        return;
    }
    if let Err(reason) = graph_drop::takes(&graph.domain, &dropped) {
        if file {
            crate::project::drop_feedback(&ctx, egui::CursorIcon::NoDrop, Some(reason));
        } else {
            ctx.set_cursor_icon(egui::CursorIcon::NoDrop);
            editor.status = reason;
        }
        return;
    }
    let t = theme::tokens(ui);
    ui.painter().rect_stroke(area.shrink(1.0), theme::RADIUS, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Inside);
    if file {
        crate::project::drop_feedback(&ctx, egui::CursorIcon::Copy, None);
    } else {
        ctx.set_cursor_icon(egui::CursorIcon::Copy);
    }
    if ctx.input(|i| i.pointer.any_released()) {
        egui::DragAndDrop::clear_payload(&ctx);
        offer(editor, view, (what, dropped), at, pointer);
    }
}

/// A file chosen in the Project panel (Add to Graph), waiting for the canvas: offered at the middle
/// of what the canvas shows.
pub(super) fn offer_pending(editor: &mut Editor, view: &mut GraphView, canvas: Rect) {
    let Some(path) = view.pending_drop.take() else { return };
    let at = if view.scene_rect.is_finite() && view.scene_rect.is_positive() { view.scene_rect.center() } else { Pos2::ZERO };
    offer(editor, view, (json!({ "path": path }), Dropped::File(path.clone())), at, canvas.center());
}

/// The menu of choices, at the pointer: a choice makes its nodes; Escape or a click elsewhere closes it.
pub(super) fn menu(editor: &mut Editor, ctx: &egui::Context, view: &mut GraphView) {
    let Some(mut menu) = view.drop_menu.take() else { return };
    let mut chosen = None;
    let fresh = std::mem::replace(&mut menu.fresh, false);
    let area = egui::Area::new(egui::Id::unique("graph drop menu")).order(egui::Order::Foreground).fixed_pos(menu.screen).show(ctx, |ui| {
        let t = theme::tokens(ui);
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_width(MENU_WIDTH);
            let heading = crate::i18n::tn(menu.choices.len() as u64, "1 node uses {name}", "{n} nodes use {name}").replace("{name}", &menu.name);
            let said = ui.label(egui::RichText::new(&heading).small().color(t.text_muted));
            // Read out when the menu opens, as the keyboard moves into it.
            ui.ctx().accesskit_node_builder(said.id, |node| node.set_live(egui::accesskit::Live::Polite));
            egui::ScrollArea::vertical().max_height(MENU_HEIGHT).show(ui, |ui| {
                for (index, (label, note)) in menu.choices.iter().enumerate() {
                    let button = ui.add(egui::Button::new(label).min_size(egui::vec2(ui.available_width(), theme::LIST_ROW)));
                    let button = match note {
                        Some(note) => button.on_hover_text(note),
                        None => button,
                    };
                    if fresh && index == 0 {
                        button.request_focus();
                    }
                    if button.clicked() {
                        chosen = Some(index);
                    }
                }
            });
        });
    });
    if let Some(index) = chosen {
        make(editor, view, &menu.what, index, menu.at);
        return;
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) || (area.response.clicked_elsewhere() && !fresh) {
        editor.status = tl("No node added").to_owned();
        return;
    }
    view.drop_menu = Some(menu);
}

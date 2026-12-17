//! Watching a visual script run, on its graph (docs/graphs.md, Debugging visual scripts). While
//! the game plays, the bar under the toolbar picks the object whose script is followed; the nodes
//! it just ran light up, the links that just carried its flow pulse, and a linked pin tells the
//! value it read last. A breakpoint (F9 on a node, or its menu) stops play after the step in which
//! its node ran: the node is marked and takes the keyboard, and Continue (F5) and Step to Next
//! Node (F11) go on from it. Everything goes through the `script.debug.*` commands.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bayleaf_core::StableId;
use bayleaf_engine::graph::{Graph, NodeDef, PinType};
use bayleaf_engine::script_debug::{DebugView, Shown};
use egui::{Color32, Rect, Stroke, pos2, vec2};
use serde_json::{Value, json};

use super::{GraphView, Requests};
use crate::Editor;
use crate::i18n::{tf, tl};
use crate::theme::{self, Tokens};

/// Seconds a node that ran stays lit and a link that carried flow pulses, fading.
const LIT: f64 = 0.6;

/// What the graph shows of its script while it plays, read each frame.
#[derive(Default)]
pub(super) struct Live {
    /// The script's file, as its breakpoints are set.
    file: PathBuf,
    pub(super) view: DebugView,
    /// The value each input read last, as shown.
    values: BTreeMap<(u32, String), String>,
    /// The stop last announced, so each new one is said once.
    announced: Option<(u32, usize)>,
    /// What the bar says of where play stopped, for its live region.
    said: String,
}

/// Reads what the script in `path` does now. A new stop brings its node into view with the keyboard on it.
pub(super) fn refresh(editor: &mut Editor, path: Option<&Path>, graph: &Graph, view: &mut GraphView) {
    let Some(path) = path.filter(|p| p.extension().is_some_and(|e| e == bayleaf_engine::script::VISUAL_EXTENSION)) else {
        view.debug = None;
        return;
    };
    let read = editor.session.script_debug_view(path);
    let live = view.debug.get_or_insert_with(Live::default);
    let stop = read.stopped.map(|(node, place, _)| (node, place));
    if stop != live.announced {
        live.announced = stop;
        live.said = match read.stopped {
            Some((node, place, of)) => {
                let object = read.object.and_then(|id| editor.session.scene().name(id)).unwrap_or("Object").to_owned();
                let name = graph.node(node).and_then(|n| bayleaf_engine::script::visual::catalog().def_of(n)).map_or("Node", |d| d.label);
                if let Some(focus) = graph.node(node).map(|n| n.id) {
                    view.focus_node = Some(focus);
                    view.selected = vec![focus];
                }
                tf(
                    "Stopped at {node} {id} on {object}, node {place} of {of} this step",
                    &[("node", tl(name)), ("id", &node.to_string()), ("object", &object), ("place", &place.to_string()), ("of", &of.to_string())],
                )
            }
            None => String::new(),
        };
    }
    // The lit nodes fade as the game runs: play mode draws every frame while it is not paused.
    live.values = read.values.iter().map(|(key, value)| (key.clone(), shown(editor, value))).collect();
    live.view = read;
    live.file = path.to_path_buf();
}

/// Whether nodes of this kind run (and so can stop play): events and actions, not data nodes.
pub(super) fn runs(def: &NodeDef) -> bool {
    def.inputs.iter().chain(def.outputs).any(|p| p.ty == PinType::Flow)
}

/// The bar under the toolbar while the game plays: the object followed, where play stopped, and
/// Continue and Step to Next Node.
pub(super) fn bar(editor: &mut Editor, ui: &mut egui::Ui, view: &GraphView) {
    let Some(live) = view.debug.as_ref() else { return };
    if !editor.session.is_playing() {
        return;
    }
    let t = theme::tokens(ui);
    let file = live.file.to_string_lossy().into_owned();
    let (objects, object, watched, traced) = (live.view.objects.clone(), live.view.object, live.view.watched, live.view.traced);
    let said = live.said.clone();
    let name_of = |editor: &Editor, id: StableId| editor.session.scene().name(id).unwrap_or("Object").to_owned();
    egui::Frame::new().inner_margin(egui::Margin::symmetric(6, 2)).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            crate::script_panel::row_label(ui, t, "Watch Object");
            let chosen = match object.filter(|_| watched) {
                Some(id) => name_of(editor, id),
                None => tl("Not watched").to_owned(),
            };
            let mut pick: Option<Value> = None;
            let combo = egui::ComboBox::from_id_salt("watch object").selected_text(&chosen).width(180.0).show_ui(ui, |ui| {
                if ui.selectable_label(!watched, tl("Not watched")).clicked() {
                    pick = Some(json!({ "file": null }));
                }
                for id in &objects {
                    if ui.selectable_label(watched && object == Some(*id), name_of(editor, *id)).clicked() {
                        pick = Some(json!({ "file": file, "object": id }));
                    }
                }
            });
            ui.ctx().accesskit_node_builder(combo.response.id, |node| node.set_label(tf("Watch Object: {name}", &[("name", &chosen)])));
            combo
                .response
                .on_hover_text(tl("The object whose script the graph follows: the nodes it runs, the links its flow takes and the values its pins read"));
            if let Some(params) = pick {
                editor.dispatch("script.debug.watch", &params, None);
            }
            let enabled = |editor: &Editor, id: &str| editor.registry.get(id).is_some_and(|c| (c.enabled)(&editor.session).is_ok());
            let step = ui.add_enabled(enabled(editor, "script.debug.step"), egui::Button::new(tl("Step to Next Node")).shortcut_text("F11"));
            if step.on_hover_text(tl("Stop at the next node the watched script runs")).clicked() {
                editor.dispatch("script.debug.step", &json!({}), None);
            }
            let go = ui.add_enabled(enabled(editor, "script.debug.continue"), egui::Button::new(tl("Continue")).shortcut_text("F5"));
            if go.on_hover_text(tl("Play on from where play stopped")).clicked() {
                editor.dispatch("script.debug.continue", &json!({}), None);
            }
            if objects.is_empty() {
                ui.label(egui::RichText::new(tl("No object runs this script.")).small().color(t.text_muted));
            } else if !traced {
                ui.label(egui::RichText::new(tl("This script was loaded without trace points; play again to watch it.")).small().color(t.text_muted));
            }
        });
        // Where play stopped, said as it changes.
        let line = ui.label(egui::RichText::new(&said).color(t.text));
        ui.ctx().accesskit_node_builder(line.id, |node| node.set_live(egui::accesskit::Live::Polite));
    });
}

/// Paints what a node did and whether it has a breakpoint: a dot on the title for a breakpoint, an
/// outline and a word under the card where play stopped, a fading outline for a node that just
/// ran. Returns what its name says of it.
pub(super) fn paint_node(painter: &egui::Painter, t: &Tokens, rect: Rect, node: u32, view: &GraphView) -> String {
    let Some(live) = view.debug.as_ref() else { return String::new() };
    let mut note = String::new();
    if live.view.breakpoints.contains(&node) {
        let at = pos2(rect.left() - 2.0, rect.top() - 2.0);
        painter.circle_filled(at, 7.0, t.error);
        painter.circle_stroke(at, 7.0, Stroke::new(1.5, t.surface));
        note.push_str(tl(", breakpoint"));
    }
    let stopped = live.view.stopped.is_some_and(|(at, _, _)| at == node);
    if stopped {
        painter.rect_stroke(rect.expand(3.0), theme::CARD_RADIUS, Stroke::new(3.0, t.warning), egui::StrokeKind::Outside);
        painter.text(rect.left_bottom() + vec2(2.0, 7.0), egui::Align2::LEFT_TOP, tl("Stopped here"), egui::FontId::proportional(12.0), t.warning);
        note.push_str(tl(", stopped here"));
    } else if let Some(ago) = live.view.ran.get(&node).filter(|ago| **ago < LIT) {
        let color = fade(t.status_running, *ago);
        painter.rect_stroke(rect.expand(2.0), theme::CARD_RADIUS, Stroke::new(2.5, color), egui::StrokeKind::Outside);
    }
    note
}

/// The colour of something lit `ago` seconds ago: full at first, gone after [`LIT`].
fn fade(color: Color32, ago: f64) -> Color32 {
    let left = (1.0 - ago / LIT).clamp(0.0, 1.0) as f32;
    color.gamma_multiply(0.35 + 0.65 * left)
}

/// How a flow link from node `from` to node `to` is drawn while its flow pulses: colour and width.
pub(super) fn link_style(view: &GraphView, from: u32, to: u32, t: &Tokens) -> Option<(Color32, f32)> {
    let live = view.debug.as_ref()?;
    let ago = *live.view.carried.get(&(from, to)).filter(|ago| **ago < LIT)?;
    Some((fade(t.status_running, ago), 4.5))
}

/// The value a pin read last, as shown: an input's own; an output's, as the first input linked to
/// it read it.
pub(super) fn pin_value<'a>(view: &'a GraphView, graph: &Graph, (node, pin, output): (u32, &str, bool)) -> Option<&'a str> {
    let live = view.debug.as_ref()?;
    let value = if output {
        graph.links_from(node, pin).find_map(|l| live.values.get(&(l.to.node, l.to.pin.to_string())))?
    } else {
        live.values.get(&(node, pin.to_owned()))?
    };
    Some(value.as_str())
}

fn shown(editor: &Editor, value: &Shown) -> String {
    let number = |v: f32| format!("{}", (f64::from(v) * 1000.0).round() / 1000.0);
    match value {
        Shown::Number(v) => number(*v),
        Shown::Vector([x, y, z]) => format!("({}, {}, {})", number(*x), number(*y), number(*z)),
        Shown::Whole(v) => v.to_string(),
        Shown::Bool(v) => tl(if *v { "true" } else { "false" }).to_owned(),
        Shown::Object(Some(id)) => editor.session.scene().name(*id).unwrap_or("Object").to_owned(),
        Shown::Object(None) => tl("none").to_owned(),
        Shown::Text(text) => format!("\u{201c}{text}\u{201d}"),
    }
}

/// Whether breakpoints can be set on this graph's nodes: a visual script saved to a file.
pub(super) fn can_break(view: &GraphView) -> bool {
    view.debug.is_some()
}

/// F9 on the focused `node`, one that runs: turns its breakpoint on or off.
pub(super) fn break_key(ui: &egui::Ui, view: &GraphView, node: u32, requests: &mut Requests) {
    if can_break(view) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F9)) {
        toggle(view, node, requests);
    }
}

/// Asks to turn the breakpoint on `node` on or off.
pub(super) fn toggle(view: &GraphView, node: u32, requests: &mut Requests) {
    let Some(live) = view.debug.as_ref() else { return };
    let on = !live.view.breakpoints.contains(&node);
    requests.run("script.debug.breakpoint.set", json!({ "file": live.file, "node": node, "on": on }));
}

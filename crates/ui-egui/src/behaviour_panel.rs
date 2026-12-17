//! A behaviour tree's own panel, left of its graph: its tree values (name, type, starting value, and
//! buttons that place Tree Value and Set Value nodes, and a list's nodes), and while the game plays, what the tree does
//! on one of the objects running it: each value now, with a key to the marks the canvas puts on each
//! node (running now, or what it gave the last time it ran). Edits go through `graph.*` commands, so
//! they undo like any other graph edit; the live view only reads.

use std::collections::HashMap;
use std::path::Path;

use bayleaf_core::StableId;
use bayleaf_engine::behaviour_tree::catalog::{LIST_KINDS, MAP_KINDS, VALUE_KINDS, VALUE_SHAPES, VALUE_TYPES};
use bayleaf_engine::graph::{Graph, Shape, VariableType};
use serde_json::{Value, json};

use crate::Editor;
use crate::i18n::{tf, tl};
use crate::theme::{self, ROW_HEIGHT, Tokens};

/// What one node of the tree did, as the canvas marks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    Running,
    Succeeded,
    Failed,
}

impl Mark {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Running => "Running",
            Self::Succeeded => "Succeeded",
            Self::Failed => "Failed",
        }
    }

    pub(crate) fn color(self, t: &Tokens) -> egui::Color32 {
        match self {
            Self::Running => t.status_running,
            Self::Succeeded => t.status_succeeded,
            Self::Failed => t.status_failed,
        }
    }
}

/// Names being typed, by the value they rename, and the object whose tree the live view follows.
#[derive(Default)]
pub(crate) struct TreePanel {
    renaming: HashMap<String, String>,
    object: Option<StableId>,
}

/// Draws the panel; `at` is where new nodes go on the canvas. Returns how each node is marked while
/// the game plays (empty otherwise).
pub(crate) fn show(editor: &mut Editor, ui: &mut egui::Ui, graph: &Graph, file: Option<&Path>, at: [f32; 2], panel: &mut TreePanel) -> HashMap<u32, Mark> {
    let t = theme::tokens(ui);
    let mut marks = HashMap::new();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(4.0);
        if editor.session.is_playing() {
            marks = live(editor, ui, t, file, panel);
            ui.add_space(theme::SECTION_GAP);
        }
        values(editor, ui, t, graph, at, panel);
    });
    marks
}

/// The tree's values: each with its name, type and starting value, and buttons that place its nodes.
fn values(editor: &mut Editor, ui: &mut egui::Ui, t: &Tokens, graph: &Graph, at: [f32; 2], panel: &mut TreePanel) {
    theme::headed(t, "Tree Values").show(ui, |ui| {
        if graph.variables.is_empty() {
            crate::hint::info(
                ui,
                tl("Tree Values"),
                tl("Numbers, whole numbers, true/false, vectors, objects, text and files, or lists of them or maps of them by text, that the tree keeps per object. Senses keep what they find in them, and scripts read and set them."),
            );
        }
        for variable in &graph.variables {
            ui.push_id(("tree value", &variable.name), |ui| {
                egui::Frame::new().fill(t.panel).corner_radius(theme::SECTION_RADIUS).inner_margin(egui::Margin::symmetric(6, 4)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), ROW_HEIGHT), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let holds = crate::script_panel::Holds::of(variable.ty, variable.shape, VariableType::Text);
                        let keys = [VariableType::Text];
                        if let Some(new) = crate::script_panel::holds_button_of(ui, t, holds, &variable.name, (&VALUE_TYPES, &VALUE_SHAPES, &keys)) {
                            editor.dispatch("graph.variable.set", &json!({ "name": variable.name, "type": new.ty, "shape": new.shape }), None);
                        }
                        let text = panel.renaming.entry(variable.name.clone()).or_insert_with(|| variable.name.clone());
                        let field = ui.add_sized([ui.available_width().max(40.0), ROW_HEIGHT - 4.0], egui::TextEdit::singleline(text));
                        ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(tf("Name of tree value {name}", &[("name", &variable.name.to_string())])));
                        if field.lost_focus() {
                            let typed = text.trim().to_owned();
                            if typed != variable.name {
                                editor.dispatch("graph.variable.set", &json!({ "name": variable.name, "rename": typed }), None);
                            }
                            panel.renaming.remove(&variable.name);
                        } else if !field.has_focus() {
                            *text = variable.name.clone();
                        }
                    });
                    ui.horizontal(|ui| {
                        crate::script_panel::row_label(ui, t, "Starts at");
                        let files = crate::script_panel::files_for(editor, variable.ty);
                        let holds = crate::script_panel::Holds::of(variable.ty, variable.shape, VariableType::Text);
                        let typing = format!("tree value start {}", variable.name);
                        let start = crate::script_panel::shaped_editor(ui, &mut panel.renaming, &typing, holds, &variable.start, &variable.name, &files);
                        if let Some(start) = start {
                            let key = format!("tree value start {} {}", variable.name, editor.gesture);
                            editor.dispatch("graph.variable.set", &json!({ "name": variable.name, "start": start }), Some(&key));
                        }
                    });
                    ui.horizontal(|ui| {
                        let [get, set] = VALUE_KINDS;
                        let read = ui.small_button(tl("Get")).on_hover_text(tl("Place a node that reads it"));
                        ui.ctx().accesskit_node_builder(read.id, |node| node.set_label(tf("Get {name}", &[("name", &variable.name.to_string())])));
                        if read.clicked() {
                            place(editor, get, at, &variable.name);
                        }
                        let write = ui.small_button(tl("Set")).on_hover_text(tl("Place a task that sets it"));
                        ui.ctx().accesskit_node_builder(write.id, |node| node.set_label(tf("Set {name}", &[("name", &variable.name.to_string())])));
                        if write.clicked() {
                            place(editor, set, at, &variable.name);
                        }
                        match variable.shape {
                            Shape::List => node_menu(editor, ui, at, &variable.name, &LIST_KINDS),
                            Shape::Map => node_menu(editor, ui, at, &variable.name, &MAP_KINDS),
                            Shape::Single => {}
                        }
                        let remove = ui.small_button(tl("Remove")).on_hover_text(tl("Its nodes stay, and say they name no value"));
                        ui.ctx().accesskit_node_builder(remove.id, |node| node.set_label(tf("Remove tree value {name}", &[("name", &variable.name.to_string())])));
                        if remove.clicked() {
                            editor.dispatch("graph.variable.remove", &json!({ "name": variable.name }), None);
                        }
                    });
                });
            });
            ui.add_space(theme::SECTION_GAP);
        }
        ui.menu_button(tl("Add Value"), |ui| {
            for ty in VALUE_TYPES {
                if ui.button(tl(ty.label())).clicked() {
                    let name = crate::script_panel::free_name(&stem(ty.label()), |n| graph.variable(n).is_some());
                    editor.dispatch("graph.variable.add", &json!({ "name": name, "type": ty }), None);
                    ui.close();
                }
            }
        });
    });
}

/// A name to start a new value of a type with: its label in camelCase (`Whole Number`: `wholeNumber`).
fn stem(label: &str) -> String {
    let mut out = String::new();
    for (i, word) in label.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).enumerate() {
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            if i == 0 {
                out.extend(first.to_lowercase());
            } else {
                out.extend(first.to_uppercase());
            }
            out.push_str(&chars.as_str().to_lowercase());
        }
    }
    if out.is_empty() { "value".to_owned() } else { out }
}

/// A menu of the nodes of `kinds` that work on the list or map value `name`: Place Node.
fn node_menu(editor: &mut Editor, ui: &mut egui::Ui, at: [f32; 2], name: &str, kinds: &[&str]) {
    use bayleaf_engine::behaviour_tree::CATALOG;
    let nodes = ui.menu_button(tl("Place Node"), |ui| {
        for def in CATALOG.nodes.iter().filter(|d| kinds.contains(&d.kind)) {
            if ui.button(tl(def.label)).on_hover_text(tl(def.description)).clicked() {
                place(editor, def.kind, at, name);
                ui.close();
            }
        }
    });
    let id = nodes.response.on_hover_text(tl("Place a node that works on it")).id;
    ui.ctx().accesskit_node_builder(id, |node| node.set_label(tf("Place a node for {name}", &[("name", name)])));
}

/// Adds a node of `kind` at `at` naming the value `name`; it takes the value's type from the name.
fn place(editor: &mut Editor, kind: &str, at: [f32; 2], name: &str) {
    if let Some(added) = editor.dispatch("graph.node.add", &json!({ "kind": kind, "position": at }), None) {
        editor.dispatch("graph.node.set", &json!({ "node": added["node"], "name": "name", "value": name }), None);
    }
}

/// While playing: which object's tree to follow, its values now, and the key to the canvas's marks.
fn live(editor: &mut Editor, ui: &mut egui::Ui, t: &Tokens, file: Option<&Path>, panel: &mut TreePanel) -> HashMap<u32, Mark> {
    let mut marks = HashMap::new();
    theme::headed(t, "While Playing").show(ui, |ui| {
        let objects = file.map(|f| editor.session.behaviour_objects(f)).unwrap_or_default();
        if objects.is_empty() {
            ui.label(
                egui::RichText::new(if file.is_some() {
                    tl("No object runs this tree. Give one a Behaviour Tree component that names this file.")
                } else {
                    tl("Save the tree and give an object a Behaviour Tree component to see it run.")
                })
                .color(t.text_muted),
            );
            return;
        }
        if panel.object.is_none_or(|o| !objects.contains(&o)) {
            panel.object = objects.first().copied();
        }
        let name_of = |id: StableId| editor.session.scene().name(id).unwrap_or("Object").to_owned();
        let chosen = panel.object.map(name_of).unwrap_or_default();
        ui.horizontal(|ui| {
            crate::script_panel::row_label(ui, t, "Object");
            let combo = egui::ComboBox::from_id_salt("tree object").selected_text(&chosen).width(ui.available_width()).show_ui(ui, |ui| {
                for id in &objects {
                    if ui.selectable_label(panel.object == Some(*id), name_of(*id)).clicked() {
                        panel.object = Some(*id);
                    }
                }
            });
            ui.ctx().accesskit_node_builder(combo.response.id, |node| node.set_label(tf("Object whose tree to follow: {name}", &[("name", &chosen)])));
        });
        let Some(report) = panel.object.and_then(|id| editor.session.behaviour_report(id)) else { return };
        for node in report["nodes"].as_array().into_iter().flatten() {
            let Some(id) = node["node"].as_u64().and_then(|n| u32::try_from(n).ok()) else { continue };
            let mark = if node["running"] == true {
                Mark::Running
            } else {
                match node["result"].as_str() {
                    Some("succeeded") => Mark::Succeeded,
                    Some("failed") => Mark::Failed,
                    _ => continue,
                }
            };
            marks.insert(id, mark);
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for mark in [Mark::Running, Mark::Succeeded, Mark::Failed] {
                let (swatch, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter().rect_stroke(swatch.shrink(1.0), 2.0, egui::Stroke::new(2.0, mark.color(t)), egui::StrokeKind::Inside);
                ui.label(egui::RichText::new(tl(mark.label())).small().color(mark.color(t)));
            }
        });
        ui.label(egui::RichText::new(tl("Each node shows what it does now, or what it gave the last time it ran.")).small().color(t.text_muted));
        if let Some(values) = report["values"].as_object().filter(|v| !v.is_empty()) {
            ui.add_space(4.0);
            egui::Grid::new("tree values now").num_columns(2).striped(true).show(ui, |ui| {
                for (name, value) in values {
                    ui.label(egui::RichText::new(name).color(t.text_muted));
                    ui.add(egui::Label::new(egui::RichText::new(shown(editor, value, report["types"][name].as_str())).color(t.text)).wrap());
                    ui.end_row();
                }
            });
        }
    });
    marks
}

/// A value as the panel shows it, by its type (as `behaviour.get` gives it: `text`,
/// `list:prefab`): an object by its name, a vector by its numbers, text as it is, a file by its
/// path, a list's items one after another, a map's keys each with its value.
pub(crate) fn shown(editor: &Editor, value: &Value, ty: Option<&str>) -> String {
    let typed = ty.and_then(VariableType::from_shaped_code);
    match (typed, value) {
        (Some((_, Shape::List, _)), Value::Array(items)) if items.is_empty() => tl("empty").to_owned(),
        (Some((ty, Shape::List, _)), Value::Array(items)) => items.iter().map(|item| one(editor, item, Some(ty))).collect::<Vec<_>>().join("; "),
        (Some((_, Shape::Map, _)), Value::Object(entries)) if entries.is_empty() => tl("empty").to_owned(),
        (Some((ty, Shape::Map, _)), Value::Object(entries)) => {
            entries.iter().map(|(key, item)| format!("{key}: {}", one(editor, item, Some(ty)))).collect::<Vec<_>>().join("; ")
        }
        (typed, value) => one(editor, value, typed.map(|(ty, _, _)| ty)),
    }
}

/// One value of `ty` (when known) as the panel shows it.
fn one(editor: &Editor, value: &Value, ty: Option<VariableType>) -> String {
    match value {
        Value::String(text) if ty.is_some_and(|ty| ty.stored() == VariableType::Text) => {
            if text.is_empty() && ty.is_some_and(VariableType::is_file) {
                tl("none").to_owned()
            } else {
                text.clone()
            }
        }
        Value::Null => tl("none").to_owned(),
        Value::String(id) => StableId::parse_hex(id).ok().and_then(|id| editor.session.scene().name(id)).map_or_else(|| id.clone(), str::to_owned),
        Value::Number(n) => n.as_f64().map_or_else(|| n.to_string(), |v| format!("{}", (v * 1000.0).round() / 1000.0)),
        Value::Array(items) => items.iter().map(|v| v.as_f64().map_or_else(String::new, |v| format!("{:.2}", v))).collect::<Vec<_>>().join(", "),
        Value::Bool(b) => tl(if *b { "true" } else { "false" }).to_owned(),
        Value::Object(_) => value.to_string(),
    }
}

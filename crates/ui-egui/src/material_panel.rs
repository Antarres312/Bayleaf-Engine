//! A material's own panel, left of its graph: its properties, the values each object (or a
//! variant) may set in place of the material's own. Each has a name, a type (number, vector,
//! colour or image), a default, a number's range and an image's map taken from the model, and a
//! button that places a Property node reading it. Everything changes through `graph.property.*`
//! and `graph.node.*` commands, so it undoes like any other graph edit.

use crate::i18n::{tf, tl};

use bayleaf_engine::graph::{Graph, ModelMap, Shape, VariableType};
use serde_json::{Value, json};

use crate::Editor;
use crate::drag_wrap::WrapDrag;
use crate::script_panel::{Holds, ScriptPanel, files_for, free_name, row_label, shaped_editor};
use crate::theme::{self, ROW_HEIGHT, Tokens};

/// Draws the panel; `at` is where new nodes go on the canvas.
pub(crate) fn show(editor: &mut Editor, ui: &mut egui::Ui, graph: &Graph, at: [f32; 2], panel: &mut ScriptPanel) {
    let t = theme::tokens(ui);
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(4.0);
        properties(editor, ui, t, graph, at, panel);
    });
}

/// The name a new property of `ty` starts with.
fn stem(ty: VariableType) -> &'static str {
    match ty {
        VariableType::Vector => "offset",
        VariableType::Color => "tint",
        VariableType::Image => "map",
        _ => "amount",
    }
}

fn properties(editor: &mut Editor, ui: &mut egui::Ui, t: &Tokens, graph: &Graph, at: [f32; 2], panel: &mut ScriptPanel) {
    theme::headed(t, "Properties").show(ui, |ui| {
        if graph.properties.is_empty() {
            crate::hint::info(
                ui,
                tl("Properties"),
                tl("Values each object or material variant may set in place of this material's own: numbers, vectors, colours and images."),
            );
        }
        for property in &graph.properties {
            ui.push_id(("material property", &property.name), |ui| {
                egui::Frame::new().fill(t.panel).corner_radius(theme::SECTION_RADIUS).inner_margin(egui::Margin::symmetric(6, 4)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), ROW_HEIGHT), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        type_menu(editor, ui, &property.name, property.ty);
                        let key = format!("material property {}", property.name);
                        let label = tf("Name of property {name}", &[("name", &property.name)]);
                        if let Some(typed) = crate::script_panel::name_field(ui, &mut panel.renaming, &key, &property.name, &label) {
                            editor.dispatch("graph.property.set", &json!({ "name": property.name, "rename": typed }), None);
                        }
                    });
                    // An image's default may be the model's own map, else a file.
                    if property.ty == VariableType::Image {
                        ui.horizontal(|ui| {
                            row_label(ui, t, "From model");
                            if let Some(map) = model_map_combo(ui, &property.name, property.from_model) {
                                editor.dispatch("graph.property.set", &json!({ "name": property.name, "fromModel": map }), None);
                            }
                        });
                    }
                    ui.horizontal(|ui| {
                        row_label(ui, t, if property.from_model.is_some() { "Without one" } else { "Default" });
                        let key = format!("material property default {}", property.name);
                        let holds = Holds::of(property.ty, Shape::Single, VariableType::Text);
                        if let Some(value) =
                            shaped_editor(ui, &mut panel.renaming, &key, holds, &property.default, &property.name, &files_for(editor, property.ty))
                        {
                            let key = format!("material property default {} {}", property.name, editor.gesture);
                            editor.dispatch("graph.property.set", &json!({ "name": property.name, "default": value }), Some(&key));
                        }
                    });
                    if property.ty == VariableType::Number {
                        range_row(editor, ui, t, &property.name, property.inspector.range);
                    }
                    ui.horizontal(|ui| {
                        let read = ui.small_button(tl("Get")).on_hover_text(tl("Place a node that reads it"));
                        ui.ctx().accesskit_node_builder(read.id, |node| node.set_label(tf("Get property {name}", &[("name", &property.name)])));
                        if read.clicked()
                            && let Some(added) = editor.dispatch("graph.node.add", &json!({ "kind": "property", "position": at }), None)
                        {
                            editor.dispatch("graph.node.set", &json!({ "node": added["node"], "name": "name", "value": property.name }), None);
                        }
                        let remove = ui.small_button(tl("Remove")).on_hover_text(tl("Its nodes stay and are marked until another property takes the name"));
                        ui.ctx().accesskit_node_builder(remove.id, |node| node.set_label(tf("Remove property {name}", &[("name", &property.name)])));
                        if remove.clicked() {
                            editor.dispatch("graph.property.remove", &json!({ "name": property.name }), None);
                        }
                    });
                });
            });
            ui.add_space(theme::SECTION_GAP);
        }
        ui.menu_button(tl("Add Property"), |ui| {
            for ty in bayleaf_engine::render::material::PROPERTY_TYPES {
                if ui.button(tl(ty.label())).clicked() {
                    let name = free_name(stem(ty), |n| graph.property(n).is_some());
                    editor.dispatch("graph.property.add", &json!({ "name": name, "type": ty }), None);
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text(tl("Declare a property: a value each object or material variant may set"));
    });
}

/// The button showing a property's type, whose menu changes it to another a material takes.
fn type_menu(editor: &mut Editor, ui: &mut egui::Ui, name: &str, current: VariableType) {
    let response = ui
        .menu_button(tl(current.label()), |ui| {
            for ty in bayleaf_engine::render::material::PROPERTY_TYPES {
                if ui.selectable_label(ty == current, tl(ty.label())).clicked() {
                    if ty != current {
                        editor.dispatch("graph.property.set", &json!({ "name": name, "type": ty }), None);
                    }
                    ui.close();
                }
            }
        })
        .response;
    let label = tf("{type}, the type of property {name}", &[("name", name), ("type", &tl(current.label()))]);
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(label));
}

/// The model's map an image property takes, or none. The new choice when it changed (`null` for
/// none).
fn model_map_combo(ui: &mut egui::Ui, name: &str, current: Option<ModelMap>) -> Option<Value> {
    let shown = |map: Option<ModelMap>| tl(map.map_or("None", ModelMap::label)).to_owned();
    let mut chosen = None;
    let response = craft_ui::ComboBox::from_id_salt(("from model", name))
        .width((ui.available_width() - 4.0).max(40.0))
        .truncate()
        .selected_text(shown(current))
        .show_ui(ui, |ui| {
            for map in std::iter::once(None).chain(ModelMap::ALL.into_iter().map(Some)) {
                if ui.selectable_label(map == current, shown(map)).clicked() && map != current {
                    chosen = Some(map.map_or(Value::Null, |m| json!(m)));
                }
            }
        })
        .response;
    let label = tf("From model of {name}: {map}", &[("name", name), ("map", &shown(current))]);
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(label));
    response.on_hover_text(tl("Take the image from the model's own material: each model, and each part of one, uses its own map"));
    chosen
}

/// A number property's range: off, or its least and most values, which the Inspector's slider
/// keeps to.
fn range_row(editor: &mut Editor, ui: &mut egui::Ui, t: &Tokens, name: &str, range: Option<[f64; 2]>) {
    ui.horizontal(|ui| {
        row_label(ui, t, "Range");
        let mut on = range.is_some();
        let toggle = ui.checkbox(&mut on, "");
        ui.ctx().accesskit_node_builder(toggle.id, |node| node.set_label(tf("Range of {name}", &[("name", name)])));
        let set = |editor: &mut Editor, range: Option<[f64; 2]>| {
            let inspector = match range {
                Some(range) => json!({ "range": range, "slider": true }),
                None => json!({}),
            };
            let key = format!("material property range {name} {}", editor.gesture);
            editor.dispatch("graph.property.set", &json!({ "name": name, "inspector": inspector }), Some(&key));
        };
        if toggle.changed() {
            set(editor, on.then_some([0.0, 1.0]));
            return;
        }
        let Some([mut low, mut high]) = range else { return };
        let width = ((ui.available_width() - 8.0) / 2.0).max(32.0);
        ui.spacing_mut().interact_size.x = 32.0;
        let from = ui.add_sized([width, ROW_HEIGHT - 4.0], egui::DragValue::new(&mut low).speed(0.05).max_decimals(3)).wrap_drag();
        ui.ctx().accesskit_node_builder(from.id, |node| node.set_label(tf("Least value of {name}", &[("name", name)])));
        let to = ui.add_sized([width, ROW_HEIGHT - 4.0], egui::DragValue::new(&mut high).speed(0.05).max_decimals(3)).wrap_drag();
        ui.ctx().accesskit_node_builder(to.id, |node| node.set_label(tf("Most value of {name}", &[("name", name)])));
        if (from.changed() || to.changed()) && low < high {
            set(editor, Some([low, high]));
        }
    });
}

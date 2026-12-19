//! The visual script's own panel, left of its graph: its variables (name, what each holds (a type,
//! one value or a list or map of them, changed from the pin-shaped button beside the name), starting value,
//! buttons that place their nodes), its properties (the Property nodes the Inspector shows per
//! object), its functions (inputs and outputs, and buttons that place their nodes), its events (the
//! values each brings, and buttons that place On Event and Trigger Event) and where Add Component lists it. Everything changes through `graph.*` commands, so
//! it undoes like any other graph edit.

use crate::i18n::tl;
use std::collections::HashMap;

use bayleaf_engine::graph::{Graph, Shape, VariableType};
use serde_json::{Value, json};

use crate::Editor;
use crate::drag_wrap::WrapDrag;
use crate::theme::{self, ROW_HEIGHT, Tokens};

/// Names being typed, by the variable they rename, until the field is left.
#[derive(Default)]
pub(crate) struct ScriptPanel {
    pub(crate) renaming: HashMap<String, String>,
    /// The menu path as typed while its field has focus, and why it was refused, if it was.
    menu: Option<(String, Option<String>)>,
    /// The base script as typed while its field has focus, and why it was refused, if it was.
    base: Option<(String, Option<String>)>,
    /// The component types a variable or a function's input or output may be of: the built-in
    /// components and the project's scripts, gathered as the panel is drawn.
    components: Vec<VariableType>,
}

/// Draws the panel; `at` is where new nodes go on the canvas.
pub(crate) fn show(editor: &mut Editor, ui: &mut egui::Ui, graph: &Graph, at: [f32; 2], panel: &mut ScriptPanel) {
    let t = theme::tokens(ui);
    panel.components = crate::graph_view::component_types(editor);
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(4.0);
        variables(editor, ui, t, graph, at, panel);
        ui.add_space(theme::SECTION_GAP);
        properties(editor, ui, t, graph, at, panel);
        ui.add_space(theme::SECTION_GAP);
        functions(editor, ui, t, graph, at, panel);
        ui.add_space(theme::SECTION_GAP);
        events(editor, ui, t, graph, at, panel);
        ui.add_space(theme::SECTION_GAP);
        script(editor, ui, t, graph, panel);
    });
}

/// The types other than components, which every value may be of.
fn plain_types() -> impl Iterator<Item = VariableType> {
    VariableType::ALL.into_iter().filter(|ty| !ty.is_component())
}

/// A Component menu: any component, then each of `components`. The one picked, if one was.
fn component_menu(ui: &mut egui::Ui, components: &[VariableType]) -> Option<VariableType> {
    let mut picked = None;
    ui.menu_button(tl("Component"), |ui| {
        for ty in std::iter::once(VariableType::Component(None)).chain(components.iter().copied()) {
            let label = if ty == VariableType::Component(None) { tl("Any Component") } else { tl(ty.label()) };
            if ui.button(label).clicked() {
                picked = Some(ty);
                ui.close();
            }
        }
    })
    .response
    .on_hover_text(tl("A component on an object: of any type, or of one type and the types derived from it"));
    picked
}

/// A name for a new variable or property that nothing uses yet: `stem`, `stem2`, …
pub(crate) fn free_name(stem: &str, taken: impl Fn(&str) -> bool) -> String {
    (1..).map(|n| if n == 1 { stem.to_owned() } else { format!("{stem}{n}") }).find(|name| !taken(name)).unwrap_or_else(|| stem.to_owned())
}

/// Adds a node of `kind` at `at` with its `name` setting, and selects nothing else.
fn place(editor: &mut Editor, kind: &str, at: [f32; 2], name: &str) {
    if let Some(added) = editor.dispatch("graph.node.add", &json!({ "kind": kind, "position": at }), None) {
        editor.dispatch("graph.node.set", &json!({ "node": added["node"], "name": "name", "value": name }), None);
    }
}

fn variables(editor: &mut Editor, ui: &mut egui::Ui, t: &Tokens, graph: &Graph, at: [f32; 2], panel: &mut ScriptPanel) {
    theme::headed(t, "Variables").show(ui, |ui| {
        if graph.variables.is_empty() {
            crate::hint::info(ui, tl("Variables"), tl("Numbers, whole numbers, vectors, true/false, text, objects and colours this script keeps, per object."));
        }
        for variable in &graph.variables {
            ui.push_id(("variable", &variable.name), |ui| {
                egui::Frame::new().fill(t.panel).corner_radius(theme::SECTION_RADIUS).inner_margin(egui::Margin::symmetric(6, 4)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    // The name across the row, then what it holds in fields of even width below, so
                    // nothing makes the row (and the panel) wider.
                    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), ROW_HEIGHT), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(new) = holds_button(ui, t, Holds::of(variable.ty, variable.shape, variable.key), &variable.name, &panel.components) {
                            let mut params = new.params();
                            params["name"] = json!(variable.name);
                            editor.dispatch("graph.variable.set", &params, None);
                        }
                        let text = panel.renaming.entry(variable.name.clone()).or_insert_with(|| variable.name.clone());
                        let field = ui.add_sized([ui.available_width().max(40.0), ROW_HEIGHT - 4.0], egui::TextEdit::singleline(text));
                        ui.ctx().accesskit_node_builder(field.id, |node| {
                            node.set_label(crate::i18n::tf("Name of variable {name}", &[("name", &variable.name.to_string())]))
                        });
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
                        row_label(ui, t, "Starts at");
                        let key = format!("variable {}", variable.name);
                        let files = files_for(editor, variable.ty);
                        if let Some(start) = shaped_editor(
                            ui,
                            &mut panel.renaming,
                            &key,
                            Holds::of(variable.ty, variable.shape, variable.key),
                            &variable.start,
                            &variable.name,
                            &files,
                        ) {
                            let key = format!("variable start {} {}", variable.name, editor.gesture);
                            editor.dispatch("graph.variable.set", &json!({ "name": variable.name, "start": start }), Some(&key));
                        }
                    });
                    ui.horizontal(|ui| {
                        if variable.shape.is_single() {
                            let [get, set] = bayleaf_engine::script::visual::VARIABLE_KINDS;
                            let read = ui.small_button(tl("Get")).on_hover_text(tl("Place a node that reads it"));
                            ui.ctx()
                                .accesskit_node_builder(read.id, |node| node.set_label(crate::i18n::tf("Get {name}", &[("name", &variable.name.to_string())])));
                            if read.clicked() {
                                place(editor, get, at, &variable.name);
                            }
                            let write = ui.small_button(tl("Set")).on_hover_text(tl("Place a node that sets it"));
                            ui.ctx().accesskit_node_builder(write.id, |node| {
                                node.set_label(crate::i18n::tf("Set {name}", &[("name", &variable.name.to_string())]))
                            });
                            if write.clicked() {
                                place(editor, set, at, &variable.name);
                            }
                        } else {
                            place_node_menu(editor, ui, at, &variable.name);
                        }
                        let remove = ui.small_button(tl("Remove")).on_hover_text(tl("Its nodes keep working, starting from zero"));
                        ui.ctx().accesskit_node_builder(remove.id, |node| {
                            node.set_label(crate::i18n::tf("Remove variable {name}", &[("name", &variable.name.to_string())]))
                        });
                        if remove.clicked() {
                            editor.dispatch("graph.variable.remove", &json!({ "name": variable.name }), None);
                        }
                    });
                });
            });
            ui.add_space(theme::SECTION_GAP);
        }
        ui.menu_button(tl("Add Variable"), |ui| {
            let mut picked = None;
            for ty in plain_types() {
                if ui.button(tl(ty.label())).clicked() {
                    picked = Some(ty);
                }
            }
            picked = component_menu(ui, &panel.components).or(picked);
            if let Some(ty) = picked {
                let stem = match ty {
                    VariableType::Number => "number",
                    VariableType::Vector => "vector",
                    VariableType::TrueFalse => "flag",
                    VariableType::WholeNumber => "whole",
                    VariableType::Text => "text",
                    VariableType::Object => "object",
                    VariableType::Color => "color",
                    VariableType::Prefab => "prefab",
                    VariableType::Sound => "sound",
                    VariableType::Material => "material",
                    VariableType::Data => "data",
                    VariableType::Image => "image",
                    VariableType::Component(_) => "component",
                };
                let name = free_name(stem, |n| graph.variable(n).is_some());
                editor.dispatch("graph.variable.add", &json!({ "name": name, "type": ty }), None);
                ui.close();
            }
        });
    });
}

/// The size of each of `count` fields sharing what is left of the row.
fn field_size(ui: &egui::Ui, count: usize) -> [f32; 2] {
    let gaps = ui.spacing().item_spacing.x * (count.saturating_sub(1) as f32);
    [((ui.available_width() - gaps - 1.0) / count as f32).floor().max(32.0), ROW_HEIGHT - 4.0]
}

/// An editor for a starting value of `ty`; a file's is chosen from `files` (the project's files of
/// its kind) or dropped from the Project panel. Returns the new value when it changed.
pub(crate) fn start_editor(ui: &mut egui::Ui, ty: VariableType, start: &Value, name: &str, files: &[String]) -> Option<Value> {
    // Fields are sized to the row here; the theme's least width for a control would wrap them.
    ui.spacing_mut().interact_size.x = 32.0;
    match ty {
        VariableType::Number => {
            let mut v = start.as_f64().unwrap_or(0.0);
            let field = ui.add_sized(field_size(ui, 1), egui::DragValue::new(&mut v).speed(0.05).max_decimals(3)).wrap_drag();
            ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(crate::i18n::tf("Start of {name}", &[("name", name)])));
            field.changed().then(|| json!(v))
        }
        VariableType::Vector => {
            let mut v: Vec<f64> = (0..3).map(|i| start[i].as_f64().unwrap_or(0.0)).collect();
            let mut changed = false;
            // Three fields sharing the row, so a vector never wraps or widens the panel.
            let size = field_size(ui, 3);
            for (i, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
                let field = ui.add_sized(size, egui::DragValue::new(&mut v[i]).speed(0.05).max_decimals(2)).wrap_drag();
                ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(crate::i18n::tf("Start of {name} {axis}", &[("name", name), ("axis", axis)])));
                changed |= field.changed();
            }
            changed.then(|| json!(v))
        }
        VariableType::TrueFalse => {
            let mut b = start.as_bool().unwrap_or(false);
            let field = ui.checkbox(&mut b, "");
            ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(crate::i18n::tf("Start of {name}", &[("name", name)])));
            field.changed().then(|| json!(b))
        }
        VariableType::WholeNumber => {
            let mut v = start.as_i64().and_then(|n| i32::try_from(n).ok()).unwrap_or(0);
            let field = ui.add_sized(field_size(ui, 1), crate::number::whole(&mut v, |d| d.speed(0.1))).wrap_drag();
            ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(crate::i18n::tf("Start of {name}", &[("name", name)])));
            field.changed().then(|| json!(v))
        }
        VariableType::Text => {
            let mut text = start.as_str().unwrap_or_default().to_owned();
            let field = ui.add(egui::TextEdit::singleline(&mut text).char_limit(bayleaf_engine::graph::MAX_TEXT).desired_width(ui.available_width()));
            ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(crate::i18n::tf("Start of {name}", &[("name", name)])));
            field.changed().then(|| json!(text))
        }
        // An object or component variable starts as none: it is set while the game plays.
        VariableType::Object | VariableType::Component(_) => {
            ui.label(egui::RichText::new(tl("none, until set in play")).color(theme::tokens(ui).text_muted));
            None
        }
        VariableType::Color => {
            let mut rgb: [f32; 3] = std::array::from_fn(|i| start[i].as_f64().unwrap_or(1.0) as f32);
            let field = ui.color_edit_button_rgb(&mut rgb);
            ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(crate::i18n::tf("Start of {name}", &[("name", name)])));
            field.changed().then(|| json!(rgb))
        }
        VariableType::Prefab | VariableType::Sound | VariableType::Material | VariableType::Data | VariableType::Image => {
            let chosen = start.as_str().unwrap_or_default();
            let fits = |path: &str| ty.fits(&json!(path));
            let (field, picked) = crate::value_editor::file_combo(ui, ("start file", name), chosen, files, fits, field_size(ui, 1)[0]);
            ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(crate::i18n::tf("Start of {name}", &[("name", name)])));
            picked.map(|path| json!(path))
        }
    }
}

/// The project's files a value of `ty` may name: its prefabs, sounds, materials or data files; none
/// for the types that are not files.
pub(crate) fn files_for(editor: &Editor, ty: VariableType) -> Vec<String> {
    match ty {
        VariableType::Prefab => editor.project.prefab_files(),
        VariableType::Sound => editor.project.sound_files(),
        VariableType::Material => editor.project.material_files(),
        VariableType::Data => editor.project.data_files(),
        VariableType::Image => editor.project.image_files(),
        _ => Vec::new(),
    }
}

/// The script's properties: values the Inspector sets per object, each with a name, a type and a
/// default edited here, and buttons that place a node reading it (**Get**) or setting it while the
/// game plays (**Set**). Add Property declares one of a type.
fn properties(editor: &mut Editor, ui: &mut egui::Ui, t: &Tokens, graph: &Graph, at: [f32; 2], panel: &mut ScriptPanel) {
    theme::headed(t, "Properties").show(ui, |ui| {
        if graph.properties.is_empty() {
            crate::hint::info(ui, tl("Properties"), tl("Values set per object in the Inspector: numbers, text, objects and more."));
        }
        for property in &graph.properties {
            ui.push_id(("property", &property.name), |ui| {
                egui::Frame::new().fill(t.panel).corner_radius(theme::SECTION_RADIUS).inner_margin(egui::Margin::symmetric(6, 4)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), ROW_HEIGHT), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(new) = holds_button(ui, t, Holds::of(property.ty, property.shape, property.key), &property.name, &[]) {
                            let mut params = new.params();
                            params["name"] = json!(property.name);
                            editor.dispatch("graph.property.set", &params, None);
                        }
                        let key = format!("property {}", property.name);
                        let label = crate::i18n::tf("Name of property {name}", &[("name", &property.name)]);
                        if let Some(typed) = name_field(ui, &mut panel.renaming, &key, &property.name, &label) {
                            editor.dispatch("graph.property.set", &json!({ "name": property.name, "rename": typed }), None);
                        }
                    });
                    ui.horizontal(|ui| {
                        row_label(ui, t, "Default");
                        let key = format!("property default {}", property.name);
                        if property.ty == VariableType::Object {
                            let note = if property.shape.is_single() {
                                "none; chosen per object in the Inspector"
                            } else {
                                "empty; filled per object in the Inspector"
                            };
                            ui.label(egui::RichText::new(tl(note)).color(t.text_muted));
                        } else if let Some(value) = shaped_editor(
                            ui,
                            &mut panel.renaming,
                            &key,
                            Holds::of(property.ty, property.shape, property.key),
                            &property.default,
                            &property.name,
                            &files_for(editor, property.ty),
                        ) {
                            let key = format!("property default {} {}", property.name, editor.gesture);
                            editor.dispatch("graph.property.set", &json!({ "name": property.name, "default": value }), Some(&key));
                        }
                    });
                    if let Some(options) = inspector_options(ui, t, graph, property, &editor.project.enum_files()) {
                        let key = format!("property inspector {} {}", property.name, editor.gesture);
                        editor.dispatch("graph.property.set", &json!({ "name": property.name, "inspector": options }), Some(&key));
                    }
                    ui.horizontal(|ui| {
                        if property.shape.is_single() {
                            let [get, set] = bayleaf_engine::script::visual::PROPERTY_KINDS;
                            let read = ui.small_button(tl("Get")).on_hover_text(tl("Place a node that reads it"));
                            ui.ctx()
                                .accesskit_node_builder(read.id, |node| node.set_label(crate::i18n::tf("Get property {name}", &[("name", &property.name)])));
                            if read.clicked() {
                                place(editor, get, at, &property.name);
                            }
                            let write = ui.small_button(tl("Set")).on_hover_text(tl("Place a node that sets it while the game plays"));
                            ui.ctx()
                                .accesskit_node_builder(write.id, |node| node.set_label(crate::i18n::tf("Set property {name}", &[("name", &property.name)])));
                            if write.clicked() {
                                place(editor, set, at, &property.name);
                            }
                        } else {
                            place_node_menu(editor, ui, at, &property.name);
                        }
                        let remove = ui.small_button(tl("Remove")).on_hover_text(tl("Its nodes stay and read zero where no object sets it"));
                        ui.ctx()
                            .accesskit_node_builder(remove.id, |node| node.set_label(crate::i18n::tf("Remove property {name}", &[("name", &property.name)])));
                        if remove.clicked() {
                            editor.dispatch("graph.property.remove", &json!({ "name": property.name }), None);
                        }
                    });
                });
            });
            ui.add_space(theme::SECTION_GAP);
        }
        ui.menu_button(tl("Add Property"), |ui| {
            for ty in plain_types() {
                if ui.button(tl(ty.label())).clicked() {
                    let stem = match ty {
                        VariableType::Number => "speed",
                        VariableType::WholeNumber => "count",
                        VariableType::TrueFalse => "enabled",
                        VariableType::Vector => "offset",
                        VariableType::Color => "tint",
                        VariableType::Text => "label",
                        VariableType::Object => "target",
                        VariableType::Prefab => "spawns",
                        VariableType::Sound => "sound",
                        VariableType::Material => "material",
                        VariableType::Data => "data",
                        VariableType::Image => "map",
                        // Not offered: properties do not hold components yet.
                        VariableType::Component(_) => "component",
                    };
                    let name = free_name(stem, |n| graph.property(n).is_some());
                    editor.dispatch("graph.property.add", &json!({ "name": name, "type": ty }), None);
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text(tl("Declare a property of a type: a value the Inspector sets per object"));
    });
}

/// Places a Function, Return or Call Function node of `function` at `at`, with its pins.
fn place_function(editor: &mut Editor, kind: &str, at: [f32; 2], function: &bayleaf_engine::graph::Function) {
    if let Some(added) = editor.dispatch("graph.node.add", &json!({ "kind": kind, "position": at }), None) {
        let node = added["node"].clone();
        editor.dispatch("graph.node.set", &json!({ "node": node, "name": "inputs", "value": bayleaf_engine::graph::param_pins(&function.inputs) }), None);
        editor.dispatch("graph.node.set", &json!({ "node": node, "name": "outputs", "value": bayleaf_engine::graph::param_pins(&function.outputs) }), None);
        editor.dispatch("graph.node.set", &json!({ "node": node, "name": "function", "value": function.name }), None);
    }
}

/// The script's functions: each one's name, its inputs and outputs with their types, and buttons
/// that place a Call Function node or remove it. Add Function declares one and places its Function
/// and Return nodes.
fn functions(editor: &mut Editor, ui: &mut egui::Ui, t: &Tokens, graph: &Graph, at: [f32; 2], panel: &mut ScriptPanel) {
    use bayleaf_engine::graph::{Function, Param};
    theme::headed(t, "Functions").show(ui, |ui| {
        if graph.functions.is_empty() {
            crate::hint::info(ui, tl("Functions"), tl("Actions this script runs from several places, with inputs and outputs."));
        }
        for function in &graph.functions {
            ui.push_id(("function", &function.name), |ui| {
                egui::Frame::new().fill(t.panel).corner_radius(theme::SECTION_RADIUS).inner_margin(egui::Margin::symmetric(6, 4)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let key = format!("function {}", function.name);
                    if let Some(typed) =
                        name_field(ui, &mut panel.renaming, &key, &function.name, &crate::i18n::tf("Name of function {name}", &[("name", &function.name)]))
                    {
                        editor.dispatch("graph.function.set", &json!({ "name": function.name, "rename": typed }), None);
                    }
                    for (side, params) in [("inputs", &function.inputs), ("outputs", &function.outputs)] {
                        ui.label(egui::RichText::new(tl(if side == "inputs" { "Inputs" } else { "Outputs" })).small().color(t.text_muted));
                        let mut changed: Option<Vec<Param>> = None;
                        for (index, param) in params.iter().enumerate() {
                            ui.push_id((side, index), |ui| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(ui.available_width(), ROW_HEIGHT),
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let remove = ui.small_button("×").on_hover_text(tl("Remove"));
                                        ui.ctx().accesskit_node_builder(remove.id, |node| {
                                            node.set_label(crate::i18n::tf(
                                                "Remove {name} from {function}",
                                                &[("name", &param.name), ("function", &function.name)],
                                            ))
                                        });
                                        if remove.clicked() {
                                            let mut kept = params.clone();
                                            kept.remove(index);
                                            changed = Some(kept);
                                        }
                                        if let Some(new) = holds_button(ui, t, Holds::of(param.ty, param.shape, param.key), &param.name, &panel.components) {
                                            let mut retyped = params.clone();
                                            (retyped[index].ty, retyped[index].shape, retyped[index].key) = (new.ty, new.shape, new.key);
                                            changed = Some(retyped);
                                        }
                                        let key = format!("function {} {side} {index}", function.name);
                                        let label = crate::i18n::tf("Name of {name} of {function}", &[("name", &param.name), ("function", &function.name)]);
                                        if let Some(typed) = name_field(ui, &mut panel.renaming, &key, &param.name, &label) {
                                            let mut renamed = params.clone();
                                            renamed[index].name = typed;
                                            changed = Some(renamed);
                                        }
                                    },
                                );
                            });
                        }
                        let add = if side == "inputs" { tl("Add Input") } else { tl("Add Output") };
                        ui.menu_button(add, |ui| {
                            let mut picked = None;
                            for ty in plain_types() {
                                if ui.button(tl(ty.label())).clicked() {
                                    picked = Some(ty);
                                }
                            }
                            picked = component_menu(ui, &panel.components).or(picked);
                            if let Some(ty) = picked {
                                let stem = if side == "inputs" { "input" } else { "output" };
                                let mut more = params.clone();
                                more.push(Param::new(free_name(stem, |n| params.iter().any(|p| p.name == n)), ty));
                                changed = Some(more);
                                ui.close();
                            }
                        });
                        if let Some(list) = changed {
                            editor.dispatch("graph.function.set", &json!({ "name": function.name, side: list }), None);
                        }
                    }
                    ui.horizontal(|ui| {
                        let call = ui.small_button(tl("Call")).on_hover_text(tl("Place a node that runs it"));
                        ui.ctx().accesskit_node_builder(call.id, |node| node.set_label(crate::i18n::tf("Call {name}", &[("name", &function.name)])));
                        if call.clicked() {
                            place_function(editor, "callFunction", at, function);
                        }
                        let remove = ui.small_button(tl("Remove")).on_hover_text(tl("Its nodes stay and say they name no function"));
                        ui.ctx()
                            .accesskit_node_builder(remove.id, |node| node.set_label(crate::i18n::tf("Remove function {name}", &[("name", &function.name)])));
                        if remove.clicked() {
                            editor.dispatch("graph.function.remove", &json!({ "name": function.name }), None);
                        }
                    });
                });
            });
            ui.add_space(theme::SECTION_GAP);
        }
        if ui.button(tl("Add Function")).on_hover_text(tl("Declare a function and place its Function and Return nodes")).clicked() {
            let name = free_name("function", |n| graph.function(n).is_some());
            if editor.dispatch("graph.function.add", &json!({ "name": name }), None).is_some() {
                let function = Function { name, inputs: Vec::new(), outputs: Vec::new() };
                place_function(editor, "functionStart", at, &function);
                place_function(editor, "functionReturn", [at[0] + 240.0, at[1]], &function);
            }
        }
    });
}

/// Places an On Event or Trigger Event node of the event `name` bringing `params` (`name:type`).
fn place_event(editor: &mut Editor, kind: &str, at: [f32; 2], name: &str, params: &Value) {
    if let Some(added) = editor.dispatch("graph.node.add", &json!({ "kind": kind, "position": at }), None) {
        let node = added["node"].clone();
        editor.dispatch("graph.node.set", &json!({ "node": node, "name": "params", "value": params }), None);
        editor.dispatch("graph.node.set", &json!({ "node": node, "name": "event", "value": name }), None);
    }
}

/// For another script's event: a Get Component naming the script, then each node of `kinds` for the
/// event, those with a component input linked to it.
fn place_component_event(editor: &mut Editor, at: [f32; 2], module: &str, script: &str, event: &bayleaf_engine::script::DeclaredEvent, kinds: &[&str]) {
    let path = editor.session.script_dir().join(module);
    // The properties Get Component shows as pins, as the Graph panel keeps them.
    let fields = bayleaf_engine::graph_drop::component_fields(&editor.script_info.properties(&path).unwrap_or_default());
    let Some(get) = editor.dispatch("graph.node.add", &json!({ "kind": "getComponent", "position": [at[0] - 260.0, at[1]] }), None) else { return };
    let get = get["node"].clone();
    editor.dispatch("graph.node.set", &json!({ "node": get, "name": "fields", "value": fields }), None);
    editor.dispatch("graph.node.set", &json!({ "node": get, "name": "component", "value": script }), None);
    for (row, kind) in kinds.iter().enumerate() {
        let position = [at[0], at[1] + row as f32 * 180.0];
        let Some(added) = editor.dispatch("graph.node.add", &json!({ "kind": kind, "position": position }), None) else { continue };
        let node = added["node"].clone();
        editor.dispatch("graph.node.set", &json!({ "node": node, "name": "params", "value": event.params }), None);
        editor.dispatch("graph.node.set", &json!({ "node": node, "name": "script", "value": script }), None);
        editor.dispatch("graph.node.set", &json!({ "node": node, "name": "event", "value": event.name }), None);
        if *kind != "componentEventStart" {
            editor.dispatch("graph.link.add", &json!({ "from": { "node": get, "pin": "component" }, "to": { "node": node, "pin": "component" } }), None);
        }
    }
}

/// The events other scripts of the project declare, by script: what a Trigger Event here can name.
fn project_events(editor: &mut Editor, graph: &Graph) -> Vec<(String, bayleaf_engine::script::DeclaredEvent)> {
    let base = editor.session.script_dir();
    let own = editor.session.graph().and_then(|g| g.path.clone());
    let mut found = Vec::new();
    for module in editor.project.script_files() {
        let path = base.join(&module);
        if own.as_deref().is_some_and(|own| own.ends_with(&module) || own == path) {
            continue;
        }
        for event in editor.script_info.events(&path) {
            if graph.event(&event.name).is_none() {
                found.push((module.clone(), event));
            }
        }
    }
    found
}

/// The script's events: each one's name, the values it brings, and buttons that place an On Event
/// (what runs when it is triggered here) or a Trigger Event node, or remove it. Events other scripts
/// of the project declare can be triggered from here too.
fn events(editor: &mut Editor, ui: &mut egui::Ui, t: &Tokens, graph: &Graph, at: [f32; 2], panel: &mut ScriptPanel) {
    use bayleaf_engine::graph::Param;
    theme::headed(t, "Events").show(ui, |ui| {
        if graph.events.is_empty() {
            crate::hint::info(ui, tl("Events"), tl("Named happenings with values that other scripts, the interface or this script trigger on an object."));
        }
        for event in &graph.events {
            ui.push_id(("event", &event.name), |ui| {
                egui::Frame::new().fill(t.panel).corner_radius(theme::SECTION_RADIUS).inner_margin(egui::Margin::symmetric(6, 4)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let key = format!("event {}", event.name);
                    if let Some(typed) =
                        name_field(ui, &mut panel.renaming, &key, &event.name, &crate::i18n::tf("Name of event {name}", &[("name", &event.name)]))
                    {
                        editor.dispatch("graph.event.set", &json!({ "name": event.name, "rename": typed }), None);
                    }
                    ui.label(egui::RichText::new(tl("Values")).small().color(t.text_muted));
                    let mut changed: Option<Vec<Param>> = None;
                    for (index, param) in event.params.iter().enumerate() {
                        ui.push_id(("value", index), |ui| {
                            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), ROW_HEIGHT), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let remove = ui.small_button("×").on_hover_text(tl("Remove"));
                                ui.ctx().accesskit_node_builder(remove.id, |node| {
                                    node.set_label(crate::i18n::tf("Remove {name} from {event}", &[("name", &param.name), ("event", &event.name)]))
                                });
                                if remove.clicked() {
                                    let mut kept = event.params.clone();
                                    kept.remove(index);
                                    changed = Some(kept);
                                }
                                if let Some(new) = holds_button(ui, t, Holds::of(param.ty, param.shape, param.key), &param.name, &[]) {
                                    let mut retyped = event.params.clone();
                                    (retyped[index].ty, retyped[index].shape, retyped[index].key) = (new.ty, new.shape, new.key);
                                    changed = Some(retyped);
                                }
                                let key = format!("event {} value {index}", event.name);
                                let label = crate::i18n::tf("Name of {name} of {event}", &[("name", &param.name), ("event", &event.name)]);
                                if let Some(typed) = name_field(ui, &mut panel.renaming, &key, &param.name, &label) {
                                    let mut renamed = event.params.clone();
                                    renamed[index].name = typed;
                                    changed = Some(renamed);
                                }
                            });
                        });
                    }
                    ui.menu_button(tl("Add Value"), |ui| {
                        for ty in plain_types() {
                            if ui.button(tl(ty.label())).clicked() {
                                let mut more = event.params.clone();
                                more.push(Param::new(free_name("value", |n| event.params.iter().any(|p| p.name == n)), ty));
                                changed = Some(more);
                                ui.close();
                            }
                        }
                    });
                    if let Some(list) = changed {
                        editor.dispatch("graph.event.set", &json!({ "name": event.name, "params": list }), None);
                    }
                    ui.horizontal(|ui| {
                        let pins = bayleaf_engine::graph::param_pins(&event.params);
                        let on = ui.small_button(tl("On Event")).on_hover_text(tl("Place the node that runs when it is triggered on this object"));
                        ui.ctx().accesskit_node_builder(on.id, |node| node.set_label(crate::i18n::tf("On {name}", &[("name", &event.name)])));
                        if on.clicked() {
                            place_event(editor, "eventStart", at, &event.name, &pins);
                        }
                        let trigger = ui.small_button(tl("Trigger")).on_hover_text(tl("Place a node that triggers it"));
                        ui.ctx().accesskit_node_builder(trigger.id, |node| node.set_label(crate::i18n::tf("Trigger {name}", &[("name", &event.name)])));
                        if trigger.clicked() {
                            place_event(editor, "triggerEvent", at, &event.name, &pins);
                        }
                        let remove = ui.small_button(tl("Remove")).on_hover_text(tl("Its nodes stay, and say which event they name"));
                        ui.ctx().accesskit_node_builder(remove.id, |node| node.set_label(crate::i18n::tf("Remove event {name}", &[("name", &event.name)])));
                        if remove.clicked() {
                            editor.dispatch("graph.event.remove", &json!({ "name": event.name }), None);
                        }
                    });
                });
            });
            ui.add_space(theme::SECTION_GAP);
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button(tl("Add Event")).on_hover_text(tl("Declare an event and place its On Event node")).clicked() {
                let name = free_name("Event", |n| graph.event(n).is_some());
                if editor.dispatch("graph.event.add", &json!({ "name": name }), None).is_some() {
                    place_event(editor, "eventStart", at, &name, &json!([]));
                }
            }
            // Events other scripts declare, to trigger on their objects.
            let others = project_events(editor, graph);
            ui.add_enabled_ui(!others.is_empty(), |ui| {
                ui.menu_button(tl("Other Scripts' Events"), |ui| {
                    for (module, event) in &others {
                        let script = bayleaf_engine::scene::components::ScriptRef { module: module.clone(), properties: Default::default() }.display_name();
                        ui.menu_button(format!("{} · {script}", event.name), |ui| {
                            if ui.button(tl("Trigger")).on_hover_text(tl("Place a Get Component for the script and a Trigger Component Event")).clicked() {
                                place_component_event(editor, at, module, &script, event, &["triggerComponentEvent"]);
                                ui.close();
                            }
                            if ui
                                .button(tl("Subscribe"))
                                .on_hover_text(tl("Place a Get Component for the script, Subscribe to Event, and On Component Event"))
                                .clicked()
                            {
                                place_component_event(editor, at, module, &script, event, &["subscribeEvent", "componentEventStart"]);
                                ui.close();
                            }
                        });
                    }
                })
                .response
                .on_disabled_hover_text(tl("No other script of the project declares an event"));
            });
        });
    });
}

/// What a variable, property, input or event value holds: its type, shape and a map's keys' type.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Holds {
    pub(crate) ty: VariableType,
    pub(crate) shape: Shape,
    pub(crate) key: VariableType,
}

impl Holds {
    pub(crate) fn of(ty: VariableType, shape: Shape, key: VariableType) -> Self {
        Self { ty, shape, key }
    }

    /// As `graph.*.set` takes it.
    fn params(self) -> Value {
        json!({ "type": self.ty, "shape": self.shape, "key": self.key })
    }
}

/// A list or map of the script dragged from this panel onto the canvas, by its name.
#[derive(Clone, Debug)]
pub(crate) struct DraggedCollection(pub(crate) String);

/// A menu of the nodes that work on the list or map `name`: Place Node. Each but Get List (or Get
/// Map) comes with a Get List (or Get Map) of it linked in, to its left, as one undo step
/// (`graph.node.fromFile` with `variable`).
fn place_node_menu(editor: &mut Editor, ui: &mut egui::Ui, at: [f32; 2], name: &str) {
    use bayleaf_engine::graph_drop::{Dropped, choices};
    let offered = editor.session.graph().map(|doc| choices(&editor.session, &doc.graph, &Dropped::Collection(name.to_owned())));
    let offered: Vec<(&'static str, Vec<&'static str>)> = offered.and_then(Result::ok).unwrap_or_default().iter().map(|c| (c.label, c.kinds())).collect();
    let nodes = ui.menu_button(tl("Place Node"), |ui| {
        for (index, (label, kinds)) in offered.iter().enumerate() {
            let def = bayleaf_engine::script::visual::CATALOG.nodes.iter().find(|d| kinds.first() == Some(&d.kind));
            let button = ui.button(tl(label));
            let button = match def {
                Some(def) => button.on_hover_text(tl(def.description)),
                None => button,
            };
            if button.clicked() {
                editor.dispatch("graph.node.fromFile", &json!({ "variable": name, "position": at, "choice": index }), None);
                ui.close();
            }
        }
    });
    let id = nodes.response.on_hover_text(tl("Place a node that works on it")).id;
    ui.ctx().accesskit_node_builder(id, |node| node.set_label(crate::i18n::tf("Place a node for {name}", &[("name", name)])));
    // Or dragged onto the canvas, where a menu offers the same at the pointer.
    let handle = ui.dnd_drag_source(ui.scope_id().with(("drag collection", name)), DraggedCollection(name.to_owned()), |ui| {
        ui.add(egui::Label::new(tl("Drag")).selectable(false).sense(egui::Sense::hover()))
    });
    let said = crate::i18n::tf("Drag {name} onto the graph", &[("name", name)]);
    ui.ctx().accesskit_node_builder(handle.response.id, |node| {
        node.set_role(egui::accesskit::Role::Button);
        node.set_label(said.clone());
    });
    handle.response.on_hover_text(tl("Drag it onto the canvas to place a node that works on it, with a Get node of it linked in"));
}

/// What a variable, property, input or event value holds, as a button beside its name: the pin it
/// has in the graph (its type's colour, in the shape of one value, a list or a map). It opens a menu
/// that changes the type, the kind (one value, a list or a map) and a map's keys' type (a menu of
/// its own), and stays open while choices are made. What it holds then, when something new is picked.
///
/// `components` are the component types it may hold besides the others (none: no components).
fn holds_button(ui: &mut egui::Ui, t: &Tokens, holds: Holds, name: &str, components: &[VariableType]) -> Option<Holds> {
    let any = (!components.is_empty()).then_some(VariableType::Component(None));
    let types: Vec<VariableType> = plain_types().chain(any).chain(components.iter().copied()).collect();
    holds_button_of(ui, t, holds, name, (&types, &Shape::ALL, &VariableType::KEYS))
}

/// [`holds_button`] offering only the types, shapes and map keys' types given (a behaviour tree's
/// values); with one keys' type it offers no choice of it.
pub(crate) fn holds_button_of(
    ui: &mut egui::Ui,
    t: &Tokens,
    holds: Holds,
    name: &str,
    (types, shapes, keys): (&[VariableType], &[Shape], &[VariableType]),
) -> Option<Holds> {
    let mut picked = None;
    let what = match holds.shape {
        Shape::Single => tl(holds.ty.label()),
        Shape::List => tl(holds.ty.list_label()),
        Shape::Map => tl(holds.ty.map_label(holds.key)),
    }
    .to_owned();
    let label = crate::i18n::tf("Type of {name}: {type}", &[("name", name), ("type", &what)]);
    let side = ROW_HEIGHT - 4.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click());
    let visuals = ui.style().interact(&response);
    ui.painter().rect(rect, 3.0, visuals.weak_bg_fill, visuals.bg_stroke, egui::StrokeKind::Inside);
    if response.has_focus() {
        ui.painter().rect_stroke(rect.expand(1.0), 3.0, egui::Stroke::new(2.0, t.focus), egui::StrokeKind::Outside);
    }
    let pin = holds.ty.pin(holds.shape, holds.key);
    crate::graph_view::paint_pin(ui.painter(), t, pin, rect.center(), side * 0.28, false);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    let response = response.on_hover_text(&what);
    egui::Popup::menu(&response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_min_width(160.0);
        let heading = |ui: &mut egui::Ui, text: &str| {
            ui.label(egui::RichText::new(tl(text)).small().color(t.text_muted));
        };
        heading(ui, "Type");
        for &other in types.iter().filter(|ty| !ty.is_component()) {
            if ui.selectable_label(other == holds.ty, tl(other.label())).clicked() {
                picked = Some(Holds { ty: other, ..holds });
            }
        }
        // Components in a menu of their own: any component, then each type.
        if types.iter().any(|ty| ty.is_component()) {
            let open = if holds.ty.is_component() { tl(holds.ty.label()) } else { tl("Component") };
            ui.menu_button(open, |ui| {
                for &other in types.iter().filter(|ty| ty.is_component()) {
                    let label = if other == VariableType::Component(None) { tl("Any Component") } else { tl(other.label()) };
                    if ui.selectable_label(other == holds.ty, label).clicked() {
                        picked = Some(Holds { ty: other, ..holds });
                    }
                }
            });
        }
        ui.separator();
        heading(ui, "Kind");
        for &other in shapes {
            if ui.selectable_label(other == holds.shape, tl(other.label())).on_hover_text(tl(shape_hint(other))).clicked() {
                picked = Some(Holds { shape: other, ..holds });
            }
        }
        // A map's keys' type, in a menu of its own so the menu stays short.
        if holds.shape == Shape::Map && keys.len() > 1 {
            ui.separator();
            ui.menu_button(crate::i18n::tf("Keys: {type}", &[("type", tl(holds.key.label()))]), |ui| {
                for &other in keys {
                    if ui.selectable_label(other == holds.key, tl(other.label())).clicked() {
                        picked = Some(Holds { key: other, ..holds });
                    }
                }
            });
        }
    });
    picked.filter(|p| *p != holds)
}

/// What each kind means, for its entry's hint.
fn shape_hint(shape: Shape) -> &'static str {
    match shape {
        Shape::Single => "One value",
        Shape::List => "Values in order, reached by place",
        Shape::Map => "Values reached by a key",
    }
}

/// Width of the labels before a value's fields (Starts at, Default), so the fields of a card
/// start in one column.
const ROW_LABEL_WIDTH: f32 = 62.0;

/// A row's label, at the left of [`ROW_LABEL_WIDTH`].
pub(crate) fn row_label(ui: &mut egui::Ui, t: &Tokens, label: &str) {
    ui.allocate_ui_with_layout(egui::vec2(ROW_LABEL_WIDTH, ROW_HEIGHT - 4.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_width(ROW_LABEL_WIDTH);
        ui.add(egui::Label::new(egui::RichText::new(tl(label)).color(t.text_muted)).truncate());
    });
}

/// A start or default of `holds`: one value's editor, or a list's items or a map's keys and values,
/// each with a button that takes it out, and one that adds another. A map's key is typed as text
/// (`3`, `true`, `1,2,3`) and kept only when it is a key of the map's keys' type. `key` keeps a map
/// key's typing apart from other fields. The new value when it changed.
pub(crate) fn shaped_editor(
    ui: &mut egui::Ui,
    renaming: &mut HashMap<String, String>,
    key: &str,
    holds: Holds,
    value: &Value,
    name: &str,
    files: &[String],
) -> Option<Value> {
    use bayleaf_engine::graph::MAX_ITEMS;
    let ty = holds.ty;
    match holds.shape {
        Shape::Single => start_editor(ui, ty, value, name, files),
        Shape::List => list_editor(ui, ty, value, name, files),
        Shape::Map => {
            let mut entries = value.as_object().cloned().unwrap_or_default();
            let mut changed = false;
            let mut gone = None;
            let mut renamed = None;
            ui.vertical(|ui| {
                for (i, (k, item)) in entries.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        let label = crate::i18n::tf("{name} under {key}", &[("name", name), ("key", k)]);
                        let key_label = crate::i18n::tf("Key {index} of {name}", &[("index", &i.to_string()), ("name", name)]);
                        ui.allocate_ui(egui::vec2(KEY_WIDTH, ROW_HEIGHT), |ui| {
                            if let Some(typed) = name_field(ui, renaming, &format!("{key} key {i}"), k, &key_label) {
                                renamed = Some((k.clone(), typed));
                            }
                        });
                        // The value in the room the key and × leave.
                        fitted(ui, BUTTON_ROOM, |ui| {
                            if let Some(new) = start_editor(ui, ty, item, &label, files) {
                                *item = new;
                                changed = true;
                            }
                        });
                        let remove = ui.small_button("×").on_hover_text(tl("Remove"));
                        ui.ctx().accesskit_node_builder(remove.id, |node| node.set_label(crate::i18n::tf("Remove {item}", &[("item", &label)])));
                        if remove.clicked() {
                            gone = Some(k.clone());
                        }
                    });
                }
                let fresh = holds.key.fresh_key(|k| entries.contains_key(k));
                let add = ui.add_enabled(entries.len() < MAX_ITEMS && fresh.is_some(), egui::Button::new(tl("Add Key")).small());
                ui.ctx().accesskit_node_builder(add.id, |node| node.set_label(crate::i18n::tf("Add a key to {name}", &[("name", name)])));
                if add.clicked()
                    && let Some(fresh) = fresh
                {
                    entries.insert(fresh, ty.zero());
                    changed = true;
                }
            });
            if let Some(k) = gone {
                entries.remove(&k);
                changed = true;
            }
            // A key renamed to one the map has already, or to no key of its type, stays as it was.
            if let Some((old, new)) = renamed.filter(|(old, new)| old != new && holds.key.fits_key(new) && !entries.contains_key(new))
                && let Some(item) = entries.remove(&old)
            {
                entries.insert(new, item);
                changed = true;
            }
            changed.then_some(Value::Object(entries))
        }
    }
}

/// A list of `ty`'s items, each with a button that takes it out, and one that adds another. The new
/// list when it changed.
pub(crate) fn list_editor(ui: &mut egui::Ui, ty: VariableType, value: &Value, name: &str, files: &[String]) -> Option<Value> {
    use bayleaf_engine::graph::MAX_ITEMS;
    let mut items = value.as_array().cloned().unwrap_or_default();
    let mut changed = false;
    let mut gone = None;
    ui.vertical(|ui| {
        for (i, item) in items.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let label = crate::i18n::tf("{name} item {index}", &[("name", name), ("index", &i.to_string())]);
                // The field in the room × leaves: a field as wide as the row with × after
                // it would widen the panel a little more every frame.
                fitted(ui, BUTTON_ROOM, |ui| {
                    if let Some(new) = start_editor(ui, ty, item, &label, files) {
                        *item = new;
                        changed = true;
                    }
                });
                let remove = ui.small_button("×").on_hover_text(tl("Remove"));
                ui.ctx().accesskit_node_builder(remove.id, |node| node.set_label(crate::i18n::tf("Remove {item}", &[("item", &label)])));
                if remove.clicked() {
                    gone = Some(i);
                }
            });
        }
        let add = ui.add_enabled(items.len() < MAX_ITEMS, egui::Button::new(tl("Add Item")).small());
        ui.ctx().accesskit_node_builder(add.id, |node| node.set_label(crate::i18n::tf("Add an item to {name}", &[("name", name)])));
        if add.clicked() {
            items.push(ty.zero());
            changed = true;
        }
    });
    if let Some(i) = gone {
        items.remove(i);
        changed = true;
    }
    changed.then_some(Value::Array(items))
}

/// How wide a map key's field is in the panel.
const KEY_WIDTH: f32 = 96.0;

/// The room a small button after a field takes, with the gap before it.
const BUTTON_ROOM: f32 = ROW_HEIGHT + 8.0;

/// Lays out `body` in the row's room less `after` (what follows it), clipped to that: a field that
/// asks for all the room it sees then never pushes what follows past the panel's edge, which would
/// widen a resizable panel a little more every frame.
fn fitted(ui: &mut egui::Ui, after: f32, body: impl FnOnce(&mut egui::Ui)) {
    let room = (ui.available_width() - after).max(40.0);
    ui.allocate_ui_with_layout(egui::vec2(room, ROW_HEIGHT), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_max_width(room);
        ui.set_clip_rect(ui.clip_rect().intersect(ui.max_rect()));
        body(ui);
    });
}

/// A name typed in place: what is typed stays until the field is left, then it is returned if it
/// changed. `key` keeps the typing apart from other fields.
pub(crate) fn name_field(ui: &mut egui::Ui, renaming: &mut HashMap<String, String>, key: &str, current: &str, label: &str) -> Option<String> {
    let text = renaming.entry(key.to_owned()).or_insert_with(|| current.to_owned());
    let field = ui.add_sized([ui.available_width().max(40.0), ROW_HEIGHT - 4.0], egui::TextEdit::singleline(text));
    ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(label));
    if field.lost_focus() {
        let typed = text.trim().to_owned();
        renaming.remove(key);
        return (typed != current && !typed.is_empty()).then_some(typed);
    }
    if !field.has_focus() {
        *text = current.to_owned();
    }
    None
}

/// Where Add Component lists the script: a path typed here (`graph.menu.set`). What is typed stays
/// while the field has focus, even when it does not read right yet (a trailing `/`).
fn script(editor: &mut Editor, ui: &mut egui::Ui, t: &Tokens, graph: &Graph, panel: &mut ScriptPanel) {
    theme::headed(t, "Script").show(ui, |ui| {
        ui.label(egui::RichText::new(tl("Menu path")).small().color(t.text_muted));
        let (text, problem) = panel.menu.get_or_insert_with(|| (graph.menu.clone(), None));
        let field = ui
            .add_sized([ui.available_width(), ROW_HEIGHT - 4.0], egui::TextEdit::singleline(text).hint_text(tl("Scripts/My Script")))
            .on_hover_text(tl("Folders, then the name: Light/Flicker. Empty: under Scripts."));
        ui.ctx().accesskit_node_builder(field.id, |n| n.set_label("Menu path in Add Component"));
        if field.changed() {
            let key = format!("menu path {}", editor.gesture);
            *problem = match editor.dispatch("graph.menu.set", &json!({ "path": text.as_str() }), Some(&key)) {
                Some(_) => None,
                None => Some(editor.status.clone()),
            };
        }
        if let Some(problem) = problem {
            ui.add(
                egui::Label::new(egui::RichText::new(crate::i18n::tf("Not set: {problem}", &[("problem", &problem.to_string())])).small().color(t.text)).wrap(),
            );
        }
        if !field.has_focus() && !field.changed() {
            panel.menu = None;
        }
        // The script it derives from (`graph.base.set`): its components are of that type too.
        ui.label(egui::RichText::new(tl("Base script")).small().color(t.text_muted));
        let (text, problem) = panel.base.get_or_insert_with(|| (graph.base.clone(), None));
        let field = ui
            .add_sized([ui.available_width(), ROW_HEIGHT - 4.0], egui::TextEdit::singleline(text).hint_text(tl("None")))
            .on_hover_text(tl("The script this one derives from, by name: its components go wherever that script's do. Empty: none."));
        ui.ctx().accesskit_node_builder(field.id, |n| n.set_label(tl("Base script")));
        if field.changed() {
            let key = format!("base script {}", editor.gesture);
            *problem = match editor.dispatch("graph.base.set", &json!({ "base": text.as_str() }), Some(&key)) {
                Some(_) => None,
                None => Some(editor.status.clone()),
            };
        }
        if let Some(problem) = problem {
            ui.add(
                egui::Label::new(egui::RichText::new(crate::i18n::tf("Not set: {problem}", &[("problem", &problem.to_string())])).small().color(t.text)).wrap(),
            );
        }
        if !field.has_focus() && !field.changed() {
            panel.base = None;
        }
    });
}

/// A text field that keeps what is typed while it has the keyboard, so a value the command tidies
/// (choices without empty lines) does not undo a keystroke. Returns the text when it changed.
fn kept_text(ui: &mut egui::Ui, current: &str, label: egui::Id, multiline: bool, salt: &str) -> Option<String> {
    let id = ui.make_persistent_id(("kept text", salt));
    let mut text = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_else(|| current.to_owned());
    let edit = if multiline { egui::TextEdit::multiline(&mut text).desired_rows(2) } else { egui::TextEdit::singleline(&mut text) };
    let response = ui.add(edit.id(id).desired_width(ui.available_width())).labelled_by(label);
    if response.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text.clone()));
    } else {
        ui.data_mut(|d| d.remove::<String>(id));
    }
    response.changed().then_some(text)
}

/// How a property shows in the Inspector: label, hint, group, read-only, range and slider (numbers),
/// choices (whole numbers and text, typed or from one of the project's `enums`) and a condition on
/// another property. Returns new options.
fn inspector_options(
    ui: &mut egui::Ui,
    t: &Tokens,
    graph: &Graph,
    property: &bayleaf_engine::graph::Property,
    enums: &[String],
) -> Option<bayleaf_engine::graph::PropertyOptions> {
    use crate::value_editor::row;
    let mut options = property.inspector.clone();
    let before = options.clone();
    let salt = |what: &str| format!("{} {what}", property.name);
    egui::CollapsingHeader::new(tl("How the Inspector shows it")).id_salt(("inspector options", &property.name)).default_open(false).show(ui, |ui| {
        row(ui, t, "Label", |ui, label, _| {
            if let Some(text) = kept_text(ui, &options.label, label, false, &salt("label")) {
                options.label = text;
            }
        });
        row(ui, t, "Hint", |ui, label, _| {
            if let Some(text) = kept_text(ui, &options.hint, label, false, &salt("hint")) {
                options.hint = text;
            }
        });
        row(ui, t, "Group", |ui, label, _| {
            if let Some(text) = kept_text(ui, &options.group, label, false, &salt("group")) {
                options.group = text.trim().to_owned();
            }
        });
        row(ui, t, "Read Only", |ui, label, _| {
            ui.checkbox(&mut options.read_only, "").labelled_by(label);
        });
        if matches!(property.ty, VariableType::Number | VariableType::WholeNumber) {
            row(ui, t, "Range", |ui, label, _| {
                let mut on = options.range.is_some();
                if ui.checkbox(&mut on, "").labelled_by(label).changed() {
                    options.range = on.then_some([0.0, 10.0]);
                    options.slider &= on;
                    options.overridable &= on;
                }
                if let Some(range) = options.range.as_mut() {
                    ui.add(egui::DragValue::new(&mut range[0]).speed(0.1).prefix(tl("from "))).wrap_drag().labelled_by(label);
                    ui.add(egui::DragValue::new(&mut range[1]).speed(0.1).prefix(tl("to "))).wrap_drag().labelled_by(label);
                }
            });
            if options.range.is_some() {
                row(ui, t, "Slider", |ui, label, _| {
                    ui.checkbox(&mut options.slider, "").labelled_by(label);
                });
                row(ui, t, "Overridable", |ui, label, _| {
                    ui.checkbox(&mut options.overridable, "")
                        .labelled_by(label)
                        .on_hover_text(tl("Dragging and the slider keep to the range, but a value typed in may go past it"));
                });
            }
        }
        if matches!(property.ty, VariableType::WholeNumber | VariableType::Text) {
            // One value may take its choices from an enum instead of typed ones; the two do not mix.
            if property.shape.is_single() {
                let mut from = Some(options.choices_from.clone()).filter(|p| !p.is_empty());
                if crate::data_editor::choices_from_row(ui, t, &mut from, enums, &salt("choices from")) {
                    options.choices_from = from.unwrap_or_default();
                    if !options.choices_from.is_empty() {
                        options.choices.clear();
                    }
                }
            }
            if options.choices_from.is_empty() {
                row(ui, t, "Choices", |ui, label, _| {
                    if let Some(text) = kept_text(ui, &options.choices.join("\n"), label, true, &salt("choices")) {
                        options.choices = text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect();
                    }
                });
                crate::hint::info(ui, tl("Choices"), tl("One per line: a whole number is chosen by its place (0 first), a text by its words."));
            }
        }
        show_when(ui, t, graph, property, &mut options);
    });
    (options != before).then_some(options)
}

/// Shown only while another property (a number, whole number, true/false or text) has a value.
fn show_when(ui: &mut egui::Ui, t: &Tokens, graph: &Graph, property: &bayleaf_engine::graph::Property, options: &mut bayleaf_engine::graph::PropertyOptions) {
    let others: Vec<&bayleaf_engine::graph::Property> = graph
        .properties
        .iter()
        .filter(|p| p.name != property.name && matches!(p.ty, VariableType::Number | VariableType::WholeNumber | VariableType::TrueFalse | VariableType::Text))
        .collect();
    if others.is_empty() {
        return;
    }
    crate::value_editor::row(ui, t, "Show When", |ui, label, width| {
        let current = options.show_if.as_ref().map(|(name, _)| name.clone());
        let shown = current.clone().unwrap_or_else(|| tl("Always").to_owned());
        craft_ui::ComboBox::from_id_salt(("show when", &property.name))
            .width((width * 0.5).max(60.0))
            .truncate()
            .selected_text(shown)
            .show_ui(ui, |ui| {
                if ui.selectable_label(current.is_none(), tl("Always")).clicked() {
                    options.show_if = None;
                }
                for other in &others {
                    if ui.selectable_label(current.as_deref() == Some(other.name.as_str()), other.name.as_str()).clicked() {
                        options.show_if = Some((other.name.clone(), other.ty.zero()));
                    }
                }
            })
            .response
            .labelled_by(label);
        let Some((name, value)) = options.show_if.as_mut() else { return };
        let Some(other) = others.iter().find(|p| p.name == *name) else { return };
        ui.label(egui::RichText::new(tl("is")).color(t.text_muted));
        match other.ty {
            VariableType::TrueFalse => {
                let mut on = value.as_bool().unwrap_or(false);
                if ui.checkbox(&mut on, "").labelled_by(label).changed() {
                    *value = Value::from(on);
                }
            }
            VariableType::Text => {
                let mut text = value.as_str().unwrap_or_default().to_owned();
                if ui.add(egui::TextEdit::singleline(&mut text).desired_width(ui.available_width())).labelled_by(label).changed() {
                    *value = Value::from(text);
                }
            }
            _ => {
                let mut number = value.as_f64().unwrap_or(0.0);
                let whole = other.ty == VariableType::WholeNumber;
                if ui
                    .add(crate::number::stepped(&mut number, if whole { 1.0 } else { 0.05 }, |d| {
                        d.speed(if whole { 0.1 } else { 0.05 }).max_decimals(if whole { 0 } else { 3 })
                    }))
                    .wrap_drag()
                    .labelled_by(label)
                    .changed()
                {
                    *value = if whole { Value::from(number.round() as i64) } else { Value::from(number) };
                }
            }
        }
    });
}

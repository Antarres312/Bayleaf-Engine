//! The Inspector for the nodes selected in the Graph panel: every setting of their kind, drawn from
//! the kind's description (numbers with their range and unit, colours, choices, the project's files
//! of the kinds a setting takes), with the same editors components use. With several nodes of one
//! kind selected, a change sets every one of them (`graph.nodes.set`, one undo step) and a setting
//! they differ in says so. Show in Graph brings the nodes back into view. Changes go through
//! `graph.*` commands only, so they undo like any other graph edit.

use bayleaf_engine::graph::{Catalog, Graph, NodeDef, SettingDef, SettingKind};
use serde_json::{Value, json};

use crate::Editor;
use crate::i18n::{tf, tl, tn};
use crate::theme::{self, Tokens};

/// What the Inspector shows in place of the selected objects: nodes of an open graph.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InspectedNodes {
    /// The open graph's id.
    pub graph: u64,
    pub nodes: Vec<u32>,
}

/// Keeps the Inspector with the Graph panel's selection after it changed in the graph `graph`:
/// the nodes selected now, or (with none) back to what it showed before.
pub(crate) fn follow(editor: &mut Editor, graph: u64, selected: &[u32]) {
    if selected.is_empty() {
        if editor.inspected_nodes.as_ref().is_some_and(|i| i.graph == graph) {
            editor.inspected_nodes = None;
        }
    } else {
        editor.inspected_nodes = Some(InspectedNodes { graph, nodes: selected.to_vec() });
    }
}

/// Draws the inspected nodes, when there are any still in their graph; false when there is
/// nothing to show, so the Inspector shows the objects instead.
pub(crate) fn show(editor: &mut Editor, ui: &mut egui::Ui) -> bool {
    let Some(inspected) = editor.inspected_nodes.clone() else { return false };
    let Some(doc) = editor.session.graph_by_id(inspected.graph).cloned() else {
        editor.inspected_nodes = None;
        return false;
    };
    let nodes: Vec<u32> = inspected.nodes.iter().copied().filter(|id| doc.graph.node(*id).is_some()).collect();
    let Some(catalog) = doc.catalog().filter(|_| !nodes.is_empty()) else {
        editor.inspected_nodes = None;
        return false;
    };
    if nodes != inspected.nodes {
        editor.inspected_nodes = Some(InspectedNodes { graph: inspected.graph, nodes: nodes.clone() });
    }
    let t = theme::tokens(ui);
    let defs: Vec<&'static NodeDef> = nodes.iter().filter_map(|id| doc.graph.node(*id)).filter_map(|n| catalog.def_of(n)).collect();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(4.0);
        let one_kind = defs.first().filter(|first| defs.len() == nodes.len() && defs.iter().all(|d| d.kind == first.kind)).copied();
        heading(editor, ui, t, catalog, one_kind, &nodes, inspected.graph);
        ui.add_space(theme::SECTION_GAP);
        match one_kind {
            Some(def) => settings(editor, ui, t, &doc.graph, def, &nodes),
            None => kinds_list(ui, t, &defs),
        }
    });
    true
}

/// The kind's name, how many nodes, what the kind does, the module that adds it, and the way back
/// to the nodes in their graph.
fn heading(editor: &mut Editor, ui: &mut egui::Ui, t: &Tokens, catalog: &Catalog, def: Option<&NodeDef>, nodes: &[u32], graph: u64) {
    let title = match (def, nodes) {
        (Some(def), [_]) => tl(def.label).to_owned(),
        (Some(def), _) => tf("{kind} × {n}", &[("kind", tl(def.label)), ("n", &nodes.len().to_string())]),
        (None, _) => tn(nodes.len() as u64, "1 node", "{n} nodes"),
    };
    ui.horizontal(|ui| {
        let label = ui.label(egui::RichText::new(title.as_str()).heading());
        label.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Heading, ui.is_enabled(), title.as_str()));
        if let Some(def) = def.filter(|d| !d.description.is_empty()) {
            crate::hint::info(ui, tl(def.label), tl(def.description));
        }
    });
    let what = match (def, nodes) {
        (Some(def), [id]) => tf("{category} node {id}", &[("category", tl(def.category)), ("id", &id.to_string())]),
        (Some(def), _) => tf("{category} nodes, set together", &[("category", tl(def.category))]),
        (None, _) => tl("Nodes of different kinds").to_owned(),
    };
    ui.label(egui::RichText::new(what).color(t.text_muted));
    if let Some(def) = def
        && let Some(module) = catalog.owner(def.kind).and_then(bayleaf_engine::modules::module)
    {
        ui.label(egui::RichText::new(tf("Added by the {module} module", &[("module", tl(module.name))])).color(t.text_muted));
    }
    if let Some(def) = def
        && let Some(module) = bayleaf_engine::modules::node_off_in(&editor.session, catalog, def.kind)
    {
        // Kept in the graph and reported, as the components of a module that is off are.
        let text = tf("The {module} module is off in this project: this node is kept but does nothing until it is on again.", &[("module", tl(module.name))]);
        ui.add(egui::Label::new(egui::RichText::new(text).color(t.warning)).wrap());
    }
    if let Some(def) = def
        && let Some(plugin) = catalog.owner(def.kind).and_then(|owner| editor.session.plugins().get(owner))
    {
        ui.label(egui::RichText::new(tf("Added by the plugin {plugin}", &[("plugin", plugin.name())])).color(t.text_muted));
        // The engine's own message: why it does nothing here (AA 16, known departure).
        if let Some(why) = bayleaf_engine::plugins::nodes::node_off(&editor.session, catalog, def.kind) {
            ui.add(egui::Label::new(egui::RichText::new(why).color(t.warning)).wrap());
        }
    }
    ui.add_space(4.0);
    let button = ui.button(tl("Show in Graph")).on_hover_text(tl("Select these nodes in the Graph panel and bring them into view"));
    if button.clicked() {
        show_in_graph(editor, graph, nodes);
    }
}

/// Selects `nodes` in the Graph panel of the graph `graph` and brings the first into view and focus.
pub(crate) fn show_in_graph(editor: &mut Editor, graph: u64, nodes: &[u32]) {
    crate::graph_view::use_graph(editor, graph);
    editor.graph_view.select(nodes);
    editor.show_panel(crate::dock::Panel::Graph(graph));
}

/// The kinds among nodes of more than one kind, with how many of each: settings are edited for
/// nodes of one kind at a time.
fn kinds_list(ui: &mut egui::Ui, t: &Tokens, defs: &[&NodeDef]) {
    let mut counts: Vec<(&NodeDef, usize)> = Vec::new();
    for def in defs {
        match counts.iter_mut().find(|(d, _)| d.kind == def.kind) {
            Some((_, n)) => *n += 1,
            None => counts.push((def, 1)),
        }
    }
    theme::headed(t, "Selected kinds").show(ui, |ui| {
        ui.add(egui::Label::new(egui::RichText::new(tl("Select nodes of one kind to edit their settings together.")).color(t.text_muted)).wrap());
        for (def, n) in counts {
            ui.label(tf("{kind}: {n}", &[("kind", tl(def.label)), ("n", &n.to_string())]));
        }
    });
}

/// Every shown setting of the nodes' kind `def`, each with the editor its description calls for.
fn settings(editor: &mut Editor, ui: &mut egui::Ui, t: &Tokens, graph: &Graph, def: &NodeDef, nodes: &[u32]) {
    let shown: Vec<&SettingDef> = def.settings.iter().filter(|s| s.shown()).collect();
    theme::headed(t, "Settings").show(ui, |ui| {
        if shown.is_empty() {
            ui.label(egui::RichText::new(tl("This kind of node has no settings.")).color(t.text_muted));
            return;
        }
        for setting in shown {
            let values: Vec<Value> = nodes.iter().map(|id| graph.value(*id, setting.name).cloned().unwrap_or_else(|| setting.default_value())).collect();
            let mixed = values.windows(2).any(|w| w[0] != w[1]);
            if let SettingKind::Stops(_) = setting.kind {
                stops_field(editor, ui, t, graph, setting, nodes, mixed);
                continue;
            }
            let current = values.into_iter().next().unwrap_or_else(|| setting.default_value());
            let shown = Shown { current, mixed };
            let edit = ui.push_id(("node setting", setting.name), |ui| {
                crate::value_editor::row(ui, t, setting.label, |ui, label, width| setting_field(editor, ui, setting, shown, label, width))
            });
            let Edit { value, ended } = edit.inner;
            if let Some(value) = value {
                // Typing or dragging in one field of the same nodes is one undo step until it ends.
                let key = format!("node inspector {} {} {nodes:?}", editor.gesture, setting.name);
                let params = if let [one] = nodes {
                    json!({ "node": one, "name": setting.name, "value": value })
                } else {
                    json!({ "nodes": nodes, "name": setting.name, "value": value })
                };
                let command = if nodes.len() == 1 { "graph.node.set" } else { "graph.nodes.set" };
                editor.dispatch(command, &params, Some(&key));
            }
            // A drag or typing that ended, changed in its last frame or not, closes its step.
            if ended {
                editor.gesture += 1;
            }
        }
    });
}

/// Colour stops: their name, then the editor across the Inspector's width (the first node's stops;
/// a change sets every selected node's).
fn stops_field(editor: &mut Editor, ui: &mut egui::Ui, t: &Tokens, graph: &Graph, setting: &SettingDef, nodes: &[u32], mixed: bool) {
    let Some(first) = nodes.first().copied() else { return };
    let name = tl(setting.label);
    let heading = if mixed { tf("{setting}: mixed values, showing the first node's", &[("setting", name)]) } else { name.to_owned() };
    ui.label(egui::RichText::new(heading).color(if mixed { t.text_muted } else { t.text }));
    let stops = bayleaf_render::material::stops_of(graph, first);
    let interpolation = graph
        .value(first, "interpolation")
        .and_then(Value::as_str)
        .and_then(|chosen| bayleaf_render::material::INTERPOLATIONS.iter().position(|c| *c == chosen))
        .unwrap_or(0);
    let sizes = crate::ramp_editor::IN_PANEL;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), crate::ramp_editor::height(sizes)), egui::Sense::hover());
    let id = ui.make_persistent_id(("inspector stops", setting.name));
    let edited = crate::ramp_editor::show(ui, rect, id, &stops, interpolation, sizes);
    if let Some(stops) = edited.stops {
        let value = bayleaf_engine::graph::stops_json(&stops);
        let key = format!("node inspector {} {} {nodes:?}", editor.gesture, setting.name);
        let (command, params) = if let [one] = nodes {
            ("graph.node.set", json!({ "node": one, "name": setting.name, "value": value }))
        } else {
            ("graph.nodes.set", json!({ "nodes": nodes, "name": setting.name, "value": value }))
        };
        editor.dispatch(command, &params, Some(&key));
    }
    if edited.ended {
        editor.gesture += 1;
    }
    ui.add_space(4.0);
}

/// What happened to a setting's field: its new value when it changed, and whether the gesture
/// that changes it is over (the next change is a step of its own).
#[derive(Default)]
struct Edit {
    value: Option<Value>,
    ended: bool,
}

/// What a setting's row shows: the first node's value, and whether the nodes differ in it.
struct Shown {
    current: Value,
    mixed: bool,
}

/// The editor for one setting showing `shown`, `width` wide and named by the row's `label`.
fn setting_field(editor: &Editor, ui: &mut egui::Ui, setting: &SettingDef, shown: Shown, label: egui::Id, width: f32) -> Edit {
    let t = theme::tokens(ui);
    let Shown { current, mixed } = shown;
    // Room after the field for the unit, and for a word saying the nodes differ.
    let after = if setting.unit.is_empty() { 0.0 } else { UNIT_WIDTH } + if mixed { MIXED_WIDTH } else { 0.0 };
    let field_width = (width - after).max(40.0);
    let name = tl(setting.label);
    let edit = match setting.kind {
        SettingKind::Float(default) => {
            let mut x = current.as_f64().unwrap_or(f64::from(default));
            let before = x;
            let response = match setting.range {
                Some([low, high]) => crate::value_editor::ranged_field(ui, field_width, &mut x, (f64::from(low), f64::from(high)), false, false),
                None => ui.add_sized([field_width, theme::ROW_HEIGHT], egui::DragValue::new(&mut x).speed(0.02).max_decimals(3)),
            };
            let response = response.labelled_by(label);
            name_field(ui, &response, name, mixed, None);
            let ended = response.drag_stopped() || response.lost_focus();
            Edit { value: (response.changed() && x != before && x.is_finite()).then(|| json!(x as f32)), ended }
        }
        SettingKind::Color(default) => {
            let mut value = if current.is_array() { current } else { json!(default) };
            let outcome = crate::value_editor::edit_color(ui, &mut value, label, field_width);
            Edit { value: outcome.changed.then_some(value), ended: outcome.ended }
        }
        SettingKind::Vec3(default) => {
            let mut value = if current.is_array() { current } else { json!(default) };
            let outcome = match &mut value {
                Value::Array(items) => crate::value_editor::edit_vector(ui, items, field_width),
                _ => crate::value_editor::Outcome::default(),
            };
            Edit { value: outcome.changed.then_some(value), ended: outcome.ended }
        }
        SettingKind::Choice(choices) => {
            let default = choices.first().copied().unwrap_or_default();
            let chosen = current.as_str().unwrap_or(default).to_owned();
            let shown = if mixed { tl("Mixed").to_owned() } else { chosen.clone() };
            let mut picked = None;
            let response = craft_ui::ComboBox::from_id_salt(("node setting choice", setting.name))
                .selected_text(shown.as_str())
                .width(field_width)
                .truncate()
                .show_ui(ui, |ui| {
                    for choice in choices {
                        if ui.selectable_label(!mixed && chosen == *choice, *choice).clicked() && (mixed || chosen != *choice) {
                            picked = Some(*choice);
                        }
                    }
                })
                .response;
            name_field(ui, &response, name, mixed, Some(&shown));
            Edit { value: picked.map(|choice| json!(choice)), ended: picked.is_some() }
        }
        SettingKind::Text(_) if !setting.files.is_empty() => {
            let chosen = if mixed { String::new() } else { current.as_str().unwrap_or_default().to_owned() };
            let files = editor.project.files_with(setting.files);
            let (response, picked) =
                crate::value_editor::file_combo(ui, ("node setting file", setting.name), &chosen, &files, |p| setting.takes_file(p), field_width);
            name_field(ui, &response, name, mixed, Some(&chosen));
            let dropped = crate::value_editor::file_drop(ui, &response, |p| setting.takes_file(p));
            let value = picked.or(dropped).map(|path| json!(path));
            Edit { ended: value.is_some(), value }
        }
        SettingKind::Text(default) | SettingKind::Name(default) => {
            let mut text = if mixed { String::new() } else { current.as_str().unwrap_or(default).to_owned() };
            let before = text.clone();
            let field = egui::TextEdit::singleline(&mut text).desired_width(field_width).hint_text(if mixed { tl("Mixed") } else { "" });
            let response = ui.add(field).labelled_by(label);
            name_field(ui, &response, name, mixed, None);
            Edit { value: (response.changed() && text != before).then(|| json!(text)), ended: response.lost_focus() }
        }
        SettingKind::Names | SettingKind::Points(_) | SettingKind::Stops(_) => Edit::default(),
    };
    if !setting.unit.is_empty() {
        ui.add_sized([UNIT_WIDTH, theme::ROW_HEIGHT], egui::Label::new(egui::RichText::new(tl(setting.unit)).color(t.text_muted)).truncate());
    }
    if mixed {
        ui.add_sized([MIXED_WIDTH, theme::ROW_HEIGHT], egui::Label::new(egui::RichText::new(tl("Mixed")).italics().color(t.text_muted)).truncate());
    }
    edit
}

/// Width kept after a number for its unit.
const UNIT_WIDTH: f32 = 36.0;
/// Width kept after a field for the word that says the nodes differ in it.
const MIXED_WIDTH: f32 = 44.0;

/// Names a setting's control by its label, says when the selected nodes differ in it, and gives
/// the `value` a control that does not say it itself (a choice, a file) shows.
fn name_field(ui: &egui::Ui, response: &egui::Response, name: &str, mixed: bool, value: Option<&str>) {
    let label = if mixed { tf("{setting}: mixed values", &[("setting", name)]) } else { name.to_owned() };
    let value = value.filter(|v| !mixed && !v.is_empty()).map(str::to_owned);
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label(label);
        if let Some(value) = value {
            node.set_value(value);
        }
    });
}

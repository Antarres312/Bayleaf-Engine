//! Plugins' editor parts (`bayleaf_engine::plugins::editor_parts`, `docs/plugins.md`): Inspector
//! cards, panels and Scene view tools a plugin describes as data. The engine fills a part's rows in
//! (`plugin.card.show`, `plugin.panel.show`), so what is drawn here is what agents read; this module
//! draws the rows with the editor's own controls and theme, and turns what the person does into
//! commands. A plugin's own words are shown as it gives them; the editor's own are translated.

use std::collections::HashMap;

use bayleaf_core::StableId;
use bayleaf_core::math::Vec2;
use bayleaf_engine::plugins::editor_parts;
use serde_json::{Map, Value, json};

use crate::Editor;
use crate::i18n::{tf, tl};
use crate::theme::{self, ROW_HEIGHT};
use crate::value_editor::{self, Outcome};

/// How long what a part shows is kept, in seconds, while the scene's structure and the part's
/// params stay the same; its plugin is then asked again (values change in play, and with moves).
const KEEP: f64 = 1.0;
/// Width of a plugin tool's options beside the palette, in points.
const OPTIONS_WIDTH: f32 = 250.0;

/// What the editor keeps of the plugins' parts between frames.
#[derive(Default)]
pub(crate) struct PartsState {
    /// Each panel's own fields, by its key ([`editor_parts::panel_key`]).
    panel_fields: HashMap<u64, Map<String, Value>>,
    /// Each tool's options, by its plugin and name.
    tool_options: HashMap<(String, String), Map<String, Value>>,
    /// What each card and panel showed last.
    shown: HashMap<String, Shown>,
}

struct Shown {
    params: Value,
    /// The component a card shows, as it was then (outside play).
    of: Value,
    structure: u64,
    at: f64,
    value: Value,
}

/// What `command` (a part's show command) answers with `params`, asked again only when the scene's
/// structure, the params or the component it shows (`of`) changed, or [`KEEP`] went by.
fn shown(editor: &mut Editor, key: String, command: &str, (params, of): (Value, Value), now: f64) -> Value {
    let structure = editor.session.scene().structure();
    if let Some(kept) = editor.parts.shown.get(&key)
        && kept.params == params
        && kept.of == of
        && kept.structure == structure
        && (0.0..KEEP).contains(&(now - kept.at))
    {
        return kept.value.clone();
    }
    let value = editor.registry.execute(&mut editor.session, command, &params).unwrap_or_else(|e| json!({"error": crate::i18n::failure(&e)}));
    editor.parts.shown.insert(key, Shown { params, of, structure, at: now, value: value.clone() });
    value
}

/// What the person did with a part's rows.
pub(crate) enum Ask {
    /// A field took a new value; `ended` when the edit is over (the next is another undo step).
    Field { field: String, value: Value, ended: bool },
    /// A button: run the plugin's command with these params.
    Run { command: String, params: Value },
    /// An item of a list that names an object: select it.
    Select(StableId),
}

/// What field rows choose from: the scene's objects and the project's files; and the object
/// selected, which a list marks.
pub(crate) struct Choices<'a> {
    pub objects: &'a [(StableId, String)],
    pub files: &'a [String],
    pub selected: Option<StableId>,
}

/// Draws `rows` (filled in by the engine) and gives what the person did, if anything.
pub(crate) fn rows(ui: &mut egui::Ui, rows: &Value, salt: &str, choices: &Choices) -> Option<Ask> {
    let mut ask = None;
    ui.push_id(salt, |ui| {
        for (index, row) in rows.as_array().into_iter().flatten().enumerate() {
            if let Some(asked) = one_row(ui, row, index, choices) {
                ask = Some(asked);
            }
        }
    });
    ask
}

fn text_of<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap_or_default()
}

fn one_row(ui: &mut egui::Ui, row: &Value, index: usize, choices: &Choices) -> Option<Ask> {
    let t = theme::tokens(ui);
    match text_of(row, "row") {
        "heading" => {
            ui.add_space(theme::GAP / 2.0);
            let heading = ui.add(egui::Label::new(egui::RichText::new(text_of(row, "text")).strong().color(t.text)).wrap());
            ui.ctx().accesskit_node_builder(heading.id, |node| node.set_role(egui::accesskit::Role::Heading));
            None
        }
        "help" => {
            ui.add(egui::Label::new(egui::RichText::new(text_of(row, "text")).small().color(t.text_muted)).wrap());
            None
        }
        "field" => field_row(ui, row, choices),
        "value" => {
            let label = text_of(row, "label");
            let shown = if row["unavailable"].is_string() { tl("Not available").to_owned() } else { value_text(&row["value"], text_of(row, "unit")) };
            value_editor::given_row(ui, t, label, |ui, _, width| {
                ui.allocate_ui_with_layout(egui::vec2(width, ROW_HEIGHT), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let value = ui.add(egui::Label::new(egui::RichText::new(&shown).color(t.text)).truncate());
                    // A text's name is its value: read as the row's label and the value together.
                    let name = format!("{label}: {shown}");
                    ui.ctx().accesskit_node_builder(value.id, |node| node.set_value(name));
                });
            });
            None
        }
        "list" => list_row(ui, row, choices),
        "button" => {
            let unavailable = row["unavailable"].as_str();
            let mut button = ui.add_enabled(unavailable.is_none(), egui::Button::new(text_of(row, "label")));
            if let Some(why) = unavailable {
                button = button.on_disabled_hover_text(why);
                ui.ctx().accesskit_node_builder(button.id, |node| node.set_description(why));
            }
            let hint = text_of(row, "hint");
            if !hint.is_empty() {
                button = button.on_hover_text(hint);
            }
            let command = text_of(row, "command").to_owned();
            button.clicked().then(|| Ask::Run { command, params: row["params"].clone() })
        }
        "section" => {
            let title = egui::RichText::new(text_of(row, "title")).strong();
            egui::CollapsingHeader::new(title)
                .id_salt(("plugin section", index))
                .default_open(row["closed"] != Value::Bool(true))
                .show(ui, |ui| rows(ui, &row["rows"], &format!("section {index}"), choices))
                .body_returned
                .flatten()
        }
        _ => None,
    }
}

/// A value as a value row shows it, with its unit.
pub(crate) fn value_text(value: &Value, unit: &str) -> String {
    let number = |n: f64| {
        let text = format!("{:.3}", n);
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    let text = match value {
        Value::Null => return tl("None").to_owned(),
        Value::Bool(b) => tl(if *b { "Yes" } else { "No" }).to_owned(),
        Value::Number(n) => n.as_f64().map_or_else(|| n.to_string(), number),
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().map(|i| i.as_f64().map_or_else(|| i.to_string(), number)).collect::<Vec<_>>().join(", "),
        Value::Object(_) => value.to_string(),
    };
    if unit.is_empty() {
        text
    } else if unit.chars().next().is_some_and(char::is_alphanumeric) {
        format!("{text} {unit}")
    } else {
        format!("{text}{unit}")
    }
}

fn list_row(ui: &mut egui::Ui, row: &Value, choices: &Choices) -> Option<Ask> {
    let t = theme::tokens(ui);
    let mut ask = None;
    let label = ui.add(egui::Label::new(egui::RichText::new(text_of(row, "label")).color(t.text_muted)));
    let items = row["items"].as_array().map_or(&[][..], Vec::as_slice);
    if items.is_empty() {
        let empty = match text_of(row, "empty") {
            _ if row["unavailable"].is_string() => tl("Not available"),
            "" => tl("Nothing listed"),
            given => given,
        };
        ui.add(egui::Label::new(egui::RichText::new(empty).small().color(t.text_muted)).wrap());
        return None;
    }
    ui.ctx().accesskit_node_builder(label.id, |node| node.set_role(egui::accesskit::Role::Heading));
    for item in items {
        let text = text_of(item, "text");
        let shown = match item["name"].as_str() {
            Some(name) if !text.is_empty() => format!("{name}: {text}"),
            Some(name) => name.to_owned(),
            None => text.to_owned(),
        };
        let object = item["object"].as_str().and_then(|h| StableId::parse_hex(h).ok());
        let response = match object {
            Some(id) => {
                let response = ui.add(egui::Button::selectable(choices.selected == Some(id), &shown).truncate());
                if response.clicked() {
                    ask = Some(Ask::Select(id));
                }
                response.on_hover_text(tl("Select this object"))
            }
            None => ui.add(egui::Label::new(egui::RichText::new(&shown).color(t.text)).wrap()),
        };
        if let Some(detail) = item["detail"].as_str() {
            response.on_hover_text(detail);
        }
    }
    ask
}

fn field_row(ui: &mut egui::Ui, row: &Value, choices: &Choices) -> Option<Ask> {
    let t = theme::tokens(ui);
    let field = text_of(row, "field").to_owned();
    let label = match text_of(row, "label") {
        "" => value_editor::title_case(&field),
        given => given.to_owned(),
    };
    let desc = &row["desc"];
    let mut value = row["value"].clone();
    let outcome = value_editor::given_row(ui, t, &label, |ui, label, width| field_control(ui, desc, &mut value, (&field, label, width), choices));
    outcome.changed.then(|| Ask::Field { field, value: kept_in_range(desc, value), ended: outcome.ended })
}

/// `value` within its field's range.
fn kept_in_range(desc: &Value, value: Value) -> Value {
    let (Some(n), true) = (value.as_f64(), matches!(desc["type"].as_str(), Some("number" | "whole"))) else { return value };
    let n = n.max(desc["min"].as_f64().unwrap_or(f64::MIN)).min(desc["max"].as_f64().unwrap_or(f64::MAX));
    if desc["type"] == "whole" { json!(n.round() as i64) } else { json!(n) }
}

/// The control of a field of `desc`'s type, editing `value`, named by `label`.
fn field_control(ui: &mut egui::Ui, desc: &Value, value: &mut Value, (salt, label, width): (&str, egui::Id, f32), choices: &Choices) -> Outcome {
    let hint = desc["hint"].as_str().unwrap_or_default();
    let with_hint = |response: egui::Response| if hint.is_empty() { response } else { response.on_hover_text(hint) };
    let outcome = |response: &egui::Response| Outcome { changed: response.changed(), ended: response.drag_stopped() || response.lost_focus() };
    match desc["type"].as_str().unwrap_or_default() {
        kind @ ("number" | "whole") => {
            let whole = kind == "whole";
            let mut n = value.as_f64().unwrap_or(0.0);
            let response = match (desc["min"].as_f64(), desc["max"].as_f64()) {
                (Some(low), Some(high)) => value_editor::ranged_field(ui, width, &mut n, (low, high), false, whole),
                _ => {
                    let drag = egui::DragValue::new(&mut n).speed(if whole { 1.0 } else { 0.02 }).max_decimals(if whole { 0 } else { 3 });
                    ui.add_sized([width, ROW_HEIGHT], drag)
                }
            };
            let response = with_hint(response.labelled_by(label));
            if response.changed() {
                *value = if whole { json!(n.round() as i64) } else { json!(n) };
            }
            outcome(&response)
        }
        "bool" => {
            let mut on = value.as_bool().unwrap_or(false);
            let response = with_hint(ui.checkbox(&mut on, "").labelled_by(label));
            *value = Value::Bool(on);
            Outcome { changed: response.changed(), ended: response.changed() }
        }
        "choice" => {
            let mut current = value.as_str().unwrap_or_default().to_owned();
            let names: Vec<&str> = desc["choices"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let chosen = value_editor::choose(ui, &mut current, &names, salt, label, width);
            *value = Value::String(current);
            chosen
        }
        "color" => value_editor::edit_color(ui, value, label, width),
        "object" => {
            let current = value.as_str().and_then(|h| StableId::parse_hex(h).ok());
            let shown = current.and_then(|id| choices.objects.iter().find(|(o, _)| *o == id)).map_or_else(|| tl("None").to_owned(), |(_, name)| name.clone());
            let mut picked = None;
            let response = craft_ui::ComboBox::from_id_salt(("plugin object", salt)).width(width).truncate().selected_text(shown).show_ui(ui, |ui| {
                if ui.selectable_label(current.is_none(), tl("None")).clicked() {
                    picked = Some(String::new());
                }
                for (id, name) in choices.objects {
                    if ui.selectable_label(current == Some(*id), name).clicked() {
                        picked = Some(id.to_hex());
                    }
                }
            });
            with_hint(response.response.labelled_by(label));
            match picked {
                Some(hex) => {
                    *value = Value::String(hex);
                    Outcome { changed: true, ended: true }
                }
                None => Outcome::default(),
            }
        }
        "file" => {
            let current = value.as_str().unwrap_or_default().to_owned();
            // Of the field's kinds only, when it names them.
            let kinds: Vec<String> = desc["files"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
            let takes = |path: &str| kinds.is_empty() || path.rsplit_once('.').is_some_and(|(_, e)| kinds.iter().any(|k| k.eq_ignore_ascii_case(e)));
            let (response, picked) = value_editor::file_combo(ui, ("plugin file", salt), &current, choices.files, takes, width);
            with_hint(response.labelled_by(label));
            match picked {
                Some(path) => {
                    *value = Value::String(path);
                    Outcome { changed: true, ended: true }
                }
                None => Outcome::default(),
            }
        }
        kind @ ("numbers" | "list") => match serde_json::from_value::<bayleaf_engine::plugin_api::manifest::FieldDesc>(desc.clone()) {
            Ok(field) if kind == "numbers" => value_editor::entries(ui, value, &field, label, width),
            Ok(field) => value_editor::edit_records(ui, value, &field, choices.files, label, width),
            Err(_) => Outcome::default(),
        },
        // Text, and two or three numbers (a pair, a vector), edited as the Inspector edits them.
        _ => value_editor::edit(ui, value, salt, label, width),
    }
}

/// Why a part shows nothing, or what went wrong reading it: the plugin does not run, or its refresh
/// failed.
fn problems(ui: &mut egui::Ui, shown: &Value) {
    let t = theme::tokens(ui);
    for (key, template) in [("failure", "This part's plugin does not run: {why}"), ("error", "Its values could not be read: {why}")] {
        if let Some(why) = shown[key].as_str() {
            ui.add(egui::Label::new(egui::RichText::new(tf(template, &[("why", why)])).small().color(t.warning)).wrap());
        }
    }
}

/// What the cards of the plugin components on object `id` that have one show, by component.
pub(crate) fn cards_shown(editor: &mut Editor, id: StableId, components: &[(&'static str, Value)], now: f64) -> HashMap<&'static str, Value> {
    let described: Vec<&(&'static str, Value)> = components.iter().filter(|(key, _)| editor_parts::card_of(&editor.session, key).is_some()).collect();
    // In play a component may change every frame, so there the plugin is asked only now and then.
    let playing = editor.session.is_playing();
    described
        .into_iter()
        .map(|(key, value)| {
            let params = json!({"id": id, "component": key});
            let of = if playing { Value::Null } else { value.clone() };
            let mut card = shown(editor, format!("card {id} {key}"), "plugin.card.show", (params, of), now);
            fields_now(&mut card["rows"], value);
            (*key, card)
        })
        .collect()
}

/// Puts the component's values as they are now in `rows`' fields: what the plugin answered may be
/// some moments old, and a field drawn at an old value would take every change from there.
fn fields_now(rows: &mut Value, component: &Value) {
    for row in rows.as_array_mut().into_iter().flatten() {
        if row["row"] == "section" {
            fields_now(&mut row["rows"], component);
        } else if row["row"] == "field"
            && let Some(value) = component.get(text_of(row, "field")).cloned()
        {
            row["value"] = value;
        }
    }
}

/// A plugin component's card body, from what the engine shows of it; gives what the person did.
pub(crate) fn card(ui: &mut egui::Ui, shown: &Value, choices: &Choices) -> Option<Ask> {
    problems(ui, shown);
    rows(ui, &shown["rows"], &format!("plugin card {}", text_of(shown, "component")), choices)
}

/// The panels of the project's plugins that are on, for the Window menu: each one's key and title.
pub(crate) fn panels(editor: &Editor) -> Vec<(u64, String)> {
    editor_parts::plugins_on(&editor.session)
        .into_iter()
        .flat_map(|(_, manifest)| manifest.ui.panels.iter().map(|p| (editor_parts::panel_key(&manifest.id, &p.name), p.title.clone())))
        .collect()
}

/// The title of the plugin panel kept as `key`, while its plugin is on.
pub(crate) fn panel_title(editor: &Editor, key: u64) -> Option<String> {
    editor_parts::panel_by_key(&editor.session, key).map(|(_, panel)| panel.title.clone())
}

/// A plugin's panel, kept in the layout as `key`.
pub(crate) fn show_panel(editor: &mut Editor, ui: &mut egui::Ui, key: u64) {
    let Some((plugin, panel)) = editor_parts::panel_by_key(&editor.session, key) else {
        crate::inspector::empty_state(
            ui,
            "This plugin's panel is not here",
            "The plugin that adds it is not in this project, or is turned off. Project Settings > Modules lists the project's plugins.",
        );
        return;
    };
    let (plugin_id, plugin_name, name, title, fields) =
        (plugin.entry.id.clone(), plugin.name().to_owned(), panel.name.clone(), panel.title.clone(), panel.fields.clone());
    let values = match editor.parts.panel_fields.get(&key) {
        Some(values) => values.clone(),
        None => editor_parts::checked_fields(&title, &fields, &Value::Null).unwrap_or_default(),
    };
    let now = ui.input(|i| i.time);
    let params = json!({"plugin": plugin_id, "panel": name, "fields": values});
    let shown = shown(editor, format!("panel {key}"), "plugin.panel.show", (params, Value::Null), now);
    let objects = scene_objects(editor);
    let files = editor.project.all_files();
    let choices = Choices { objects: &objects, files: &files, selected: editor.selected };
    let t = theme::tokens(ui);
    let ask = egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(tf("From the plugin {plugin}", &[("plugin", &plugin_name)])).small().color(t.text_muted));
            problems(ui, &shown);
            rows(ui, &shown["rows"], &format!("plugin panel {key}"), &choices)
        })
        .inner;
    match ask {
        Some(Ask::Field { field, value, .. }) => {
            let mut values = values;
            values.insert(field, value);
            // Kept only as the fields take it: a value they refuse leaves the fields as they were.
            if let Ok(checked) = editor_parts::checked_fields(&title, &fields, &Value::Object(values)) {
                editor.parts.panel_fields.insert(key, checked);
            }
        }
        Some(Ask::Run { command, params }) => run(editor, &command, &params),
        Some(Ask::Select(id)) => editor.select_only(Some(id)),
        None => {}
    }
}

/// Runs a part's button: what the plugin's command answers is asked for again.
pub(crate) fn run(editor: &mut Editor, command: &str, params: &Value) {
    editor.dispatch(command, params, None);
    editor.parts.shown.clear();
}

/// The scene's objects by name, for object fields.
pub(crate) fn scene_objects(editor: &Editor) -> Vec<(StableId, String)> {
    let scene = editor.session.scene();
    scene.world_matrices().into_iter().map(|(o, _)| (o, scene.name(o).unwrap_or_default().to_owned())).filter(|(_, n)| !n.is_empty()).collect()
}

/// A plugin's tool the palette offers now.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OfferedTool {
    pub plugin: String,
    pub plugin_name: String,
    pub name: String,
    pub label: String,
    pub hint: String,
    pub icon: String,
    pub hover: bool,
    /// Its events say where the pointer meets the surface of what is drawn.
    pub surface: bool,
}

impl OfferedTool {
    /// Whether it is the tool `(plugin, name)`.
    pub(crate) fn is(&self, (plugin, name): &(String, String)) -> bool {
        self.plugin == *plugin && self.name == *name
    }
}

/// The plugins' tools the palette offers now: outside play, those of running plugins, each needing
/// a component only while the selected object has it.
pub(crate) fn offered_tools(editor: &Editor) -> Vec<OfferedTool> {
    if editor.session.is_playing() {
        return Vec::new();
    }
    let scene = editor.session.scene();
    editor_parts::tools(&editor.session)
        .into_iter()
        .filter(|(plugin, tool)| {
            tool.component.is_empty() || editor.selected.is_some_and(|id| scene.has_component(id, &format!("{}.{}", plugin.entry.id, tool.component)))
        })
        .map(|(plugin, tool)| OfferedTool {
            plugin: plugin.entry.id.clone(),
            plugin_name: plugin.name().to_owned(),
            name: tool.name.clone(),
            label: tool.label.clone(),
            hint: tool.hint.clone(),
            icon: tool.icon.clone(),
            hover: tool.hover,
            surface: tool.surface,
        })
        .collect()
}

/// The plugin tool in use, if the palette's tool is one.
pub(crate) fn tool_in_use(view: &crate::scene_view::SceneView, editor: &Editor) -> Option<OfferedTool> {
    match crate::scene_tools::current(view, editor) {
        crate::scene_tools::Tool::Plugin(index) => offered_tools(editor).into_iter().nth(usize::from(index)),
        _ => None,
    }
}

/// The plugin tool in use in the Scene view; one put down in the middle of a press ends its undo
/// step.
pub(crate) fn tool_for_view(view: &mut crate::scene_view::SceneView, editor: &mut Editor) -> Option<OfferedTool> {
    let tool = tool_in_use(view, editor);
    if tool.is_none() && view.plugin_stroke.take().is_some() {
        editor.gesture += 1;
    }
    tool
}

/// The pointer and the keyboard over the Scene view while the plugin tool `tool` is in use, and
/// what it drew ([`tool_pointer`], [`paint`]).
pub(crate) fn use_tool(
    view: &mut crate::scene_view::SceneView,
    editor: &mut Editor,
    ui: &egui::Ui,
    (response, frame, projector): (&egui::Response, &bayleaf_render::Frame, &crate::gizmo::Projector),
    tool: Option<&OfferedTool>,
) {
    if let Some(tool) = tool {
        tool_pointer(view, editor, ui, response, frame, tool);
        paint(ui, editor, tool, projector, response.rect);
    }
}

/// A tool's options, as the person set them, else their defaults.
fn options_of(editor: &Editor, tool: &OfferedTool) -> Map<String, Value> {
    if let Some(kept) = editor.parts.tool_options.get(&(tool.plugin.clone(), tool.name.clone())) {
        return kept.clone();
    }
    editor_parts::tools(&editor.session)
        .into_iter()
        .find(|(p, t)| p.entry.id == tool.plugin && t.name == tool.name)
        .and_then(|(_, t)| editor_parts::checked_fields(&t.label, &t.options, &Value::Null).ok())
        .unwrap_or_default()
}

/// The pointer over the Scene view while a plugin's tool is in use: a press, the drag after it and
/// the release go to the tool's command as one undo step (`plugin.tool.apply`), with the ray under
/// the pointer and what it meets first in `frame` (and, for a tool that asks, where it meets the
/// surface of what `frame` draws and the way it faces there); moving with no button down goes too, for a tool
/// that asks (`plugin.tool.hover`). Enter, while the view has focus, presses and lets go in its
/// middle, for the keyboard.
fn tool_pointer(
    view: &mut crate::scene_view::SceneView,
    editor: &mut Editor,
    ui: &egui::Ui,
    response: &egui::Response,
    frame: &bayleaf_render::Frame,
    tool: &OfferedTool,
) {
    let event = |editor: &Editor, at: egui::Pos2| {
        let local = (at - response.rect.min) / response.rect.size();
        let ray = frame.camera.ray(Vec2::new(local.x * 2.0 - 1.0, 1.0 - local.y * 2.0));
        let origin = frame.camera.origin + ray.origin.as_dvec3();
        let hit = bayleaf_render::nearest_hit(&frame.items, ray).map(|(object, t)| {
            let point = origin + ray.direction.as_dvec3() * f64::from(t);
            json!({"point": point.to_array(), "object": object})
        });
        let surface = tool.surface.then(|| bayleaf_render::surface::surface_hit(&frame.items, ray, &|_| false)).flatten().map(|met| {
            let point = frame.camera.origin + met.point.as_dvec3();
            json!({"point": point.to_array(), "normal": met.normal.as_dvec3().normalize_or(bayleaf_core::math::DVec3::Y).to_array(), "object": met.object})
        });
        json!({
            "plugin": tool.plugin, "tool": tool.name, "ray": {"origin": origin.to_array(), "direction": ray.direction.as_dvec3().to_array()},
            "hit": hit, "surface": surface, "options": options_of(editor, tool), "selected": editor.selection(),
        })
    };
    let pointer = response.interact_pointer_pos().or_else(|| response.hover_pos());
    let (pressed, down) = ui.input(|i| (i.pointer.button_pressed(egui::PointerButton::Primary), i.pointer.button_down(egui::PointerButton::Primary)));
    let key = format!("plugin tool {}", editor.gesture);
    let send = |editor: &mut Editor, phase: &str, at: egui::Pos2| {
        let mut params = event(editor, at);
        params["phase"] = json!(phase);
        editor.dispatch("plugin.tool.apply", &params, Some(&key));
    };
    if let Some(at) = pointer.filter(|_| pressed && response.hovered() && view.plugin_stroke.is_none()) {
        view.plugin_stroke = Some(at);
        send(editor, "press", at);
    } else if let Some(last) = view.plugin_stroke {
        let at = pointer.unwrap_or(last);
        if down && at != last {
            view.plugin_stroke = Some(at);
            send(editor, "drag", at);
        } else if !down {
            view.plugin_stroke = None;
            send(editor, "release", at);
            editor.gesture += 1;
        }
    } else if tool.hover
        && let Some(at) = response.hover_pos()
        && view.plugin_hover != Some(at)
    {
        view.plugin_hover = Some(at);
        let params = event(editor, at);
        let _ = editor.registry.execute(&mut editor.session, "plugin.tool.hover", &params);
    }
    if response.has_focus() && view.plugin_stroke.is_none() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        let middle = response.rect.center();
        send(editor, "press", middle);
        send(editor, "release", middle);
        editor.gesture += 1;
        view.say(tf("{tool} used in the middle of the view", &[("tool", &tool.label)]), ui.input(|i| i.time));
    }
}

/// What the plugin tool in use drew with its last event, painted over the view.
fn paint(ui: &egui::Ui, editor: &Editor, tool: &OfferedTool, projector: &crate::gizmo::Projector, clip: egui::Rect) {
    if let Some(drawing) = editor_parts::tool_drawing(&editor.session).filter(|d| d.plugin == tool.plugin && d.tool == tool.name) {
        crate::script_drawings::paint(ui, &drawing.shapes, projector, clip, crate::script_drawings::Drawer::Tool);
    }
}

/// The plugin tool in use's options, in a box beside the palette (`palette`), inside `view`.
pub(crate) fn tool_options(ui: &mut egui::Ui, scene_view: &crate::scene_view::SceneView, editor: &mut Editor, view: egui::Rect, palette: egui::Rect) {
    let Some(tool) = tool_in_use(scene_view, editor) else { return };
    let tool = &tool;
    let Some(desc) = editor_parts::tools(&editor.session).into_iter().find(|(p, t)| p.entry.id == tool.plugin && t.name == tool.name).map(|(_, t)| t.clone())
    else {
        return;
    };
    let options = options_of(editor, tool);
    let shown = editor_parts::tool_rows_shown(&tool.plugin, &desc, &options);
    let gap = crate::scene_tools::MARGIN;
    // Beside the palette, on the side towards the middle of the view.
    let at = if palette.width() <= palette.height() {
        let x = if palette.center().x < view.center().x { palette.right() + gap } else { palette.left() - gap - OPTIONS_WIDTH };
        egui::pos2(x, palette.top())
    } else {
        let x = palette.left().min(view.right() - OPTIONS_WIDTH - gap);
        if palette.center().y < view.center().y { egui::pos2(x, palette.bottom() + gap) } else { egui::pos2(x, palette.top() - gap) }
    };
    let pivot = if palette.width() > palette.height() && palette.center().y >= view.center().y { egui::Align2::LEFT_BOTTOM } else { egui::Align2::LEFT_TOP };
    let t = theme::tokens(ui);
    let objects = scene_objects(editor);
    let files = editor.project.all_files();
    let choices = Choices { objects: &objects, files: &files, selected: editor.selected };
    let ask = egui::Area::new(egui::Id::unique("plugin tool options").with((&tool.plugin, &tool.name)))
        .order(egui::Order::Middle)
        .pivot(pivot)
        .fixed_pos(at)
        .constrain_to(view)
        .show(ui.ctx(), |ui| {
            egui::Frame::new().fill(t.panel).stroke(egui::Stroke::new(1.0, t.divider)).corner_radius(theme::RADIUS).inner_margin(8.0).show(ui, |ui| {
                ui.set_width(OPTIONS_WIDTH - 16.0);
                let title = ui.label(egui::RichText::new(&tool.label).strong().color(t.text));
                ui.ctx().accesskit_node_builder(title.id, |node| node.set_role(egui::accesskit::Role::Heading));
                rows(ui, &shown, &format!("plugin tool {} {}", tool.plugin, tool.name), &choices)
            })
        })
        .inner
        .inner;
    match ask {
        Some(Ask::Field { field, value, .. }) => {
            let mut options = options;
            options.insert(field, value);
            if let Ok(checked) = editor_parts::checked_fields(&desc.label, &desc.options, &Value::Object(options)) {
                editor.parts.tool_options.insert((tool.plugin.clone(), tool.name.clone()), checked);
            }
        }
        Some(Ask::Run { command, params }) => run(editor, &command, &params),
        Some(Ask::Select(id)) => editor.select_only(Some(id)),
        None => {}
    }
}

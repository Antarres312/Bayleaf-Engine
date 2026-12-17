//! Editor parts a plugin adds, described as data in its manifest (`"ui"`, `docs/plugins.md`): cards
//! that the Inspector shows for its components in place of their plain field lists, panels the
//! Window menu opens, and tools of the Scene view's tool palette. The editor draws them with its own
//! controls, so they follow its theme, keyboard use and accessibility; a plugin never draws itself.
//! Everything a part does is a command, so the command line and agents reach it too.
//!
//! A part is made of [`Row`]s: headings, help text, fields (a component's, or the part's own), values
//! and lists read from what a plugin command answers, buttons that run the plugin's commands, and
//! sections that fold rows away. A tool's command gets the pointer's events in the Scene view as a
//! [`ToolEvent`] and may answer shapes to draw ([`Draw`]).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::manifest::{ComponentDesc, FieldDesc};

/// The names of the editor's own icons a tool may show (`"icon"`).
pub const ICONS: &[&str] =
    &["move", "rotate", "scale", "bounds", "collider", "paint", "erase", "pick", "sculpt", "paintGround", "spline", "scatter", "brush", "place", "spin"];

/// Most cards, panels and tools a plugin adds, rows in one part (sections' rows counted), and
/// sections inside sections.
const MAX_PARTS: usize = 16;
const MAX_ROWS: usize = 128;
const MAX_DEPTH: usize = 3;
/// Longest text of a part (a title, a label, help).
const MAX_TEXT: usize = 800;

/// What a manifest's `"ui"` holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EditorParts {
    /// Inspector cards for the plugin's components.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cards: Vec<CardDesc>,
    /// Panels the Window menu opens.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub panels: Vec<PanelDesc>,
    /// Tools of the Scene view's tool palette.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolDesc>,
}

/// The card of one of the plugin's components: its rows in place of a row for each field.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CardDesc {
    /// The component's name within the plugin.
    pub component: String,
    /// A command that changes nothing, run with `{id}` (the object) whose answer `value` and
    /// `list` rows read; none when empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub refresh: String,
    pub rows: Vec<Row>,
}

/// A panel: its own fields (the params its buttons and its refresh get) and rows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PanelDesc {
    /// Its name within the plugin.
    pub name: String,
    /// Its tab's title and its name in the Window menu.
    pub title: String,
    /// A command that changes nothing, run with the fields' values, whose answer `value` and
    /// `list` rows read; none when empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub refresh: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldDesc>,
    pub rows: Vec<Row>,
}

/// A tool of the Scene view: the pointer's events over the view go to its command.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolDesc {
    /// Its name within the plugin.
    pub name: String,
    /// Its name on the palette.
    pub label: String,
    /// One of [`ICONS`].
    pub icon: String,
    /// How to use it, said on hover.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hint: String,
    /// The command each event of the pointer runs with a [`ToolEvent`]: a press, the drag after it
    /// and the release, which are one undo step together.
    pub command: String,
    /// The palette offers it only while the selected object has this component of the plugin;
    /// always when empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub component: String,
    /// The command also gets the pointer moving over the view with no button down (`hover`), to
    /// draw where the tool would act; it may change nothing then.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hover: bool,
    /// The command also gets where the ray under the pointer meets the scene's surfaces (the
    /// triangles of models, terrains and plugins' meshes), with the way the surface faces there
    /// ([`ToolEvent::surface`]): for brushes that work on the ground.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub surface: bool,
    /// Its options, sent with each event.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<FieldDesc>,
    /// How its options are laid out; a field row for each when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<Row>,
}

/// One row of a part.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "row", rename_all = "camelCase", deny_unknown_fields)]
pub enum Row {
    /// A title over the rows after it.
    Heading { text: String },
    /// A line of help.
    Help { text: String },
    /// A field: of the component on a card, else of the panel's fields or the tool's options.
    Field {
        field: String,
        /// Its label; the field's name in words when empty.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        label: String,
    },
    /// A value read from the refresh command's answer at `from` (keys joined by dots).
    Value {
        label: String,
        from: String,
        /// Written after the value (`°`, `m/s`).
        #[serde(default, skip_serializing_if = "String::is_empty")]
        unit: String,
    },
    /// A list read from the answer at `from`: each item a text, or `{text, object?, detail?}`;
    /// an item that names an object selects it when chosen.
    List {
        label: String,
        from: String,
        /// Said when the list is empty.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        empty: String,
    },
    /// A button that runs one of the plugin's commands with `params`, joined with the card's
    /// object (`id`), the panel's fields or the tool's options.
    Button {
        label: String,
        command: String,
        #[serde(default, skip_serializing_if = "Map::is_empty")]
        params: Map<String, Value>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        hint: String,
    },
    /// Rows under a title that folds them away (`closed` at first).
    Section {
        title: String,
        rows: Vec<Row>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        closed: bool,
    },
}

impl Row {
    /// The commands a row and the rows inside it run.
    fn commands<'a>(&'a self, out: &mut Vec<&'a str>) {
        match self {
            Row::Button { command, .. } => out.push(command),
            Row::Section { rows, .. } => rows.iter().for_each(|r| r.commands(out)),
            _ => {}
        }
    }
}

/// What a command named by a part must be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// A refresh: it must change nothing.
    Read,
    /// A button or a tool: anything.
    Run,
}

impl EditorParts {
    /// Whether the plugin adds no editor part.
    pub fn is_empty(&self) -> bool {
        self.cards.is_empty() && self.panels.is_empty() && self.tools.is_empty()
    }

    /// Every command its parts name, with what each must be.
    pub fn commands(&self) -> Vec<(&str, Use)> {
        let mut out = Vec::new();
        let mut run = Vec::new();
        for card in &self.cards {
            if !card.refresh.is_empty() {
                out.push((card.refresh.as_str(), Use::Read));
            }
            card.rows.iter().for_each(|r| r.commands(&mut run));
        }
        for panel in &self.panels {
            if !panel.refresh.is_empty() {
                out.push((panel.refresh.as_str(), Use::Read));
            }
            panel.rows.iter().for_each(|r| r.commands(&mut run));
        }
        for tool in &self.tools {
            run.push(&tool.command);
            tool.rows.iter().for_each(|r| r.commands(&mut run));
        }
        out.extend(run.into_iter().map(|c| (c, Use::Run)));
        out
    }

    /// The card of the component `name`.
    pub fn card(&self, name: &str) -> Option<&CardDesc> {
        self.cards.iter().find(|c| c.component == name)
    }

    pub fn panel(&self, name: &str) -> Option<&PanelDesc> {
        self.panels.iter().find(|p| p.name == name)
    }

    pub fn tool(&self, name: &str) -> Option<&ToolDesc> {
        self.tools.iter().find(|t| t.name == name)
    }

    /// Checks the parts against the plugin's components: names, the fields rows name, icons and
    /// limits. That the commands exist is checked against the plugin's code when it loads.
    pub fn check(&self, components: &[ComponentDesc]) -> Result<(), String> {
        if self.cards.len() > MAX_PARTS || self.panels.len() > MAX_PARTS || self.tools.len() > MAX_PARTS {
            return Err(format!("a plugin adds at most {MAX_PARTS} cards, {MAX_PARTS} panels and {MAX_PARTS} tools"));
        }
        for (i, card) in self.cards.iter().enumerate() {
            let at = format!("the card of {:?}", card.component);
            let component = components.iter().find(|c| c.name == card.component).ok_or_else(|| format!("{at}: the plugin adds no such component"))?;
            if self.cards[..i].iter().any(|c| c.component == card.component) {
                return Err(format!("{at} is listed twice"));
            }
            command_name(&at, &card.refresh, true)?;
            check_rows(&at, &card.rows, &component.fields)?;
        }
        for (i, panel) in self.panels.iter().enumerate() {
            let at = format!("panel {:?}", panel.name);
            id_part(&at, &panel.name)?;
            if self.panels[..i].iter().any(|p| p.name == panel.name) {
                return Err(format!("{at} is listed twice"));
            }
            text(&at, "title", &panel.title, false)?;
            command_name(&at, &panel.refresh, true)?;
            check_fields(&at, &panel.fields)?;
            check_rows(&at, &panel.rows, &panel.fields)?;
        }
        for (i, tool) in self.tools.iter().enumerate() {
            let at = format!("tool {:?}", tool.name);
            id_part(&at, &tool.name)?;
            if self.tools[..i].iter().any(|t| t.name == tool.name) {
                return Err(format!("{at} is listed twice"));
            }
            text(&at, "label", &tool.label, false)?;
            text(&at, "hint", &tool.hint, true)?;
            if !ICONS.contains(&tool.icon.as_str()) {
                return Err(format!("{at}'s icon {:?} is not one of the editor's: {}", tool.icon, ICONS.join(", ")));
            }
            command_name(&at, &tool.command, false)?;
            if !tool.component.is_empty() && !components.iter().any(|c| c.name == tool.component) {
                return Err(format!("{at} is for the component {:?}, which the plugin does not add", tool.component));
            }
            check_fields(&at, &tool.options)?;
            check_rows(&at, &tool.rows, &tool.options)?;
        }
        Ok(())
    }
}

fn id_part(at: &str, name: &str) -> Result<(), String> {
    if bayleaf_scene::registry::is_id_part(name) && name.len() <= 64 {
        Ok(())
    } else {
        Err(format!("{at}: {name:?} is not a name (a lowercase letter, then letters and digits)"))
    }
}

fn command_name(at: &str, name: &str, empty: bool) -> Result<(), String> {
    if empty && name.is_empty() { Ok(()) } else { id_part(at, name).map_err(|e| format!("{e}: it names a command of the plugin")) }
}

fn text(at: &str, what: &str, value: &str, empty: bool) -> Result<(), String> {
    if (!empty && value.trim().is_empty()) || value.len() > MAX_TEXT || value.chars().any(char::is_control) {
        Err(format!("{at}'s {what} needs 1 to {MAX_TEXT} characters without control characters"))
    } else {
        Ok(())
    }
}

/// Checks a part's own fields as a component's are checked.
fn check_fields(at: &str, fields: &[FieldDesc]) -> Result<(), String> {
    let as_component =
        ComponentDesc { name: "part".to_owned(), label: "part".to_owned(), menu: String::new(), description: String::new(), fields: fields.to_vec() };
    crate::manifest::check_fields(&as_component).map_err(|e| format!("{at}: {e}"))
}

fn check_rows(at: &str, rows: &[Row], fields: &[FieldDesc]) -> Result<(), String> {
    let mut count = 0;
    walk(at, rows, fields, 0, &mut count)
}

fn walk(at: &str, rows: &[Row], fields: &[FieldDesc], depth: usize, count: &mut usize) -> Result<(), String> {
    if depth >= MAX_DEPTH {
        return Err(format!("{at}: sections go at most {MAX_DEPTH} deep"));
    }
    for row in rows {
        *count += 1;
        if *count > MAX_ROWS {
            return Err(format!("{at} has more than {MAX_ROWS} rows"));
        }
        match row {
            Row::Heading { text: t } | Row::Help { text: t } => text(at, "text", t, false)?,
            Row::Field { field, label } => {
                if !fields.iter().any(|f| f.name == *field) {
                    return Err(format!("{at} has a row for the field {field:?}, which it does not have"));
                }
                text(at, "label", label, true)?;
            }
            Row::Value { label, from, unit } => {
                text(at, "label", label, false)?;
                text(at, "from", from, false)?;
                text(at, "unit", unit, true)?;
            }
            Row::List { label, from, empty } => {
                text(at, "label", label, false)?;
                text(at, "from", from, false)?;
                text(at, "empty", empty, true)?;
            }
            Row::Button { label, command, params, hint } => {
                text(at, "label", label, false)?;
                text(at, "hint", hint, true)?;
                command_name(at, command, false)?;
                if !serde_json::to_string(params).is_ok_and(|s| s.len() <= 4096) {
                    return Err(format!("{at}: a button's params take at most 4096 bytes"));
                }
            }
            Row::Section { title, rows, .. } => {
                text(at, "title", title, false)?;
                walk(at, rows, fields, depth + 1, count)?;
            }
        }
    }
    Ok(())
}

/// The value at `path` (keys joined by dots, list places as numbers) in `value`.
pub fn read_path<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(value, |at, key| match at {
        Value::Object(map) => map.get(key),
        Value::Array(items) => key.parse::<usize>().ok().and_then(|i| items.get(i)),
        _ => None,
    })
}

/// Where a tool's event is in the gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    /// The button went down.
    Press,
    /// The pointer moved with the button down.
    Drag,
    /// The button came up.
    Release,
    /// The pointer moved with no button down (only for a tool that asks for it): nothing may change.
    Hover,
}

/// A ray in the world: from `origin` along `direction`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ray {
    pub origin: [f64; 3],
    pub direction: [f64; 3],
}

/// What the ray meets first: the point, and the object there.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    pub point: [f64; 3],
    #[serde(default)]
    pub object: Option<crate::Object>,
}

/// Where the ray meets a surface of the scene: the point, which way the surface faces there (unit
/// length, toward where the ray came from), and the object it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Surface {
    pub point: [f64; 3],
    pub normal: [f64; 3],
    #[serde(default)]
    pub object: Option<crate::Object>,
}

/// What a tool's command gets for one event of the pointer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolEvent {
    pub phase: Phase,
    /// The ray under the pointer, in the world.
    pub ray: Ray,
    /// What it meets, if anything, by the boxes and spheres objects are picked by.
    #[serde(default)]
    pub hit: Option<Hit>,
    /// Where it meets the scene's surfaces, for a tool that asks for it ([`ToolDesc::surface`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<Surface>,
    /// The tool's options, checked against their descriptions.
    #[serde(default)]
    pub options: Map<String, Value>,
    /// The objects selected in the editor, the one shown in the Inspector first.
    #[serde(default)]
    pub selected: Vec<crate::Object>,
}

impl ToolEvent {
    /// The event a tool's command was given as its params.
    pub fn of(params: &Value) -> Result<Self, String> {
        serde_json::from_value(params.clone()).map_err(|e| format!("not a tool's event: {e}"))
    }
}

/// Shapes a tool's command answers in `draw`, which the Scene view draws until its next event:
/// the shapes scripts draw (lines, rays, arrows, wire boxes, spheres and circles, points, text).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draw(Vec<Value>);

impl Draw {
    pub fn new() -> Self {
        Self::default()
    }

    fn shape(mut self, mut shape: Value, color: [f32; 4]) -> Self {
        if let Value::Object(map) = &mut shape {
            map.insert("color".to_owned(), serde_json::json!(color));
        }
        self.0.push(shape);
        self
    }

    pub fn line(self, from: [f64; 3], to: [f64; 3], color: [f32; 4]) -> Self {
        self.shape(serde_json::json!({"kind": "line", "from": from, "to": to}), color)
    }

    pub fn arrow(self, from: [f64; 3], to: [f64; 3], color: [f32; 4]) -> Self {
        self.shape(serde_json::json!({"kind": "arrow", "from": from, "to": to}), color)
    }

    pub fn wire_circle(self, center: [f64; 3], normal: [f64; 3], radius: f64, color: [f32; 4]) -> Self {
        self.shape(serde_json::json!({"kind": "wireCircle", "center": center, "normal": normal, "radius": radius}), color)
    }

    pub fn wire_sphere(self, center: [f64; 3], radius: f64, color: [f32; 4]) -> Self {
        self.shape(serde_json::json!({"kind": "wireSphere", "center": center, "radius": radius}), color)
    }

    pub fn wire_box(self, center: [f64; 3], size: [f64; 3], color: [f32; 4]) -> Self {
        self.shape(serde_json::json!({"kind": "wireBox", "center": center, "size": size}), color)
    }

    pub fn point(self, at: [f64; 3], size: f64, color: [f32; 4]) -> Self {
        self.shape(serde_json::json!({"kind": "point", "at": at, "size": size}), color)
    }

    pub fn text(self, at: [f64; 3], text: &str, color: [f32; 4]) -> Self {
        self.shape(serde_json::json!({"kind": "text", "at": at, "text": text}), color)
    }

    /// The shapes, for a command's answer: `json!({"draw": draw.done(), ...})`.
    pub fn done(self) -> Value {
        Value::Array(self.0)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{EditorParts, Phase, ToolEvent, Use, read_path};
    use crate::manifest::Manifest;

    fn manifest(ui: serde_json::Value) -> Result<Manifest, String> {
        Manifest::parse(
            &json!({
                "format": "bayleaf.plugin", "manifest": 1, "id": "test.thing", "name": "Thing", "version": "1.0.0", "api": ["0.1"],
                "components": [{"name": "spin", "label": "Spin", "fields": [{"name": "speed", "type": "number"}]}],
                "ui": ui
            })
            .to_string(),
        )
    }

    #[test]
    fn parts_name_the_commands_they_run_and_refresh_with() {
        let m = manifest(json!({
            "cards": [{"component": "spin", "refresh": "describe", "rows": [{"row": "field", "field": "speed"}, {"row": "button", "label": "Stop", "command": "stop"}]}],
            "panels": [{"name": "all", "title": "All", "refresh": "list", "fields": [{"name": "speed", "type": "number"}],
                        "rows": [{"row": "section", "title": "Set", "rows": [{"row": "field", "field": "speed"}, {"row": "button", "label": "Set", "command": "setAll"}]}]}],
            "tools": [{"name": "give", "label": "Give", "icon": "brush", "command": "give", "options": [{"name": "speed", "type": "number"}]}]
        }))
        .unwrap();
        let commands = m.ui.commands();
        for wanted in [("describe", Use::Read), ("list", Use::Read), ("stop", Use::Run), ("setAll", Use::Run), ("give", Use::Run)] {
            assert!(commands.contains(&wanted), "{wanted:?} in {commands:?}");
        }
        assert!(EditorParts::default().is_empty() && !m.ui.is_empty());
    }

    #[test]
    fn a_part_with_an_unknown_field_icon_component_or_name_is_refused_with_the_reason() {
        let refused = |ui: serde_json::Value, says: &str| {
            let error = manifest(ui.clone()).unwrap_err();
            assert!(error.contains(says), "{ui}: {error}");
        };
        refused(json!({"cards": [{"component": "spin", "rows": [{"row": "field", "field": "nothing"}]}]}), "nothing");
        refused(json!({"cards": [{"component": "other", "rows": []}]}), "no such component");
        refused(json!({"tools": [{"name": "t", "label": "T", "icon": "teapot", "command": "go"}]}), "teapot");
        refused(json!({"tools": [{"name": "t", "label": "T", "icon": "brush", "command": "go", "component": "other"}]}), "other");
        refused(json!({"panels": [{"name": "A b", "title": "T", "rows": []}]}), "not a name");
        refused(json!({"panels": [{"name": "p", "title": "", "rows": []}]}), "title");
        refused(json!({"panels": [{"name": "p", "title": "P", "rows": [{"row": "button", "label": "Go", "command": "../x"}]}]}), "command");
        refused(json!({"panels": [{"name": "p", "title": "P", "rows": [{"row": "drawing"}]}]}), "drawing");
        let deep = json!({"row": "section", "title": "S", "rows": [{"row": "section", "title": "S", "rows": [{"row": "section", "title": "S", "rows": [{"row": "section", "title": "S", "rows": []}]}]}]});
        refused(json!({"panels": [{"name": "p", "title": "P", "rows": [deep]}]}), "deep");
    }

    #[test]
    fn values_are_read_by_their_path_and_a_tool_event_reads_back() {
        let answer = json!({"stats": {"count": 3, "list": [{"text": "a"}]}});
        assert_eq!(read_path(&answer, "stats.count"), Some(&json!(3)));
        assert_eq!(read_path(&answer, "stats.list.0.text"), Some(&json!("a")));
        assert_eq!(read_path(&answer, "stats.nothing"), None);
        let event = ToolEvent::of(&json!({"phase": "drag", "ray": {"origin": [0, 1, 0], "direction": [0, -1, 0]}, "hit": {"point": [0, 0, 0]}})).unwrap();
        assert_eq!(event.phase, Phase::Drag);
        assert!(event.hit.is_some_and(|h| h.object.is_none()));
        assert!(event.surface.is_none(), "a tool that does not ask gets no surface");
        let on = ToolEvent::of(
            &json!({"phase": "press", "ray": {"origin": [0, 1, 0], "direction": [0, -1, 0]}, "surface": {"point": [0, 0, 0], "normal": [0, 1, 0]}}),
        )
        .unwrap();
        assert_eq!(on.surface.map(|s| s.normal), Some([0.0, 1.0, 0.0]));
        assert!(ToolEvent::of(&json!({"phase": "explode"})).is_err());
    }
}

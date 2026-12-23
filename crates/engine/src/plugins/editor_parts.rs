//! Plugins' editor parts (`docs/plugins.md`, "What a plugin adds", point 4): Inspector cards,
//! panels and Scene view tools a plugin describes in its manifest (`bayleaf_plugin_api::ui`). The
//! editor draws them; these commands give what it draws, filled in from the scene and from what the
//! plugin's commands answer, so the command line and agents can read and do all a part does:
//!
//! - `plugin.parts` lists every part of the project's plugins;
//! - `plugin.card.show` and `plugin.panel.show` give a card or a panel's rows with their values;
//! - `plugin.tool.apply` sends a tool's command a press, drag or release with the ray under the
//!   pointer and what it meets, and `plugin.tool.hover` the pointer moving with no button down. A
//!   tool's command changes the scene through the usual edits, so a gesture is one undo step, and
//!   it may answer shapes to draw in the Scene view.
//!
//! A part's buttons run the plugin's commands, which the engine lists as its own.

use bayleaf_core::StableId;
use bayleaf_core::math::{DVec3, Vec3};
use bayleaf_plugin_api::manifest::{ComponentDesc, FieldDesc, Manifest};
use bayleaf_plugin_api::ui::{CardDesc, Hit, PanelDesc, Phase, Ray, Row, Surface, ToolEvent, Use, read_path};
use bayleaf_script::drawing::{Drawn, MAX_SHAPES, MAX_TEXT, Shape};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::Loaded;
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session};

pub use bayleaf_plugin_api::ui::{ICONS, ToolDesc};

/// What the editor draws of a tool when its command gives no colour.
const DRAW_COLOR: [f32; 4] = [1.0, 0.8, 0.25, 1.0];

/// What a plugin's tool drew with its last event, which the Scene view draws while the tool is in use.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolDrawing {
    pub plugin: String,
    pub tool: String,
    pub shapes: Vec<Drawn>,
}

/// Checks the commands a manifest's parts name against what the plugin's code says it has: each
/// must be there, and a refresh must change nothing.
pub(crate) fn check_commands(manifest: &Manifest, described: &Value) -> Result<(), String> {
    let commands = described["commands"].as_array().map_or(&[][..], Vec::as_slice);
    for (name, wanted) in manifest.ui.commands() {
        let found = commands
            .iter()
            .find(|c| c["name"].as_str() == Some(name))
            .ok_or_else(|| format!("its editor parts run a command {name:?} its code does not have"))?;
        if wanted == Use::Read && found["changes"].as_bool() != Some(false) {
            return Err(format!("its editor parts read what the command {name:?} answers, but it says it changes the scene; a refresh must change nothing"));
        }
    }
    Ok(())
}

/// A stable number for the panel `name` of the plugin `plugin`, which the editor's layout keeps.
pub fn panel_key(plugin: &str, name: &str) -> u64 {
    // FNV-1a: the same number in every build and run.
    format!("{plugin}/{name}").bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

/// The project's plugins that are on and whose manifests read, with them.
pub fn plugins_on(session: &Session) -> Vec<(&Loaded, &Manifest)> {
    session.plugins.loaded.iter().filter(|p| p.entry.on).filter_map(|p| Some((p, p.manifest.as_ref().ok()?))).collect()
}

/// The card the plugin component `key` has, with its plugin and component.
pub fn card_of<'s>(session: &'s Session, key: &str) -> Option<(&'s Loaded, &'s CardDesc, &'s ComponentDesc)> {
    let plugin = session.plugins.of_component(key)?;
    let manifest = plugin.manifest.as_ref().ok()?;
    let component = manifest.component(key)?;
    Some((plugin, manifest.ui.card(&component.name)?, component))
}

/// The panel the editor keeps as `key` ([`panel_key`]), with its plugin.
pub fn panel_by_key(session: &Session, key: u64) -> Option<(&Loaded, &PanelDesc)> {
    plugins_on(session)
        .into_iter()
        .find_map(|(plugin, manifest)| manifest.ui.panels.iter().find(|p| panel_key(&manifest.id, &p.name) == key).map(|p| (plugin, p)))
}

/// The tools the palette may offer: those of the plugins that run.
pub fn tools(session: &Session) -> Vec<(&Loaded, &ToolDesc)> {
    plugins_on(session).into_iter().filter(|(p, _)| p.running()).flat_map(|(p, m)| m.ui.tools.iter().map(move |t| (p, t))).collect()
}

/// What the plugin tool in use drew last.
pub fn tool_drawing(session: &Session) -> Option<&ToolDrawing> {
    session.plugins.tool_drawing.as_ref()
}

/// What the ray from `origin` along `direction` (in the world) meets first among the scene's drawn
/// objects, measured by the box around each model: the point and the object.
pub fn hit(session: &Session, origin: DVec3, direction: DVec3) -> Option<Hit> {
    if !origin.is_finite() || !direction.is_finite() || direction.length_squared() < 1e-18 {
        return None;
    }
    let scene = &session.scene;
    let mut materials = session.material_library();
    let mut cache = bayleaf_render::assets::AssetCache::new();
    let allow = |path: &std::path::Path| session.allowed(path, crate::confine::Access::Read).map_err(|e| e.to_string());
    let mut assets = bayleaf_render::FileAssets::new(session.script_dir(), &mut materials, &mut cache, &allow);
    // Measured from the ray's start, so a far-away scene keeps its precision.
    let camera = bayleaf_render::CameraView { origin, ..bayleaf_render::CameraView::look_at(Vec3::ZERO, direction.as_vec3().normalize_or(Vec3::Z), 60.0, 1.0) };
    let options = bayleaf_render::FrameOptions::DEFAULT;
    let frame = bayleaf_render::extract_with(scene, camera, options, &mut assets);
    let ray = bayleaf_render::Ray { origin: Vec3::ZERO, direction: direction.as_vec3() };
    let (object, t) = bayleaf_render::nearest_hit(&frame.items, ray)?;
    let point = origin + direction * f64::from(t);
    Some(Hit { point: point.to_array(), object: Some(object) })
}

/// Where the ray from `origin` along `direction` (in the world) first meets a surface of the scene
/// as the views draw it: the triangles of models and basic shapes, terrains and the meshes plugins
/// give, with the way the surface faces there and the object it belongs to.
pub fn surface(session: &Session, origin: DVec3, direction: DVec3) -> Option<Surface> {
    if !origin.is_finite() || !direction.is_finite() || direction.length_squared() < 1e-18 {
        return None;
    }
    let mut materials = session.material_library();
    let mut cache = bayleaf_render::assets::AssetCache::new();
    let allow = |path: &std::path::Path| session.allowed(path, crate::confine::Access::Read).map_err(|e| e.to_string());
    let mut assets = bayleaf_render::FileAssets::new(session.script_dir(), &mut materials, &mut cache, &allow);
    let unit = direction.normalize();
    let camera = bayleaf_render::CameraView::look_at_world(origin, origin + unit, 60.0, 1.0);
    let options = bayleaf_render::FrameOptions::DEFAULT;
    let frame = {
        let mut posed = crate::animation::Posed::new(&mut assets, session);
        bayleaf_render::extract_with(&session.scene, camera, options, &mut posed)
    };
    let ray = bayleaf_render::Ray { origin: (origin - frame.camera.origin).as_vec3(), direction: unit.as_vec3() };
    let hit = bayleaf_render::surface::surface_hit(&frame.items, ray, &|_| false)?;
    let point = frame.camera.origin + hit.point.as_dvec3();
    Some(Surface { point: point.to_array(), normal: hit.normal.as_dvec3().normalize_or(DVec3::Y).to_array(), object: Some(hit.object) })
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "plugin.parts",
            label: "List Plugin Editor Parts",
            menu: "",
            shortcut: "",
            params: "{plugin?}; returns {cards: [{plugin, component, label, refresh, rows}], panels: [{plugin, name, title, refresh, fields, rows}], tools: [{plugin, name, label, icon, hint, command, component, hover, surface, options, rows}], running: {plugin: bool}}: the editor parts the project's plugins that are on add (docs/plugins.md), as their manifests describe them. A card shows a component of the plugin on the selected object; a panel opens from the Window menu (plugin.panel.show gives what it shows); a tool is on the Scene view's tool palette (plugin.tool.apply does what it does). Commands are the plugin's own (plugin id, a dot, the name)",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::always,
            run: list,
        },
        CommandSpec {
            id: "plugin.card.show",
            label: "Show Plugin Card",
            menu: "",
            shortcut: "",
            params: "{id, component}; returns {plugin, component, label, running, failure, rows, error}: the Inspector card of the plugin component (its key) on object id, as the editor draws it: each row with its value (field rows the component's, value and list rows what the card's refresh command answers for {id}, buttons the command and params they run). While the plugin does not run (running false, failure says why) the fields can still be set with scene.component.set; button, value and list rows then have unavailable: why, and value and list rows also when the refresh failed",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::always,
            run: card_show,
        },
        CommandSpec {
            id: "plugin.panel.show",
            label: "Show Plugin Panel",
            menu: "",
            shortcut: "",
            params: "{plugin, panel, fields?: {name: value}}; returns {plugin, panel, title, running, failure, fields, rows, error}: the plugin's panel as the editor draws it with these field values (checked; the missing at their defaults): each row with its value, value and list rows from what its refresh command answers, buttons with the command and params they run; button, value and list rows that cannot work now have unavailable: why, as plugin.card.show gives",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::always,
            run: panel_show,
        },
        CommandSpec {
            id: "plugin.tool.apply",
            label: "Use Plugin Tool",
            menu: "",
            shortcut: "",
            params: "{plugin, tool, phase: press|drag|release, ray: {origin: [x, y, z], direction: [x, y, z]}, hit?: {point, object?}, surface?: {point, normal, object?}, options?: {name: value}, selected?: [object id]}; returns {result, hit, surface, draw}: what the tool does with one event of the pointer in the Scene view: its command gets the phase, the ray, what the ray meets (worked out from the ray when hit is not given), for a tool that asks (surface) where it meets the triangles of models, terrains and plugins' meshes with the way they face there (worked out when not given), its options (checked, the missing at their defaults) and the selection, and changes the scene through the usual edits (an undo step; the editor merges a press, its drag and release into one). draw lists the shapes the tool draws in the Scene view until its next event. Not in play mode",
            prompt: Prompt::None,
            mutates: Mutates::Scene,
            enabled: not_playing,
            run: tool_apply,
        },
        CommandSpec {
            id: "plugin.tool.hover",
            label: "Hover Plugin Tool",
            menu: "",
            shortcut: "",
            params: "{plugin, tool, ray: {origin, direction}, hit?: {point, object?}, surface?: {point, normal, object?}, options?, selected?}; returns {result, hit, surface, draw}: the pointer moving over the Scene view with no button down, for a tool that asks for it (hover): its command may change nothing, and answers what to draw where it would act",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: not_playing,
            run: tool_hover,
        },
    ]
}

fn not_playing(session: &Session) -> Result<(), crate::Message> {
    if session.is_playing() { Err(crate::msg!("stop play mode first; tools change the scene only outside play")) } else { Ok(()) }
}

/// Why the plugin `plugin` cannot run a part's commands now, if it cannot.
fn not_running(plugin: &Loaded) -> Option<String> {
    if !plugin.entry.on {
        Some(format!("the plugin {} is turned off for this project (Project Settings > Modules)", plugin.name()))
    } else {
        plugin.failure().map(|why| format!("the plugin {} does not run: {why}", plugin.name()))
    }
}

fn list(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct P {
        #[serde(default)]
        plugin: Option<String>,
    }
    let p: P = crate::parse(params)?;
    super::follow(session);
    let (mut cards, mut panels, mut tools, mut running) = (Vec::new(), Vec::new(), Vec::new(), Map::new());
    for (plugin, manifest) in plugins_on(session) {
        if p.plugin.as_ref().is_some_and(|id| *id != manifest.id) {
            continue;
        }
        running.insert(manifest.id.clone(), json!(plugin.running()));
        let id = &manifest.id;
        for card in &manifest.ui.cards {
            let label = manifest.components.iter().find(|c| c.name == card.component).map(|c| c.label.clone());
            cards.push(json!({"plugin": id, "component": manifest.key(&card.component), "label": label, "refresh": command_id(manifest, &card.refresh), "rows": rows_json(manifest, &card.rows)}));
        }
        for panel in &manifest.ui.panels {
            panels.push(json!({
                "plugin": id, "name": panel.name, "title": panel.title, "refresh": command_id(manifest, &panel.refresh),
                "fields": panel.fields, "rows": rows_json(manifest, &panel.rows),
            }));
        }
        for tool in &manifest.ui.tools {
            tools.push(json!({
                "plugin": id, "name": tool.name, "label": tool.label, "icon": tool.icon, "hint": tool.hint,
                "command": command_id(manifest, &tool.command), "component": (!tool.component.is_empty()).then(|| manifest.key(&tool.component)),
                "hover": tool.hover, "surface": tool.surface, "options": tool.options, "rows": rows_json(manifest, &tool_rows(tool)),
            }));
        }
    }
    if let Some(id) = p.plugin.filter(|id| !running.contains_key(id)) {
        return Err(CommandError::Failed(format!("the project has no plugin {id:?} that is on")));
    }
    Ok(json!({"cards": cards, "panels": panels, "tools": tools, "running": running}))
}

/// A command's full id from a part's name for it; null for none.
fn command_id(manifest: &Manifest, name: &str) -> Value {
    if name.is_empty() { Value::Null } else { json!(manifest.command_id(name)) }
}

/// Rows as `plugin.parts` lists them: buttons with their commands' full ids.
fn rows_json(plugin: &Manifest, rows: &[Row]) -> Value {
    Value::Array(
        rows.iter()
            .map(|row| {
                let mut value = serde_json::to_value(row).unwrap_or(Value::Null);
                match row {
                    Row::Button { command, .. } => value["command"] = command_id(plugin, command),
                    Row::Section { rows, .. } => value["rows"] = rows_json(plugin, rows),
                    _ => {}
                }
                value
            })
            .collect(),
    )
}

/// A tool's rows: its own, else a field row for each option.
pub fn tool_rows(tool: &ToolDesc) -> Vec<Row> {
    if tool.rows.is_empty() { tool.options.iter().map(|f| Row::Field { field: f.name.clone(), label: String::new() }).collect() } else { tool.rows.clone() }
}

/// The rows of the tool `tool` of the plugin `plugin` with its options at `options`, filled in as
/// a panel's are; the editor draws them while the tool is in use.
pub fn tool_rows_shown(plugin: &str, tool: &ToolDesc, options: &Map<String, Value>) -> Value {
    let filling = Filling { session: None, plugin, fields: &tool.options, values: options, answer: None, params: options, failure: None, error: None };
    filling.rows(&tool_rows(tool))
}

/// `given` as the fields `fields` hold it: each checked, the missing at their defaults.
pub fn checked_fields(what: &str, fields: &[FieldDesc], given: &Value) -> Result<Map<String, Value>, String> {
    let desc = ComponentDesc { name: "part".to_owned(), label: what.to_owned(), menu: String::new(), description: String::new(), fields: fields.to_vec() };
    let empty = json!({});
    match desc.check(if given.is_null() { &empty } else { given })? {
        Value::Object(map) => Ok(map),
        _ => Ok(Map::new()),
    }
}

/// What a part's rows show: each with its value. Field rows take theirs from `values` (with the
/// description from `fields`); value and list rows read `answer`; buttons run the plugin's command
/// with `params` joined to their own.
struct Filling<'a> {
    /// The scene a list's objects are named from.
    session: Option<&'a Session>,
    plugin: &'a str,
    fields: &'a [FieldDesc],
    values: &'a Map<String, Value>,
    answer: Option<&'a Value>,
    params: &'a Map<String, Value>,
    /// Why the plugin does not run, if it does not: its buttons do nothing, and its values and
    /// lists have nothing to read.
    failure: Option<&'a str>,
    /// Why the refresh gave no answer, when the plugin runs.
    error: Option<&'a str>,
}

impl Filling<'_> {
    fn rows(&self, rows: &[Row]) -> Value {
        Value::Array(rows.iter().map(|row| self.row(row)).collect())
    }

    /// A row filled in; one that cannot work now says why in `unavailable`.
    fn row(&self, row: &Row) -> Value {
        let mut value = self.filled(row);
        let why = match row {
            Row::Button { .. } => self.failure,
            Row::Value { .. } | Row::List { .. } => self.failure.or(self.error),
            _ => None,
        };
        if let Some(why) = why {
            value["unavailable"] = json!(why);
        }
        value
    }

    fn filled(&self, row: &Row) -> Value {
        match row {
            Row::Heading { text } => json!({"row": "heading", "text": text}),
            Row::Help { text } => json!({"row": "help", "text": text}),
            Row::Field { field, label } => {
                let desc = self.fields.iter().find(|f| f.name == *field);
                json!({"row": "field", "field": field, "label": label, "desc": desc, "value": self.values.get(field)})
            }
            Row::Value { label, from, unit } => {
                let value = self.answer.and_then(|a| read_path(a, from)).cloned().unwrap_or(Value::Null);
                json!({"row": "value", "label": label, "from": from, "unit": unit, "value": value})
            }
            Row::List { label, from, empty } => {
                let items =
                    self.answer.and_then(|a| read_path(a, from)).and_then(Value::as_array).map(|items| items.iter().map(|i| self.item(i)).collect::<Vec<_>>());
                json!({"row": "list", "label": label, "from": from, "empty": empty, "items": items.unwrap_or_default()})
            }
            Row::Button { label, command, params, hint } => {
                let mut sent = self.params.clone();
                sent.extend(params.iter().map(|(k, v)| (k.clone(), v.clone())));
                let manifest = self.session.and_then(|s| s.plugins.get(self.plugin)).and_then(|p| p.manifest.as_ref().ok());
                let id = manifest.map_or_else(|| format!("{}.{command}", self.plugin), |m| m.command_id(command));
                json!({"row": "button", "label": label, "hint": hint, "command": id, "params": sent})
            }
            Row::Section { title, rows, closed } => json!({"row": "section", "title": title, "closed": closed, "rows": self.rows(rows)}),
        }
    }

    /// One item of a list: its text, and the object it names (with the object's name) if any.
    fn item(&self, item: &Value) -> Value {
        let text = match item {
            Value::String(text) => text.clone(),
            Value::Object(map) => match map.get("text") {
                Some(Value::String(text)) => text.clone(),
                Some(other) => other.to_string(),
                None => String::new(),
            },
            other => other.to_string(),
        };
        let scene = self.session.map(Session::scene);
        let object = item["object"].as_str().and_then(|h| StableId::parse_hex(h).ok()).filter(|id| scene.is_some_and(|s| s.contains(*id)));
        let name = object.and_then(|id| scene?.name(id)).map(str::to_owned);
        json!({"text": text, "object": object, "name": name, "detail": item["detail"].as_str()})
    }
}

/// Runs a part's refresh command `name` of the plugin with `params`: its answer, or why there is none.
fn refresh(session: &mut Session, plugin: &str, name: &str, params: Value) -> Result<Option<Value>, String> {
    if name.is_empty() {
        return Ok(None);
    }
    let (index, command) = super::command_named(session, plugin, name).ok_or_else(|| format!("the plugin has no command {name} running"))?;
    super::call_command(session, index, &command, &params, false).map(Some).map_err(|e| e.to_string())
}

fn card_show(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct P {
        id: StableId,
        component: String,
    }
    let p: P = crate::parse(params)?;
    super::follow(session);
    let value = session.scene.component(p.id, &p.component).map_err(|_| CommandError::Failed(format!("object {} has no component {}", p.id, p.component)))?;
    let (plugin, card, component) =
        card_of(session, &p.component).ok_or_else(|| CommandError::Failed(format!("no plugin of this project gives {} a card", p.component)))?;
    let (plugin_id, label, card, fields) = (plugin.entry.id.clone(), component.label.clone(), card.clone(), component.fields.clone());
    // As its description fills it in: a field saved before it was added shows its default.
    let value = component.check(&value).unwrap_or(value);
    let failure = not_running(plugin);
    let ids = json!({"id": p.id});
    let answer = if failure.is_none() { refresh(session, &plugin_id, &card.refresh, ids.clone()) } else { Ok(None) };
    let values = value.as_object().cloned().unwrap_or_default();
    let params = ids.as_object().cloned().unwrap_or_default();
    let (answer, error) = match answer {
        Ok(answer) => (answer, None),
        Err(why) => (None, Some(why)),
    };
    let filling = Filling {
        session: Some(session),
        plugin: &plugin_id,
        fields: &fields,
        values: &values,
        answer: answer.as_ref(),
        params: &params,
        failure: failure.as_deref(),
        error: error.as_deref(),
    };
    Ok(json!({
        "plugin": plugin_id, "component": p.component, "label": label, "running": failure.is_none(), "failure": failure,
        "rows": filling.rows(&card.rows), "error": error,
    }))
}

fn panel_show(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct P {
        plugin: String,
        panel: String,
        #[serde(default)]
        fields: Value,
    }
    let p: P = crate::parse(params)?;
    super::follow(session);
    let plugin = session.plugins.get(&p.plugin).ok_or_else(|| CommandError::Failed(format!("the project has no plugin {:?}", p.plugin)))?;
    let manifest = plugin.manifest.as_ref().map_err(|e| CommandError::Failed(format!("the plugin {} does not read: {e}", p.plugin)))?;
    let panel = manifest.ui.panel(&p.panel).cloned().ok_or_else(|| CommandError::Failed(format!("the plugin {} has no panel {:?}", p.plugin, p.panel)))?;
    let failure = not_running(plugin);
    let values = checked_fields(&panel.title, &panel.fields, &p.fields).map_err(CommandError::BadParams)?;
    let answer = if failure.is_none() { refresh(session, &p.plugin, &panel.refresh, Value::Object(values.clone())) } else { Ok(None) };
    let (answer, error) = match answer {
        Ok(answer) => (answer, None),
        Err(why) => (None, Some(why)),
    };
    let filling = Filling {
        session: Some(session),
        plugin: &p.plugin,
        fields: &panel.fields,
        values: &values,
        answer: answer.as_ref(),
        params: &values,
        failure: failure.as_deref(),
        error: error.as_deref(),
    };
    Ok(json!({
        "plugin": p.plugin, "panel": p.panel, "title": panel.title, "running": failure.is_none(), "failure": failure,
        "fields": values, "rows": filling.rows(&panel.rows), "error": error,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolParams {
    plugin: String,
    tool: String,
    #[serde(default)]
    phase: Option<Phase>,
    ray: Ray,
    #[serde(default)]
    hit: Option<Hit>,
    #[serde(default)]
    surface: Option<Surface>,
    #[serde(default)]
    options: Value,
    #[serde(default)]
    selected: Vec<StableId>,
}

fn tool_apply(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ToolParams = crate::parse(params)?;
    match p.phase {
        Some(Phase::Hover) => Err(CommandError::BadParams("hover is plugin.tool.hover's; phase is press, drag or release".to_owned())),
        Some(phase) => tool_event(session, p, phase),
        None => Err(CommandError::BadParams("give phase: press, drag or release".to_owned())),
    }
}

fn tool_hover(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ToolParams = crate::parse(params)?;
    if p.phase.is_some_and(|phase| phase != Phase::Hover) {
        return Err(CommandError::BadParams("plugin.tool.hover takes no phase but hover; a press, drag or release is plugin.tool.apply's".to_owned()));
    }
    tool_event(session, p, Phase::Hover)
}

fn finite(point: [f64; 3]) -> bool {
    point.iter().all(|p| p.is_finite() && p.abs() < 1e15)
}

/// Sends a tool's command one event of the pointer.
fn tool_event(session: &mut Session, p: ToolParams, phase: Phase) -> Result<Value, CommandError> {
    super::follow(session);
    let plugin = session.plugins.get(&p.plugin).ok_or_else(|| CommandError::Failed(format!("the project has no plugin {:?}", p.plugin)))?;
    if let Some(why) = not_running(plugin) {
        return Err(CommandError::Failed(why));
    }
    let manifest = plugin.manifest.as_ref().map_err(|e| CommandError::Failed(e.clone()))?;
    let tool = manifest.ui.tool(&p.tool).cloned().ok_or_else(|| CommandError::Failed(format!("the plugin {} has no tool {:?}", p.plugin, p.tool)))?;
    let needs = (!tool.component.is_empty()).then(|| manifest.key(&tool.component));
    if phase == Phase::Hover && !tool.hover {
        return Err(CommandError::Failed(format!("the tool {} does not follow the pointer without a button down", tool.label)));
    }
    if !finite(p.ray.origin) || !finite(p.ray.direction) || p.ray.direction.iter().all(|d| *d == 0.0) {
        return Err(CommandError::BadParams("ray takes an origin and a direction that is not zero, each three finite numbers".to_owned()));
    }
    if let Some(missing) = p.selected.iter().find(|id| !session.scene.contains(**id)) {
        return Err(CommandError::Failed(format!("no object {missing} to select")));
    }
    if let Some(key) = &needs
        && !p.selected.first().is_some_and(|id| session.scene.has_component(*id, key))
    {
        return Err(CommandError::Failed(format!("the tool {} works on a selected object with {key}: select one first (selected)", tool.label)));
    }
    let hit = match p.hit {
        Some(hit) => {
            if !finite(hit.point) {
                return Err(CommandError::BadParams("hit's point takes three finite numbers".to_owned()));
            }
            if let Some(object) = hit.object.filter(|id| !session.scene.contains(*id)) {
                return Err(CommandError::Failed(format!("no object {object} under the pointer")));
            }
            Some(hit)
        }
        None => hit(session, DVec3::from(p.ray.origin), DVec3::from(p.ray.direction)),
    };
    let surface = match p.surface {
        Some(given) => {
            let normal = DVec3::from(given.normal);
            if !finite(given.point) || !finite(given.normal) || (normal.length() - 1.0).abs() > 1e-3 {
                return Err(CommandError::BadParams("surface takes a point of three finite numbers and a normal of unit length".to_owned()));
            }
            if let Some(object) = given.object.filter(|id| !session.scene.contains(*id)) {
                return Err(CommandError::Failed(format!("no object {object} under the pointer")));
            }
            tool.surface.then_some(given)
        }
        None if tool.surface => {
            super::geometry::follow(session);
            surface(session, DVec3::from(p.ray.origin), DVec3::from(p.ray.direction))
        }
        None => None,
    };
    let options = checked_fields(&tool.label, &tool.options, &p.options).map_err(CommandError::BadParams)?;
    let event = ToolEvent { phase, ray: p.ray, hit, surface, options, selected: p.selected };
    let params = serde_json::to_value(&event).map_err(|e| CommandError::Failed(e.to_string()))?;
    let (index, command) = super::command_named(session, &p.plugin, &tool.command)
        .ok_or_else(|| CommandError::Failed(format!("the plugin {} has no command {} running", p.plugin, tool.command)))?;
    let changes = phase != Phase::Hover && command.changes;
    let result = super::call_command(session, index, &command, &params, changes)?;
    let shapes = shapes(&result).map_err(|why| CommandError::Failed(format!("{}: {why}", tool.label)))?;
    let draw: Vec<Value> = shapes.iter().map(shape_json).collect();
    session.plugins.tool_drawing = Some(ToolDrawing { plugin: p.plugin, tool: p.tool, shapes });
    Ok(json!({"result": result, "hit": hit, "surface": surface, "draw": draw}))
}

/// The shapes a tool's answer asks to draw (`draw`), checked.
fn shapes(answer: &Value) -> Result<Vec<Drawn>, String> {
    let Some(list) = answer.get("draw") else { return Ok(Vec::new()) };
    let list = list.as_array().ok_or("draw takes a list of shapes")?;
    if list.len() > MAX_SHAPES as usize {
        return Err(format!("it drew {} shapes; a tool draws at most {MAX_SHAPES}", list.len()));
    }
    list.iter()
        .map(|item| {
            let color = match item.get("color") {
                Some(color) => {
                    serde_json::from_value::<[f32; 4]>(color.clone()).map_err(|_| format!("a shape's color takes four numbers from 0 to 1, not {color}"))?
                }
                None => DRAW_COLOR,
            };
            let mut plain = item.clone();
            if let Value::Object(map) = &mut plain {
                map.remove("color");
            }
            let shape: Shape = serde_json::from_value(plain).map_err(|e| format!("a shape it drew does not read: {e}"))?;
            let numbers_ok = serde_json::to_value(&shape).ok().is_some_and(|v| all_finite(&v));
            if !numbers_ok || !color.iter().all(|c| c.is_finite()) {
                return Err("a shape it drew has a number that is not finite".to_owned());
            }
            if let Shape::Text { text, .. } = &shape
                && (text.len() > MAX_TEXT || text.chars().any(char::is_control))
            {
                return Err(format!("a text it drew is longer than {MAX_TEXT} bytes or holds control characters"));
            }
            // A tool's shapes always show whole, as the tools' own handles do: no line style.
            Ok(Drawn { object: StableId::from_u128(0), index: 0, shape, color: color.map(|c| c.clamp(0.0, 1.0)), style: Default::default() })
        })
        .collect()
}

fn all_finite(value: &Value) -> bool {
    match value {
        Value::Number(n) => n.as_f64().is_some_and(|f| f.is_finite() && f.abs() < 1e15),
        Value::Array(items) => items.iter().all(all_finite),
        Value::Object(map) => map.values().all(all_finite),
        // A number that is not finite is written as null.
        Value::Null => false,
        _ => true,
    }
}

fn shape_json(drawn: &Drawn) -> Value {
    let mut value = serde_json::to_value(&drawn.shape).unwrap_or_else(|_| json!({}));
    if let Value::Object(map) = &mut value {
        map.insert("color".to_owned(), json!(drawn.color));
    }
    value
}

//! Files and objects dropped on a graph: the nodes that use them, already naming them.
//!
//! `graph.node.fileChoices` lists what a file of the project (or an object of the scene, or a list
//! or map the visual script declares) can make in the graph in use, the likeliest first;
//! `graph.node.fromFile` makes one of them, as one undo step. The Graph panel offers the same when
//! a file is dropped on its canvas or chosen in the Project panel, and when a list or map is dragged
//! from the script's panel or placed from it (docs/graphs.md).

use std::path::{Component, Path, PathBuf};

use bayleaf_core::StableId;
use bayleaf_graph::{Catalog, Graph, Link, PinRef};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Mutates, Session, parse};

/// How far left of the dropped node the node feeding it goes (a Get Component, a Clip).
const FEEDER_OFFSET: [f32; 2] = [-260.0, 0.0];
/// How far below the first node each further node of one choice goes.
const ROW_OFFSET: f32 = 180.0;

/// One node a choice makes: its kind, where it goes from the drop, and the values it starts with.
#[derive(Clone, Debug, PartialEq)]
struct Planned {
    kind: &'static str,
    offset: [f32; 2],
    values: Vec<(&'static str, Value)>,
}

/// One way to use a dropped file or object: the nodes it makes and the links between them.
#[derive(Clone, Debug, PartialEq)]
pub struct DropChoice {
    /// The main node's kind label, English (the translation key).
    pub label: &'static str,
    /// What it names, after the label (an event, a parameter, a clip, a map), as the file says it.
    pub detail: Option<String>,
    /// Said beside the choice when the node does not name the file itself.
    pub note: Option<&'static str>,
    nodes: Vec<Planned>,
    /// Links between the nodes, by their place in `nodes`: from (node, output) to (node, input).
    links: Vec<(PlannedPin, PlannedPin)>,
}

/// A pin of a planned node: its place among the choice's nodes, and the pin's name.
type PlannedPin = (usize, &'static str);

impl DropChoice {
    fn one(label: &'static str, kind: &'static str, values: Vec<(&'static str, Value)>) -> Self {
        Self { label, detail: None, note: None, nodes: vec![Planned { kind, offset: [0.0, 0.0], values }], links: Vec::new() }
    }

    fn detail(mut self, detail: &str) -> Self {
        self.detail = Some(detail.to_owned());
        self
    }

    fn note(mut self, note: &'static str) -> Self {
        self.note = Some(note);
        self
    }

    /// The label and what it names, in English, for agents and the console.
    pub fn text(&self) -> String {
        match &self.detail {
            Some(detail) => format!("{}: {detail}", self.label),
            None => self.label.to_owned(),
        }
    }

    /// The node kinds it makes, the main one first.
    pub fn kinds(&self) -> Vec<&'static str> {
        self.nodes.iter().map(|n| n.kind).collect()
    }

    fn to_json(&self, index: usize) -> Value {
        json!({ "index": index, "label": self.text(), "kinds": self.kinds(), "note": self.note })
    }

    /// Makes the nodes in `graph` at `position`, linked; gives their ids, the main one first.
    fn make(&self, graph: &mut Graph, catalog: &Catalog, position: [f32; 2]) -> Result<Vec<u32>, bayleaf_graph::GraphError> {
        let mut ids = Vec::with_capacity(self.nodes.len());
        for planned in &self.nodes {
            let at = [position[0] + planned.offset[0], position[1] + planned.offset[1]];
            let id = graph.add_node(catalog, planned.kind, at)?;
            for (name, value) in &planned.values {
                graph.set_value(catalog, id, name, value.clone())?;
            }
            ids.push(id);
        }
        for ((from, output), (to, input)) in &self.links {
            if let (Some(from), Some(to)) = (ids.get(*from), ids.get(*to)) {
                graph.connect(catalog, Link { from: PinRef::new(*from, output), to: PinRef::new(*to, input) })?;
            }
        }
        Ok(ids)
    }
}

/// What was dropped: a file of the project by its path (relative to the project folder, with `/`),
/// an object of the scene by its name, or a list or map the visual script declares (a variable or
/// property) by its name.
#[derive(Clone, Debug, PartialEq)]
pub enum Dropped {
    File(String),
    Object(String),
    Collection(String),
}

/// The lower-case extension of `path`, or empty.
fn extension(path: &str) -> String {
    path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).filter(|e| !e.contains('/')).unwrap_or_default()
}

/// What kind of file a path names, as far as dropping it on a graph goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileKind {
    Script,
    Prefab,
    Sound,
    DataFile,
    DataShape,
    Enum,
    Scene,
    Interface,
    AnimationStates,
    KeyframeAnimation,
    InputMap,
    Image,
    Material,
    Model,
    TileSet,
    Other,
}

impl FileKind {
    fn of(path: &str) -> Self {
        let extension = extension(path);
        match extension.as_str() {
            "wasm" | "bscript" => Self::Script,
            crate::prefab_cmds::PREFAB_EXTENSION => Self::Prefab,
            bayleaf_scene::data::DATA_EXTENSION => Self::DataFile,
            bayleaf_scene::data::SHAPE_EXTENSION => Self::DataShape,
            bayleaf_scene::enums::EXTENSION => Self::Enum,
            bayleaf_scene::doc::EXTENSION => Self::Scene,
            bayleaf_interface::LAYOUT_EXTENSION => Self::Interface,
            "banim" => Self::AnimationStates,
            bayleaf_scene::timeline::EXTENSION => Self::KeyframeAnimation,
            crate::input_cmds::INPUT_EXTENSION => Self::InputMap,
            "bmaterial" => Self::Material,
            bayleaf_scene::tiles::EXTENSION => Self::TileSet,
            e if bayleaf_scene::components::SOUND_EXTENSIONS.contains(&e) => Self::Sound,
            e if bayleaf_render::assets::IMAGE_EXTENSIONS.contains(&e) => Self::Image,
            e if bayleaf_render::assets::MODEL_EXTENSIONS.contains(&e) => Self::Model,
            _ => Self::Other,
        }
    }
}

/// Whether a graph of `domain` makes a node for `dropped`, by its kind only (without reading the
/// file): `Err` says why not. The Graph panel asks this while a file is dragged over it.
pub fn takes(domain: &str, dropped: &Dropped) -> Result<(), String> {
    let path = match dropped {
        Dropped::Object(_) if domain == "script" => return Ok(()),
        Dropped::Object(_) => return Err("Only visual scripts take objects from the hierarchy".to_owned()),
        Dropped::Collection(_) if domain == "script" => return Ok(()),
        Dropped::Collection(_) => return Err("Only visual scripts have lists and maps of their own".to_owned()),
        Dropped::File(path) => path,
    };
    if Path::new(path).components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err("Only the project's own files make nodes".to_owned());
    }
    match (domain, FileKind::of(path)) {
        ("script", FileKind::Material | FileKind::Model | FileKind::TileSet) => {
            Err("No visual script node takes this file yet: Set Component Values sets only number, vector, colour and true/false fields".to_owned())
        }
        ("script", FileKind::Other) => Err("No visual script node uses this kind of file".to_owned()),
        ("script", _) | ("material", FileKind::Image) | ("animation", FileKind::Model) => Ok(()),
        ("material", _) => Err("A material takes only images, as Image nodes".to_owned()),
        ("animation", _) => Err("Animation states take only models, as a state playing one of the model's clips".to_owned()),
        ("behaviour", _) => Err("Behaviour trees make no nodes from files".to_owned()),
        _ => Err("No node of this graph uses this kind of file".to_owned()),
    }
}

/// The ways a graph of `domain` (in `session`, for the project's files) uses `dropped`, the
/// likeliest first; `graph` is the graph they go into (to keep a new state's name its own).
pub fn choices(session: &Session, graph: &Graph, dropped: &Dropped) -> Result<Vec<DropChoice>, String> {
    takes(&graph.domain, dropped)?;
    let path = match dropped {
        Dropped::Object(name) => return Ok(vec![DropChoice::one("Find Object Named", "findNamed", vec![("name", json!(name))]).detail(name)]),
        Dropped::Collection(name) => return collection_choices(graph, name),
        Dropped::File(path) => path,
    };
    let full = session.script_dir().join(path);
    let file = json!(path);
    let found = match (graph.domain.as_str(), FileKind::of(path)) {
        (_, FileKind::Script) => script_choices(session, path, &full),
        (_, FileKind::Prefab) => vec![DropChoice::one("Spawn Prefab", "spawn", vec![("prefab", file)])],
        (_, FileKind::Sound) => vec![DropChoice::one("Play Sound At", "playSoundAt", vec![("sound", file)])],
        (_, FileKind::DataFile) => {
            let read = bayleaf_scene::data::DataFile::load(&full).map_err(|e| e.to_string())?;
            let mut values = vec![("file", file)];
            if !read.shape.is_empty() {
                values.push(("shape", json!(read.shape)));
                if let Ok(fields) = shape_fields(&session.script_dir().join(&read.shape)) {
                    values.push(("fields", json!(fields)));
                }
            }
            vec![DropChoice::one("Data File", "dataFile", values)]
        }
        (_, FileKind::DataShape) => {
            let fields = shape_fields(&full)?;
            vec![DropChoice::one("Data File", "dataFile", vec![("shape", file), ("fields", json!(fields))])]
        }
        (_, FileKind::Enum) => vec![DropChoice::one("Enum Value", "enumValue", vec![("enum", file), ("value", json!(0))])],
        (_, FileKind::Scene) => vec![
            DropChoice::one("Load Scene", "loadScene", vec![("scene", file.clone())]),
            DropChoice::one("Unload Scene", "unloadScene", vec![("scene", file)]),
        ],
        (_, FileKind::Interface) => vec![DropChoice::one("Add Interface Element", "addInterfaceElement", vec![("what", file)])],
        (_, FileKind::AnimationStates) => animation_choices(&full)?,
        (_, FileKind::KeyframeAnimation) => vec![
            DropChoice::one("Play Keyframe Animation", "playKeyframes", Vec::new())
                .note("Plays the keyframe animation of the object linked in (else this object's); it does not name the file"),
        ],
        (_, FileKind::InputMap) => input_choices(session, path)?,
        ("material", FileKind::Image) => vec![DropChoice::one("Image", "texture", vec![("image", file)])],
        (_, FileKind::Image) => vec![DropChoice::one("Set Sprite Image", "setSpriteImage", vec![("image", file)])],
        ("animation", FileKind::Model) => clip_choices(graph, &full)?,
        _ => Vec::new(),
    };
    // Nodes of modules the project turned off are not offered.
    let script = graph.domain == bayleaf_script::visual::CATALOG.domain;
    let offered: Vec<DropChoice> =
        found.into_iter().filter(|c| !script || c.nodes.iter().all(|n| crate::modules::node_off(session, n.kind).is_none())).collect();
    if offered.is_empty() {
        return Err("No node of this graph uses this file now (a module it needs may be off)".to_owned());
    }
    Ok(offered)
}

/// A list or map the script declares: Get List (or Get Map) naming it, then each node that works on
/// one, with a Get List (or Get Map) naming it linked into its List (or Map) pin, to its left.
fn collection_choices(graph: &Graph, name: &str) -> Result<Vec<DropChoice>, String> {
    use bayleaf_graph::Shape;
    let declared = graph.variable(name).map(|v| (v.ty, v.shape, v.key)).or_else(|| graph.property(name).map(|p| (p.ty, p.shape, p.key)));
    let Some((ty, shape, key)) = declared.filter(|(_, shape, _)| !shape.is_single()) else {
        return Err(format!("{name} is not a list or map of this script"));
    };
    let visual = bayleaf_script::visual::catalog();
    let (kinds, getter, pin): (&[&str], &'static str, &'static str) =
        if shape == Shape::Map { (&bayleaf_script::visual::MAP_KINDS, "getMap", "map") } else { (&bayleaf_script::visual::LIST_KINDS, "getList", "list") };
    let item = json!([ty.code(), key.code()]);
    let get = Planned { kind: getter, offset: FEEDER_OFFSET, values: vec![("name", json!(name)), ("item", item.clone())] };
    Ok(visual
        .nodes
        .iter()
        .filter(|d| kinds.contains(&d.kind))
        .map(|def| {
            if def.kind == getter {
                return DropChoice::one(def.label, getter, vec![("name", json!(name)), ("item", item.clone())]).detail(name);
            }
            DropChoice {
                label: def.label,
                detail: Some(name.to_owned()),
                note: None,
                nodes: vec![Planned { kind: def.kind, offset: [0.0, 0.0], values: vec![("item", item.clone())] }, get.clone()],
                links: vec![((1, pin), (0, pin))],
            }
        })
        .collect())
}

/// The fields of a data shape, as a Data File node keeps them (`name:type`).
fn shape_fields(path: &Path) -> Result<Vec<String>, String> {
    let shape = bayleaf_scene::data::DataShape::load(path).map_err(|e| e.to_string())?;
    Ok(shape.fields.iter().map(|f| format!("{}:{}", f.name, f.code)).collect())
}

/// The properties a script declares, as Get Component keeps them in its `fields`: numbers by name,
/// other types as `name:type`; text and object properties, lists and maps have no pin.
pub fn component_fields(properties: &[bayleaf_scene::components::DeclaredProperty]) -> Vec<String> {
    properties
        .iter()
        .filter(|p| p.shape == bayleaf_scene::components::PropertyShape::Single)
        .filter_map(|p| match p.ty.code() {
            "number" => Some(p.name.clone()),
            "text" | "object" => None,
            code => Some(format!("{}:{code}", p.name)),
        })
        .collect()
}

/// A script: Get Component naming it (its properties as pins), Try Get Component, Set Component Values,
/// and for each event it declares a Trigger Component Event and a Subscribe to Event, each fed by a
/// Get Component. A script that cannot be read yet (not built) gives the first three, without pins.
fn script_choices(session: &Session, module: &str, full: &Path) -> Vec<DropChoice> {
    let name = bayleaf_scene::components::ScriptRef { module: module.to_owned(), properties: Default::default() }.display_name();
    let file = full.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let described = bayleaf_script::module_bytes(full)
        .map_err(|e| e.to_string())
        .and_then(|bytes| bayleaf_script::ScriptHost::new().describe_all(&file, &bytes).map_err(|e| e.to_string()));
    // The scripts it derives from, read from the project only when it says it has a base.
    let bases = match &described {
        Ok(d) if d.base.is_some() => crate::component_types::bases_of(&crate::component_types::project_scripts(session), &name),
        _ => Vec::new(),
    };
    let (fields, events, unread) = match described {
        Ok(d) => (component_fields(&d.properties), d.events, false),
        Err(_) => (Vec::new(), Vec::new(), true),
    };
    let component = |label: &'static str, kind: &'static str| {
        let choice = DropChoice::one(label, kind, vec![("fields", json!(fields)), ("component", json!(name)), ("bases", json!(bases))]).detail(&name);
        if unread { choice.note("The script cannot be read yet (it may need building), so its properties show once it can") } else { choice }
    };
    let get =
        Planned { kind: "getComponent", offset: FEEDER_OFFSET, values: vec![("fields", json!(fields)), ("component", json!(name)), ("bases", json!(bases))] };
    let mut out =
        vec![component("Get Component", "getComponent"), component("Try Get Component", "tryGetComponent"), component("Set Component Values", "setComponent")];
    for event in &events {
        let values = |kind: &'static str, row: f32| Planned {
            kind,
            offset: [0.0, row * ROW_OFFSET],
            values: vec![("params", json!(event.params)), ("script", json!(name)), ("event", json!(event.name))],
        };
        out.push(DropChoice {
            label: "Trigger Component Event",
            detail: Some(format!("{name} · {}", event.name)),
            note: None,
            nodes: vec![values("triggerComponentEvent", 0.0), get.clone()],
            links: vec![((1, "component"), (0, "component"))],
        });
        out.push(DropChoice {
            label: "Subscribe to Event",
            detail: Some(format!("{name} · {}", event.name)),
            note: None,
            nodes: vec![values("subscribeEvent", 0.0), get.clone(), values("componentEventStart", 1.0)],
            links: vec![((1, "component"), (0, "component"))],
        });
    }
    out
}

/// Animation states: Set Animation Number, Set Animation Flag or Trigger Animation for each of
/// their parameters, then Animation State.
fn animation_choices(full: &Path) -> Result<Vec<DropChoice>, String> {
    let text = bayleaf_core::files::read_to_string(full).map_err(|e| format!("{}: {e}", full.display()))?;
    let states = Graph::from_json(&text, bayleaf_graph::registered(&bayleaf_animation::states::CATALOG)).map_err(|e| format!("{}: {e}", full.display()))?;
    let mut out: Vec<DropChoice> = Vec::new();
    for node in &states.nodes {
        let (label, kind) = match node.kind.as_str() {
            "number" => ("Set Animation Number", "setAnimationNumber"),
            "flag" => ("Set Animation Flag", "setAnimationFlag"),
            "trigger" => ("Trigger Animation", "triggerAnimation"),
            _ => continue,
        };
        let Some(name) = node.values.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()) else { continue };
        let choice = DropChoice::one(label, kind, vec![("parameter", json!(name))]).detail(name);
        if !out.contains(&choice) {
            out.push(choice);
        }
    }
    out.push(
        DropChoice::one("Animation State", "animationState", Vec::new())
            .note("Reads the state of the object linked in (else this object's); it does not name the file"),
    );
    Ok(out)
}

/// An Input Map: Set Input Map for each of its maps, then Action, On Action Pressed and On Action
/// Released for each action, by `Map/Action`.
fn input_choices(session: &Session, path: &str) -> Result<Vec<DropChoice>, String> {
    let asset = crate::input_cmds::read_asset(session, Path::new(path))?;
    let mut out: Vec<DropChoice> =
        asset.maps.iter().map(|m| DropChoice::one("Set Input Map", "setInputMap", vec![("map", json!(m.name))]).detail(&m.name)).collect();
    for map in &asset.maps {
        for action in &map.actions {
            let named = format!("{}/{}", map.name, action.name);
            for (label, kind) in [("Action", "action"), ("On Action Pressed", "actionPressed"), ("On Action Released", "actionReleased")] {
                out.push(DropChoice::one(label, kind, vec![("action", json!(named))]).detail(&named));
            }
        }
    }
    Ok(out)
}

/// A model, in animation states: a State playing each of its clips, by a Clip linked into it. The
/// state takes the clip's name (letters, digits and `_`), made its own in the graph.
fn clip_choices(graph: &Graph, full: &Path) -> Result<Vec<DropChoice>, String> {
    let model = bayleaf_render::assets::load_model(full)?;
    let clips: Vec<String> = model.skeleton.iter().flat_map(|s| s.animations.iter().map(|a| a.name.clone())).collect();
    if clips.is_empty() {
        return Err("The model has no clips to play".to_owned());
    }
    let taken: Vec<&str> = graph.nodes.iter().filter(|n| n.kind == "state").filter_map(|n| n.values.get("name").and_then(Value::as_str)).collect();
    let mut named: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for clip in clips {
        let base: String = clip.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).take(56).collect();
        let base = if base.trim_matches('_').is_empty() { "State".to_owned() } else { base };
        let state = (1..)
            .map(|n| if n == 1 { base.clone() } else { format!("{base}_{n}") })
            .find(|s| !taken.contains(&s.as_str()) && !named.contains(s))
            .unwrap_or(base);
        named.push(state.clone());
        out.push(DropChoice {
            label: "State",
            detail: Some(clip.clone()),
            note: None,
            nodes: vec![
                Planned { kind: "state", offset: [0.0, 0.0], values: vec![("name", json!(state))] },
                Planned { kind: "clip", offset: FEEDER_OFFSET, values: vec![("clip", json!(clip))] },
            ],
            links: vec![((1, "motion"), (0, "motion"))],
        });
    }
    Ok(out)
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        crate::graph_cmds::spec(
            "graph.node.fileChoices",
            "Nodes for a File",
            "{path} (a file of the project, relative to its folder), {object} (an object of the scene) or {variable} (a list or map variable or property of the visual script in use): the nodes the graph in use can make that use it, the likeliest first: {choices: [{index, label, kinds, note?}]}; note says when a node does not name the file itself. For a list or map: Get List (or Get Map) naming it, then each list (or map) node with a Get List (or Get Map) naming it linked in",
            Mutates::No,
            file_choices,
        ),
        crate::graph_cmds::spec(
            "graph.node.fromFile",
            "Add Node for a File",
            "{path}, {object} or {variable}, {position: [x, y], choice?}: makes the nodes of choice (an index from graph.node.fileChoices; the first when left out) already naming the file, object, list or map, linked, as one undo step; returns {node, nodes, label}",
            Mutates::Graph,
            from_file,
        ),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChoicesParams {
    #[serde(default)]
    path: Option<PathBuf>,
    #[serde(default)]
    object: Option<StableId>,
    #[serde(default)]
    variable: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FromParams {
    #[serde(default)]
    path: Option<PathBuf>,
    #[serde(default)]
    object: Option<StableId>,
    #[serde(default)]
    variable: Option<String>,
    #[serde(default)]
    position: [f32; 2],
    #[serde(default)]
    choice: usize,
}

/// What `path`, `object` or `variable` names, checked: a file inside the project folder that may be
/// read, kept relative to it with `/`; an object of the scene, by its name; or a list or map of the
/// visual script, by its name (`choices` checks it is one).
fn dropped(session: &Session, path: Option<PathBuf>, object: Option<StableId>, variable: Option<String>) -> Result<Dropped, CommandError> {
    match (path, object, variable) {
        (None, None, Some(name)) => Ok(Dropped::Collection(name)),
        (Some(path), None, None) => {
            let base = session.script_dir();
            let relative = if path.is_absolute() {
                path.strip_prefix(&base).map(Path::to_path_buf).map_err(|_| CommandError::BadParams("name a file inside the project folder".to_owned()))?
            } else {
                path
            };
            if relative.components().any(|c| !matches!(c, Component::Normal(_))) || relative.as_os_str().is_empty() {
                return Err(CommandError::BadParams("name a file inside the project folder, relative to it".to_owned()));
            }
            let full = session.allowed(&base.join(&relative), Access::Read)?;
            let text = relative.to_string_lossy().replace('\\', "/");
            // A Rust script dragged before it is built is named by the module it builds to.
            if !full.is_file() && extension(&text) != "wasm" {
                return Err(CommandError::Said(crate::msg!("there is no file {path}", path = text)));
            }
            Ok(Dropped::File(text))
        }
        (None, Some(id), None) => {
            let name = session.scene().name(id).ok_or_else(|| CommandError::Said(crate::msg!("there is no object {id}", id = id)))?;
            Ok(Dropped::Object(name.to_owned()))
        }
        _ => Err(CommandError::BadParams("give one of path, object and variable".to_owned())),
    }
}

fn file_choices(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ChoicesParams = parse(params)?;
    let what = dropped(session, p.path, p.object, p.variable)?;
    let doc = session.graph.as_ref().ok_or_else(|| CommandError::Failed(crate::graph_cmds::NO_GRAPH.to_owned()))?;
    let found = choices(session, &doc.graph, &what).map_err(CommandError::Failed)?;
    Ok(json!({ "choices": found.iter().enumerate().map(|(i, c)| c.to_json(i)).collect::<Vec<_>>() }))
}

fn from_file(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: FromParams = parse(params)?;
    let what = dropped(session, p.path, p.object, p.variable)?;
    let doc = session.graph.as_ref().ok_or_else(|| CommandError::Failed(crate::graph_cmds::NO_GRAPH.to_owned()))?;
    let found = choices(session, &doc.graph, &what).map_err(CommandError::Failed)?;
    let choice = found.get(p.choice).ok_or_else(|| CommandError::BadParams(format!("choice {} is not one of the {} offered", p.choice, found.len())))?;
    let doc = session.graph.as_mut().ok_or_else(|| CommandError::Failed(crate::graph_cmds::NO_GRAPH.to_owned()))?;
    let catalog = doc.catalog().ok_or_else(|| CommandError::Said(crate::msg!("unknown graph domain")))?;
    // Made on a copy, so a node that cannot take a value leaves the graph as it was.
    let mut trial = doc.graph.clone();
    let ids = choice.make(&mut trial, catalog, p.position).map_err(|e| CommandError::Failed(e.to_string()))?;
    doc.graph = trial;
    Ok(json!({ "node": ids.first(), "nodes": ids, "label": choice.text() }))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::{CommandRegistry, Session};

    /// A session whose scene is saved in a new folder of its own, so its files are the project's.
    fn project(name: &str) -> (CommandRegistry, Session, std::path::PathBuf) {
        let registry = CommandRegistry::with_builtins();
        let mut session = Session::default();
        let dir = std::env::temp_dir().join(format!("bayleaf-graph-drop-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("main.bscene")})).unwrap();
        (registry, session, dir)
    }

    fn nodes(session: &Session) -> usize {
        session.graph().unwrap().graph.nodes.len()
    }

    fn made_node(session: &Session, made: &Value) -> bayleaf_graph::Node {
        session.graph().unwrap().graph.node(u32::try_from(made["node"].as_u64().unwrap()).unwrap()).unwrap().clone()
    }

    fn labels(registry: &CommandRegistry, session: &mut Session, params: Value) -> Vec<String> {
        let listed = registry.execute(session, "graph.node.fileChoices", &params).unwrap();
        listed["choices"].as_array().unwrap().iter().map(|c| c["label"].as_str().unwrap().to_owned()).collect()
    }

    #[test]
    fn a_dropped_prefab_makes_a_spawn_naming_it_as_one_undo_step() {
        let (registry, mut session, dir) = project("prefab");
        std::fs::create_dir_all(dir.join("things")).unwrap();
        std::fs::write(dir.join("things/crate.bprefab"), "{}").unwrap();
        registry.execute(&mut session, "graph.new", &json!({"domain": "script"})).unwrap();
        let before = (nodes(&session), session.history().len());
        let made = registry.execute(&mut session, "graph.node.fromFile", &json!({"path": "things/crate.bprefab", "position": [100, 50]})).unwrap();
        let node = made_node(&session, &made);
        assert_eq!(node.kind, "spawn");
        assert_eq!(node.values.get("prefab"), Some(&json!("things/crate.bprefab")), "the node already names the file");
        assert_eq!(session.history().len(), before.1 + 1, "one undo step");
        registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
        assert_eq!(nodes(&session), before.0, "undo takes the node away");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_script_offers_its_component_first_and_an_event_choice_makes_its_linked_nodes_in_one_step() {
        let (registry, mut session, dir) = project("script");
        registry.execute(&mut session, "graph.new", &json!({"domain": "script"})).unwrap();
        registry.execute(&mut session, "graph.property.add", &json!({"name": "speed", "type": "number"})).unwrap();
        registry.execute(&mut session, "graph.event.add", &json!({"name": "Hit"})).unwrap();
        registry.execute(&mut session, "graph.save", &json!({"path": dir.join("enemy.bscript")})).unwrap();
        registry.execute(&mut session, "graph.new", &json!({"domain": "script"})).unwrap();

        let offered = labels(&registry, &mut session, json!({"path": "enemy.bscript"}));
        assert!(offered[0].starts_with("Get Component"), "reading the script is the likeliest: {offered:?}");
        let subscribe = offered.iter().position(|l| l.starts_with("Subscribe to Event") && l.ends_with("Hit")).expect("its event is offered");

        let before = (nodes(&session), session.history().len());
        let made = registry.execute(&mut session, "graph.node.fromFile", &json!({"path": "enemy.bscript", "position": [0, 0], "choice": subscribe})).unwrap();
        let ids: Vec<u64> = made["nodes"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
        assert!(ids.len() > 1, "a subscription comes with the Get Component that feeds it");
        let graph = &session.graph().unwrap().graph;
        let get = graph.nodes.iter().find(|n| ids.contains(&u64::from(n.id)) && n.kind == "getComponent").expect("a Get Component");
        assert!(get.values["fields"].as_array().unwrap().contains(&json!("speed")), "its properties are pins");
        assert!(graph.links.iter().any(|l| l.from.node == get.id && ids.contains(&u64::from(l.to.node))), "it feeds the new nodes");
        assert_eq!(session.history().len(), before.1 + 1, "every node of the choice in one undo step");
        registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
        assert_eq!(nodes(&session), before.0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn animation_states_offer_their_parameters_and_take_a_model_as_a_state_per_clip() {
        let (registry, mut session, dir) = project("animation");
        registry.execute(&mut session, "graph.new", &json!({"domain": "animation"})).unwrap();
        let added = registry.execute(&mut session, "graph.node.add", &json!({"kind": "trigger", "position": [0, 0]})).unwrap();
        registry.execute(&mut session, "graph.node.set", &json!({"node": added["node"], "name": "name", "value": "jump"})).unwrap();
        registry.execute(&mut session, "graph.save", &json!({"path": dir.join("hero.banim")})).unwrap();
        bayleaf_render::assets::fixtures::skinned_figure(&dir, "figure", 0.4, "Walk Cycle").unwrap();

        // In animation states, a model's clip is a state that plays it.
        let before = nodes(&session);
        let made = registry.execute(&mut session, "graph.node.fromFile", &json!({"path": "figure.gltf", "position": [0, 0]})).unwrap();
        let state = made_node(&session, &made);
        let graph = &session.graph().unwrap().graph;
        assert_eq!(state.kind, "state");
        assert!(graph.links.iter().any(|l| l.to.node == state.id), "a clip plays in it");
        assert!(nodes(&session) > before);
        let problems = crate::graph_cmds::problems(graph);
        assert!(problems.iter().all(|p| p.node != Some(state.id)), "the state is whole: {problems:?}");

        // In a visual script, animation states give their parameters, then the node that reads the state.
        registry.execute(&mut session, "graph.new", &json!({"domain": "script"})).unwrap();
        let offered = labels(&registry, &mut session, json!({"path": "hero.banim"}));
        assert!(offered.iter().any(|l| l.starts_with("Trigger Animation") && l.ends_with("jump")), "{offered:?}");
        assert!(offered.last().is_some_and(|l| l.starts_with("Animation State")), "{offered:?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_object_from_the_scene_is_found_by_its_name() {
        let (registry, mut session, dir) = project("object");
        let door = registry.execute(&mut session, "scene.object.create", &json!({"name": "Front Door"})).unwrap()["id"].clone();
        registry.execute(&mut session, "graph.new", &json!({"domain": "script"})).unwrap();
        let made = registry.execute(&mut session, "graph.node.fromFile", &json!({"object": door, "position": [0, 0]})).unwrap();
        let node = made_node(&session, &made);
        assert_eq!((node.kind.as_str(), node.values.get("name")), ("findNamed", Some(&json!("Front Door"))));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_file_the_graph_cannot_use_is_refused_with_the_reason_and_changes_nothing() {
        let (registry, mut session, dir) = project("refused");
        std::fs::write(dir.join("bang.wav"), b"RIFF").unwrap();
        std::fs::write(dir.join("stone.bmaterial"), "{}").unwrap();
        registry.execute(&mut session, "graph.new", &json!({"domain": "material"})).unwrap();
        let before = session.graph().cloned();
        for params in [json!({"path": "bang.wav"}), json!({"path": "../bang.wav"}), json!({"path": "missing.png"})] {
            let error = registry.execute(&mut session, "graph.node.fromFile", &params).unwrap_err();
            assert!(!error.to_string().is_empty(), "says why for {params}");
            assert_eq!(session.graph().cloned(), before, "{params} changed the graph");
        }
        registry.execute(&mut session, "graph.new", &json!({"domain": "script"})).unwrap();
        assert!(registry.execute(&mut session, "graph.node.fileChoices", &json!({"path": "stone.bmaterial"})).is_err(), "no script node takes a material yet");
        assert!(registry.execute(&mut session, "graph.node.fileChoices", &json!({"path": "bang.wav"})).is_ok(), "a script plays a sound");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// What dragging a map from the script's panel onto the canvas does: Set Map Value with a Get
    /// Map of it linked in, to its left, in one undo step; Get Map alone is offered first.
    #[test]
    fn a_map_of_the_script_makes_its_node_with_a_get_map_linked_in_as_one_undo_step() {
        let registry = CommandRegistry::with_builtins();
        let mut session = Session::default();
        registry.execute(&mut session, "graph.new", &json!({"domain": "script"})).unwrap();
        registry.execute(&mut session, "graph.variable.add", &json!({"name": "ammo", "type": "wholeNumber", "shape": "map"})).unwrap();
        registry.execute(&mut session, "graph.variable.add", &json!({"name": "speed", "type": "number"})).unwrap();
        let offered = labels(&registry, &mut session, json!({"variable": "ammo"}));
        assert_eq!(offered.first().map(String::as_str), Some("Get Map: ammo"), "{offered:?}");
        let set = offered.iter().position(|l| l == "Set Map Value: ammo").expect("Set Map Value is offered");
        let before = (nodes(&session), session.history().len());
        let made = registry.execute(&mut session, "graph.node.fromFile", &json!({"variable": "ammo", "position": [400, 100], "choice": set})).unwrap();
        let node = made_node(&session, &made);
        let graph = &session.graph().unwrap().graph;
        assert_eq!(node.kind, "mapSet");
        let get = graph.link_into(node.id, "map").and_then(|l| graph.node(l.from.node)).expect("a Get Map is linked into Map");
        assert_eq!((get.kind.as_str(), get.values.get("name")), ("getMap", Some(&json!("ammo"))));
        assert!(get.position[0] < node.position[0], "to its left");
        let (_, def) = graph.node_def(&bayleaf_script::visual::CATALOG, node.id).unwrap();
        assert_eq!(def.input("value").map(|p| p.ty), Some(bayleaf_graph::PinType::Int), "it holds what the map holds");
        assert_eq!(session.history().len(), before.1 + 1, "both nodes in one undo step");
        registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
        assert_eq!(nodes(&session), before.0);
        // One value is no list or map, and a material has no lists of its own.
        assert!(registry.execute(&mut session, "graph.node.fromFile", &json!({"variable": "speed"})).is_err());
        registry.execute(&mut session, "graph.new", &json!({"domain": "material"})).unwrap();
        assert!(registry.execute(&mut session, "graph.node.fileChoices", &json!({"variable": "ammo"})).is_err());
    }
}

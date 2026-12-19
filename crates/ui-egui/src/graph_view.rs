//! The graph editor: material graphs and visual scripts on a pannable, zoomable canvas.
//!
//! Every change goes through the `graph.*` commands. Mouse: drag a node's title to move it, drag
//! from a pin to another pin to link them (or into empty space to add a linked node), right-click
//! the canvas to add a node, hold the right (or middle) button to pan, even over a node, the mouse
//! wheel to zoom, drag the left button over the background to select the nodes in a box, Ctrl +
//! click to select several. Keyboard: Ctrl + Plus, Minus and 0 zoom in, out and to every node; Ctrl+C, Ctrl+V and
//! Ctrl+D copy, paste and duplicate the selected nodes; Tab moves
//! between nodes, pins and fields; arrows move the focused node; Delete removes the selected nodes; Enter on a pin
//! starts a link and Enter on a second pin completes it (Escape cancels). Comment boxes sit behind
//! the nodes: their title moves them with the nodes inside (arrows), Ctrl + arrows resize, Enter
//! edits the text. A material graph shows a preview of the material on a sphere. A file dropped
//! from the Project panel (or an object from the hierarchy) makes the node that uses it (`drop`).

use std::collections::HashMap;

use crate::i18n::tl;
use bayleaf_engine::graph::{Catalog, Graph, Node, NodeDef, PinDef, PinDefault, PinRef, PinType, Problem, SettingKind};
use egui::{Color32, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};

use crate::Editor;
use crate::drag_wrap::WrapDrag;
use crate::theme::{self, Tokens};

mod debug;
mod drop;

/// Node width, title height and row height, in canvas units.
const NODE_WIDTH: f32 = 220.0;
const TITLE: f32 = 28.0;
const ROW: f32 = 24.0;
const PIN_RADIUS: f32 = 5.5;
/// Room between a node's edge and its labels and fields.
const FIELD_INSET: f32 = 12.0;
/// Room between a label and the field after it.
const FIELD_GAP: f32 = 8.0;
/// Room inside a node's text field, small enough that it keeps to its row and fields in rows
/// one under another stay apart.
const FIELD_MARGIN: egui::Margin = egui::Margin::symmetric(4, 1);
/// Arrow-key step for moving a node; Shift moves finely.
const NUDGE: f32 = 20.0;

/// Where a link drag or a keyboard link started.
#[derive(Clone, Debug, PartialEq)]
struct PinPick {
    pin: PinRef,
    output: bool,
    ty: PinType,
}

/// The add-node popup.
struct AddMenu {
    /// Canvas position of the new node.
    at: Pos2,
    /// Screen position of the popup.
    screen: Pos2,
    search: String,
    /// Link the new node to this pin.
    from: Option<PinPick>,
    focus_search: bool,
    /// True on the frame the menu opens.
    fresh: bool,
    /// The nodes a component dragged from a typed pin goes into as its type's own (its bases' too),
    /// read from the project once as the menu opens.
    type_nodes: Option<Vec<bayleaf_engine::script::visual::TypeNode>>,
}

/// The graph editor's own state, kept between frames.
pub(crate) struct GraphView {
    /// The data shapes and data files Data File nodes name, read again when they change on disk.
    data_files: FileCache,
    /// The part of the canvas in view.
    pub(crate) scene_rect: Rect,
    /// The visual script's panel of variables, properties and menu path.
    script_panel: crate::script_panel::ScriptPanel,
    /// The behaviour tree's panel of values and, while playing, what the tree does.
    tree_panel: crate::behaviour_panel::TreePanel,
    /// While a behaviour tree plays: each node's mark (running, or what it gave last), by node id.
    marks: HashMap<u32, crate::behaviour_panel::Mark>,
    /// The selected nodes; Ctrl + click adds or takes one out.
    pub(crate) selected: Vec<u32>,
    /// A link being dragged with the mouse.
    drag: Option<PinPick>,
    /// A link started from the keyboard, waiting for its second pin.
    picked: Option<PinPick>,
    add_menu: Option<AddMenu>,
    /// Gives a node keyboard focus next frame (after adding it, or from the problem list).
    focus_node: Option<u32>,
    /// Which graph the view was set up for, so opening another one resets the view.
    shown: Option<(String, Option<std::path::PathBuf>)>,
    /// A node or pin had keyboard focus last frame; plain keys (Delete, arrows) then belong to the graph.
    pub focused: bool,
    /// A comment whose text is being typed, and the text so far.
    editing_comment: Option<(u32, String)>,
    /// Gives a comment's title keyboard focus next frame.
    focus_comment: Option<u32>,
    /// Shows the material preview in the canvas corner.
    show_preview: bool,
    /// The material preview's renderer, kept when another graph opens.
    preview: Option<Preview>,
    /// What a search node can look for, gathered each frame while a script graph is shown.
    search: SearchChoices,
    /// Nodes being dragged: where the pointer was on the canvas when the drag began, and where
    /// each moving node was then, so they follow the pointer exactly.
    moving: Option<Moving>,
    /// A selection box being dragged on the background, from this point on the screen.
    boxing: Option<Pos2>,
    /// The graph panel (canvas, script panel, toolbar) was pressed last, so Delete, the clipboard keys
    /// and Ctrl+S act on the graph.
    pub(crate) active: bool,
    /// Where the graph panel is, when it was shown this frame.
    pub(crate) panel_rect: Option<Rect>,
    /// The nodes a file or object dropped on the canvas can make, when several fit.
    drop_menu: Option<drop::DropMenu>,
    /// A file of the project chosen in the Project panel's Add to Graph, offered once the canvas shows.
    pending_drop: Option<String>,
    /// A saved visual script: its breakpoints, and while it plays what the watched object's script does.
    debug: Option<debug::Live>,
}

/// Nodes being dragged: where the pointer was on the canvas when the drag began, and each moving
/// node's position then.
type Moving = (Pos2, Vec<(u32, [f32; 2])>);

/// The components, project scripts and scene tags a Find Object With, Count Objects With or For
/// Each Object With node can name.
#[derive(Default)]
struct SearchChoices {
    components: Vec<&'static str>,
    /// The project's scripts by name, with the properties each declares (empty when they cannot be read).
    scripts: Vec<(String, Vec<String>)>,
    /// The events each of the project's scripts declares, by the script's name.
    events: Vec<(String, Vec<bayleaf_engine::script::DeclaredEvent>)>,
    /// The scripts each of the project's scripts derives from, nearest first, by the script's name.
    bases: Vec<(String, Vec<String>)>,
    /// The functions each of the project's scripts lets others call, by the script's name.
    functions: Vec<(String, Vec<bayleaf_engine::script::DeclaredFunction>)>,
    /// The scripts on the objects that run the open behaviour tree, by name: whose functions its
    /// Run Function calls (empty when no object runs it).
    tree_scripts: Vec<String>,
    tags: Vec<String>,
    /// The project's enums, and those Enum Value nodes name, read (or why they cannot be).
    enum_files: Vec<String>,
    enums: Vec<(String, Result<bayleaf_engine::scene::enums::EnumList, String>)>,
    /// The project's files each file setting of the graph's nodes can name (the extensions its
    /// description gives), by the setting's name; and `data` for Data File's input.
    files: Vec<(&'static str, Vec<String>)>,
}

/// Whether `path` is a file of the kind the file input named after `setting` (one of
/// [`FILE_PINS`]) takes.
fn file_setting_takes(setting: &str, path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let extension = lower.rsplit_once('.').map_or("", |(_, e)| e);
    match setting {
        "scene" => extension == "bscene",
        "prefab" => extension == "bprefab",
        "shape" => extension == "bshape",
        "sound" => bayleaf_engine::scene::components::SOUND_EXTENSIONS.contains(&extension),
        "image" => bayleaf_render::assets::IMAGE_EXTENSIONS.contains(&extension),
        _ => false,
    }
}

/// The text inputs that name a file, by node kind and pin, with the kind of file they take (as
/// [`file_setting_takes`] names it): a file of that kind dropped on one fills it.
const FILE_PINS: [(&str, &str, &str); 3] = [("spawn", "file", "prefab"), ("playSoundAt", "file", "sound"), ("setSpriteImage", "file", "image")];

/// The file setting whose kind of file the input `pin` of a `kind` node takes, when it names a file.
fn file_pin(kind: &str, pin: &str) -> Option<&'static str> {
    FILE_PINS.iter().find(|(k, p, _)| *k == kind && *p == pin).map(|(.., setting)| *setting)
}

/// The node kinds that read or set a component's fields, named in their `component` setting.
const COMPONENT_KINDS: [&str; 3] = ["getComponent", "tryGetComponent", "setComponent"];
/// The node kinds that name a component type in a setting, and which setting.
const TYPED_KINDS: [(&str, &str); 4] =
    [("getComponent", "component"), ("tryGetComponent", "component"), ("setComponent", "component"), ("asComponent", "type")];

/// Keeps the line of bases of nodes that name a script's type in step with what the scripts
/// declare now: one edit per node that changed, so it undoes; links its new type no longer fits go.
fn refresh_script_bases(editor: &mut Editor, graph: &Graph, search: &SearchChoices) {
    for node in &graph.nodes {
        let Some((_, setting)) = TYPED_KINDS.iter().find(|(kind, _)| *kind == node.kind) else { continue };
        let Some(name) = node.values.get(*setting).and_then(Value::as_str) else { continue };
        if bayleaf_engine::script::visual::builtin_named(name).is_some() {
            continue;
        }
        let Some((script, bases)) = search.bases.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) else { continue };
        let kept: Vec<String> =
            node.values.get("bases").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default();
        if *bases != kept && editor.dispatch("graph.node.set", &json!({ "node": node.id, "name": "bases", "value": bases }), None).is_some() {
            editor.status = crate::i18n::tf(
                "Node {id}: the scripts {script} derives from changed, so its type did too.",
                &[("id", &node.id.to_string()), ("script", &script.to_string())],
            );
        }
    }
}

/// The node kinds that search by a component, a tag or a script, in their `kind` setting.
const SEARCH_KINDS: [&str; 3] = ["findWith", "countWith", "forEachWith"];

/// Renamed nodes' earlier labels, by kind: the Add Node search still finds a node by them, but they
/// are never shown (docs/feature-names.md).
const FORMER_LABELS: [(&str, &str); 30] = [
    ("blend", "Blend"),
    // It sets the values of a component's fields; it does not put a new component in place.
    ("setComponent", "Set Component"),
    ("numberToText", "Number to Text"),
    ("raycast", "Raycast"),
    // Before one node per job, each type had its own variable and property nodes.
    ("variable", "Vector Variable"),
    ("variable", "True/False Variable"),
    ("variable", "Whole Number Variable"),
    ("variable", "Text Variable"),
    ("variable", "Object Variable"),
    ("variable", "Color Variable"),
    ("setVariable", "Set Vector Variable"),
    ("setVariable", "Set True/False Variable"),
    ("setVariable", "Set Whole Number Variable"),
    ("setVariable", "Set Text Variable"),
    ("setVariable", "Set Object Variable"),
    ("setVariable", "Set Color Variable"),
    ("property", "Whole Number Property"),
    ("property", "True/False Property"),
    ("property", "Vector Property"),
    ("property", "Color Property"),
    ("property", "Text Property"),
    ("property", "Object Property"),
    ("setProperty", "Set Whole Number Property"),
    ("setProperty", "Set True/False Property"),
    ("setProperty", "Set Vector Property"),
    ("setProperty", "Set Color Property"),
    ("setProperty", "Set Text Property"),
    ("setProperty", "Set Object Property"),
    // Before version 12, reading and setting an element's text had nodes of their own.
    ("interfaceValue", "Interface Text"),
    ("setInterfaceValue", "Set Interface Text"),
];

/// Keeps the property names of nodes that name a script in step with what the script declares now:
/// one edit per node that changed, so it undoes, and links to properties the script dropped go away.
fn refresh_script_fields(editor: &mut Editor, graph: &Graph, search: &SearchChoices) {
    for node in graph.nodes.iter().filter(|n| COMPONENT_KINDS.contains(&n.kind.as_str())) {
        let Some(kept) = bayleaf_engine::script::visual::script_fields(node) else { continue };
        let Some(name) = node.values.get("component").and_then(Value::as_str) else { continue };
        let Some((script, declared)) = search.scripts.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) else { continue };
        if *declared != kept && editor.dispatch("graph.node.set", &json!({ "node": node.id, "name": "fields", "value": declared }), None).is_some() {
            editor.status = crate::i18n::tf(
                "Node {id}: the properties of {script} changed, so its pins did too.",
                &[("id", &node.id.to_string()), ("script", &script.to_string())],
            );
        }
    }
}

/// What Interface Value and Set Interface Value read or set of an element: its text or its number.
/// `None` when its kind says neither: a panel, or text bound to a game value, which may show either.
fn interface_type(element: &bayleaf_interface::Element) -> Option<&'static str> {
    use bayleaf_interface::Kind;
    match element.kind {
        Kind::Toggle | Kind::Slider | Kind::Progress => Some("Number"),
        Kind::TextField => Some("Text"),
        Kind::Text | Kind::Button if element.bind.is_empty() => Some("Text"),
        _ => None,
    }
}

/// Keeps the Type of Interface Value and Set Interface Value nodes in step with the element they
/// name, where the project's layouts say it: every element of that name takes the same type. One
/// edit per node that changed, so it undoes, and links that no longer fit go.
fn refresh_interface_types(editor: &mut Editor, graph: &Graph) {
    use bayleaf_engine::script::visual::{INTERFACE_KINDS, interface_text};
    let nodes: Vec<&Node> = graph.nodes.iter().filter(|n| INTERFACE_KINDS.contains(&n.kind.as_str())).collect();
    if nodes.is_empty() {
        return;
    }
    let base = editor.session.script_dir();
    // By element name: the type all its elements agree on, or `None`.
    let mut types: std::collections::HashMap<String, Option<&'static str>> = std::collections::HashMap::new();
    for file in editor.project.interface_files() {
        let Ok(loaded) = crate::game_interface::loaded(&mut editor.game_interfaces, &base, &file) else { continue };
        for element in loaded.root.walk().into_iter().filter(|e| !e.name.is_empty()) {
            let ty = interface_type(element);
            types.entry(element.name.clone()).and_modify(|held| *held = held.filter(|t| Some(*t) == ty)).or_insert(ty);
        }
    }
    for node in nodes {
        let Some(name) = node.values.get("element").and_then(Value::as_str) else { continue };
        let Some(Some(ty)) = types.get(name).copied() else { continue };
        let held = if interface_text(node) { "Text" } else { "Number" };
        if held != ty && editor.dispatch("graph.node.set", &json!({ "node": node.id, "name": "type", "value": ty }), None).is_some() {
            editor.status = crate::i18n::tf(
                "Node {id}: {element} holds {type}, so the node does too.",
                &[("id", &node.id.to_string()), ("element", name), ("type", crate::i18n::tl(if ty == "Text" { "text" } else { "a number" }))],
            );
        }
    }
}

/// Files read for the graph's nodes, each kept until it changes on disk.
#[derive(Default)]
struct FileCache(std::collections::HashMap<std::path::PathBuf, (Option<std::time::SystemTime>, Option<String>)>);

impl FileCache {
    fn text(&mut self, path: &std::path::Path) -> Option<String> {
        let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        let entry = self.0.entry(path.to_path_buf()).or_insert((None, None));
        if entry.0 != modified || (modified.is_none() && entry.1.is_some()) {
            *entry = (modified, std::fs::read_to_string(path).ok());
        }
        entry.1.clone()
    }
}

/// Keeps the pins of Data File nodes in step with their shape: the shape the node names, else the
/// one its data file names (which the node then names too). One edit per node that changed, so it
/// undoes; links to fields the shape dropped go away.
fn refresh_data_fields(editor: &mut Editor, graph: &Graph, files: &mut FileCache) {
    use bayleaf_engine::scene::data::{DataFile, DataShape};
    let dir = editor.session.script_dir();
    for node in graph.nodes.iter().filter(|n| n.kind == "dataFile") {
        let text = |key: &str| node.values.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        let mut shape = text("shape");
        let file = text("file");
        if shape.is_empty() && !file.is_empty() {
            let named = files.text(&dir.join(&file)).and_then(|t| DataFile::from_text(&t).ok()).map(|d| d.shape).filter(|s| !s.is_empty());
            if let Some(named) = named
                && editor.dispatch("graph.node.set", &json!({ "node": node.id, "name": "shape", "value": named }), None).is_some()
            {
                shape = named;
            }
        }
        if shape.is_empty() {
            continue;
        }
        let Some(read) = files.text(&dir.join(&shape)).and_then(|t| DataShape::from_text(&t).ok()) else { continue };
        let fields: Vec<String> = read.fields.iter().map(|f| format!("{}:{}", f.name, f.code)).collect();
        let kept: Vec<String> =
            node.values.get("fields").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default();
        if kept != fields && editor.dispatch("graph.node.set", &json!({ "node": node.id, "name": "fields", "value": fields }), None).is_some() {
            editor.status =
                crate::i18n::tf("Node {id}: the fields of {shape} changed, so its pins did too.", &[("id", &node.id.to_string()), ("shape", &shape)]);
        }
    }
}

/// Each script's line of bases, followed through the others (a loop or a missing one ends it), from
/// each script's name and the base it declares.
fn lines_of_bases(declared: &[(String, Option<String>)]) -> Vec<(String, Vec<String>)> {
    declared
        .iter()
        .map(|(name, _)| {
            let mut line: Vec<String> = Vec::new();
            let mut at = name.clone();
            while line.len() + 1 < bayleaf_engine::graph::MAX_TYPE_DEPTH {
                let Some(base) = declared.iter().find(|(n, _)| n.eq_ignore_ascii_case(&at)).and_then(|(_, b)| b.clone()) else { break };
                if base.eq_ignore_ascii_case(name) || line.iter().any(|b| b.eq_ignore_ascii_case(&base)) {
                    break;
                }
                line.push(base.clone());
                at = base;
            }
            (name.clone(), line)
        })
        .collect()
}

/// The component types values may be of: each built-in component, then each script of the
/// project (with the scripts it derives from), by name.
pub(crate) fn component_types(editor: &mut Editor) -> Vec<bayleaf_engine::graph::VariableType> {
    use bayleaf_engine::graph::{ComponentType, VariableType};
    let dir = editor.session.script_dir();
    let mut declared: Vec<(String, Option<String>)> = Vec::new();
    for module in editor.project.script_files() {
        let name = script_name(&module);
        if !declared.iter().any(|(n, _)| *n == name) {
            let base = editor.script_info.base(&dir.join(&module));
            declared.push((name, base));
        }
    }
    let mut scripts: Vec<ComponentType> = lines_of_bases(&declared).iter().filter_map(|(name, line)| ComponentType::script(name, line)).collect();
    scripts.sort_by_key(|ty| ty.label().to_lowercase());
    bayleaf_engine::script::visual::COMPONENTS.iter().map(|c| c.ty).chain(scripts).map(|ty| VariableType::Component(Some(ty))).collect()
}

/// The name a search uses for a script file: the name the Inspector shows for it.
fn script_name(module: &str) -> String {
    bayleaf_engine::scene::components::ScriptRef { module: module.to_owned(), properties: Default::default() }.display_name()
}

impl SearchChoices {
    fn gather(editor: &mut Editor) -> Self {
        let dir = editor.session.script_dir();
        let mut events: Vec<(String, Vec<bayleaf_engine::script::DeclaredEvent>)> = Vec::new();
        let mut scripts: Vec<(String, Vec<String>)> = Vec::new();
        let mut declared_bases: Vec<(String, Option<String>)> = Vec::new();
        let mut functions: Vec<(String, Vec<bayleaf_engine::script::DeclaredFunction>)> = Vec::new();
        for module in editor.project.script_files() {
            let name = script_name(&module);
            if scripts.iter().any(|(n, _)| *n == name) {
                continue;
            }
            let declared = editor.script_info.events(&dir.join(&module));
            if !declared.is_empty() {
                events.push((name.clone(), declared));
            }
            let callable = editor.script_info.functions(&dir.join(&module));
            if !callable.is_empty() {
                functions.push((name.clone(), callable));
            }
            // A script that cannot be read (not built yet, or broken) is left out, so nodes keep its
            // last known properties.
            if let Ok(properties) = editor.script_info.properties(&dir.join(&module)) {
                scripts.push((name.clone(), bayleaf_engine::graph_drop::component_fields(&properties)));
            }
            declared_bases.push((name, editor.script_info.base(&dir.join(&module))));
        }
        let bases = lines_of_bases(&declared_bases);
        let scene = editor.session.scene();
        let components = scene.registry().kinds().iter().filter(|k| k.listed).map(|k| k.label).collect();
        let mut tags: Vec<String> = scene
            .world_matrices()
            .iter()
            .filter_map(|(id, _)| scene.get::<bayleaf_engine::scene::components::Tags>(*id))
            .flat_map(|tags| tags.0.iter().cloned())
            .collect();
        tags.sort_unstable();
        tags.dedup();
        let tree_scripts = tree_scripts(editor);
        Self { components, scripts, events, bases, functions, tree_scripts, tags, enum_files: Vec::new(), enums: Vec::new(), files: Vec::new() }
    }

    /// The functions `script` lets others call, then those of the scripts it derives from (one of
    /// its own hides a base's of the same name), each with the script declaring it.
    fn functions_of(&self, script: &str) -> Vec<(String, &bayleaf_engine::script::DeclaredFunction)> {
        let bases = self.bases.iter().find(|(n, _)| n.eq_ignore_ascii_case(script)).map(|(_, b)| b.clone()).unwrap_or_default();
        let mut out: Vec<(String, &bayleaf_engine::script::DeclaredFunction)> = Vec::new();
        for each in std::iter::once(script.to_owned()).chain(bases) {
            let Some((name, declared)) = self.functions.iter().find(|(n, _)| n.eq_ignore_ascii_case(&each)) else { continue };
            for function in declared {
                if !out.iter().any(|(_, f)| f.name == function.name) {
                    out.push((name.clone(), function));
                }
            }
        }
        out
    }
}

/// The scripts on the objects of the scene that run the open behaviour tree, by name, once each.
fn tree_scripts(editor: &Editor) -> Vec<String> {
    let Some(path) = editor.session.graph().filter(|d| d.graph.domain == bayleaf_engine::behaviour_tree::CATALOG.domain).and_then(|d| d.path.clone()) else {
        return Vec::new();
    };
    let path = path.to_string_lossy().replace('\\', "/").to_lowercase();
    let scene = editor.session.scene();
    let mut out: Vec<String> = Vec::new();
    for (id, _) in scene.world_matrices() {
        let Some(tree) = scene.get::<bayleaf_engine::scene::components::BehaviourTree>(id) else { continue };
        let tree = tree.tree.replace('\\', "/").to_lowercase();
        if tree.is_empty() || !path.ends_with(&tree) {
            continue;
        }
        for script in scene.get::<bayleaf_engine::scene::components::Scripts>(id).map(|s| s.0.clone()).unwrap_or_default() {
            let name = script.display_name();
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

impl GraphView {
    /// Selects `nodes`, giving the first keyboard focus and bringing it into view next frame.
    pub(crate) fn select(&mut self, nodes: &[u32]) {
        self.selected = nodes.to_vec();
        self.focus_node = nodes.first().copied();
    }
}

impl Default for GraphView {
    fn default() -> Self {
        Self {
            scene_rect: Rect::NOTHING,
            script_panel: crate::script_panel::ScriptPanel::default(),
            tree_panel: crate::behaviour_panel::TreePanel::default(),
            marks: HashMap::new(),
            selected: Vec::new(),
            drag: None,
            picked: None,
            add_menu: None,
            focus_node: None,
            shown: None,
            focused: false,
            moving: None,
            boxing: None,
            active: false,
            panel_rect: None,
            editing_comment: None,
            focus_comment: None,
            show_preview: true,
            data_files: FileCache::default(),
            preview: None,
            search: SearchChoices::default(),
            drop_menu: None,
            pending_drop: None,
            debug: None,
        }
    }
}

/// A material shown on a sphere, drawn on the GPU into a texture.
struct Preview {
    renderer: bayleaf_render::Renderer,
    target: bayleaf_render::RenderTarget,
    texture: egui::TextureId,
    /// The graph last compiled, and the result (`None`: it does not compile).
    compiled: Option<(Graph, Option<std::sync::Arc<bayleaf_render::CompiledMaterial>>)>,
    started: std::time::Instant,
}

/// Size of the material preview, in points.
const PREVIEW_SIZE: f32 = 160.0;
/// Room around nodes in a comment made around them.
const COMMENT_PADDING: f32 = 30.0;
/// Size of a comment's corner handle.
const COMMENT_HANDLE: f32 = 16.0;

/// Height of a node of kind `def`: its settings, then its pin rows.
fn node_height(def: &NodeDef) -> f32 {
    TITLE + (shown_settings(def) + pin_rows(def).len()) as f32 * ROW + 6.0
}

/// How many of a node's rows a shown setting takes: colour stops take two (their bar, and the
/// chosen stop's row), others one.
fn setting_rows(setting: &bayleaf_engine::graph::SettingDef) -> usize {
    if matches!(setting.kind, SettingKind::Stops(_)) { 2 } else { 1 }
}

/// Whether an input leaves room for an output's label in its row: it has no field (a flow, an
/// object, a list, …) or a short one (a number, a check box, a colour). A vector's or a text's
/// field takes a row of its own, so its digits are never cut.
fn shares_row(pin: &PinDef) -> bool {
    matches!(pin.default, PinDefault::Implicit(_)) || !matches!(pin.ty, PinType::Vec3 | PinType::Text)
}

/// A node's pin rows, each an input on the left, an output on the right, or both. The inputs at
/// the top that leave room each sit beside the next output (Run beside Then); the outputs left
/// then come, and the other inputs after them, each in a row of its own, in their order.
fn pin_rows(def: &NodeDef) -> Vec<(Option<usize>, Option<usize>)> {
    let paired = def.inputs.iter().take_while(|p| shares_row(p)).count().min(def.outputs.len());
    let mut rows: Vec<_> = (0..paired).map(|i| (Some(i), Some(i))).collect();
    rows.extend((paired..def.outputs.len()).map(|o| (None, Some(o))));
    rows.extend((paired..def.inputs.len()).map(|i| (Some(i), None)));
    rows
}

/// How many rows a node's shown settings take.
fn shown_settings(def: &NodeDef) -> usize {
    def.settings.iter().filter(|s| s.shown()).map(setting_rows).sum()
}

fn node_rect(node: &Node, def: &NodeDef) -> Rect {
    Rect::from_min_size(pos2(node.position[0], node.position[1]), vec2(NODE_WIDTH, node_height(def)))
}

/// Centre of a pin on the canvas. Rows: settings, then the pins (see [`pin_rows`]).
fn pin_pos(node: &Node, def: &NodeDef, name: &str, output: bool) -> Option<Pos2> {
    let rect = node_rect(node, def);
    let pins = if output { def.outputs } else { def.inputs };
    let index = pins.iter().position(|p| p.name == name)?;
    let row = shown_settings(def) + pin_rows(def).iter().position(|(i, o)| if output { *o == Some(index) } else { *i == Some(index) })?;
    let y = rect.top() + TITLE + 3.0 + (row as f32 + 0.5) * ROW;
    Some(pos2(if output { rect.right() } else { rect.left() }, y))
}

fn pin_color(t: &Tokens, ty: PinType) -> Color32 {
    match ty {
        PinType::Flow => t.pin_flow,
        PinType::Float => t.pin_number,
        PinType::Vec3 => t.pin_vector,
        PinType::Color => t.pin_color,
        PinType::Bool => t.pin_bool,
        // Any one value shares the colour of a number or vector; its name says the rest.
        PinType::Any | PinType::Value => t.pin_any,
        PinType::Object => t.pin_object,
        PinType::Text => t.pin_text,
        PinType::Int => t.pin_int,
        // A typed component shares the colour; its name says the type.
        PinType::Component | PinType::ComponentOf(_) => t.pin_component,
        PinType::Motion => t.pin_motion,
        PinType::Behaviour => t.pin_behaviour,
        // A list or map has its item's colour; its shape says it is many.
        PinType::List(item) | PinType::Map(_, item) => pin_color(t, item.pin(bayleaf_engine::graph::Shape::Single, item)),
    }
}

/// A graph's tab name: its file's name (or what it is, before it has a file), with a dot while it
/// has unsaved changes.
pub(crate) fn tab_title(doc: &bayleaf_engine::GraphDoc) -> String {
    let name = doc.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| match doc.graph.domain.as_str() {
        "material" => tl("New Material").to_owned(),
        "animation" => tl("New Animation States").to_owned(),
        "behaviour" => tl("New Behaviour Tree").to_owned(),
        _ => tl("New Visual Script").to_owned(),
    });
    if doc.dirty { format!("{name} •") } else { name }
}

/// One graph's tab: the graph `id` becomes the one in use while its tab draws, with its own view
/// (what is in view, what is selected). Tab 0 starts a graph.
pub(crate) fn show_tab(editor: &mut Editor, ui: &mut egui::Ui, gpu: Option<&egui_wgpu::RenderState>, id: u64) {
    if id == 0 || editor.session.graph_by_id(id).is_none() {
        empty_state(editor, ui);
        return;
    }
    editor.graphs_drawn.push(id);
    use_graph(editor, id);
    show(editor, ui, gpu);
}

/// Makes the open graph `id` the one the commands work on, with its view in `editor.graph_view`.
pub(crate) fn use_graph(editor: &mut Editor, id: u64) {
    let in_use = editor.session.graph().map(|g| g.id);
    if in_use == Some(id) {
        return;
    }
    if editor.registry.execute(&mut editor.session, "graph.activate", &json!({ "id": id })).is_err() {
        return;
    }
    let view = editor.graph_views.remove(&id).unwrap_or_default();
    let previous = std::mem::replace(&mut editor.graph_view, view);
    if let Some(previous_id) = in_use {
        editor.graph_views.insert(previous_id, previous);
    }
}

pub(crate) fn show(editor: &mut Editor, ui: &mut egui::Ui, gpu: Option<&egui_wgpu::RenderState>) {
    let Some(doc) = editor.session.graph().cloned() else {
        empty_state(editor, ui);
        return;
    };
    let Some(catalog) = doc.catalog() else {
        ui.label(tl("This graph's kind is not known to this editor."));
        return;
    };
    let mut view = std::mem::take(&mut editor.graph_view);
    let selected_before = view.selected.clone();
    // Where the panel is this frame, so a press elsewhere hands the keys back to the rest of the editor.
    view.panel_rect = Some(ui.max_rect());
    let key = (doc.graph.domain.clone(), doc.path.clone());
    if view.shown.as_ref() != Some(&key) {
        let (preview, show_preview) = (view.preview.take(), view.show_preview);
        view = GraphView { shown: Some(key), preview, show_preview, ..GraphView::default() };
    }
    if view.editing_comment.as_ref().is_some_and(|(id, _)| doc.graph.comment(*id).is_none()) {
        view.editing_comment = None;
    }
    view.selected.retain(|id| doc.graph.node(*id).is_some());
    // A node asked for by opening a usage of a file it names is selected and brought into view.
    if let Some(node) = crate::usages_view::node_to_show(editor, doc.path.as_deref()).filter(|id| doc.graph.node(*id).is_some()) {
        view.selected = vec![node];
        view.focus_node = Some(node);
    }
    // Call Function and Run Function list the functions scripts declare.
    let reads_scripts =
        |kind: &str| SEARCH_KINDS.contains(&kind) || TYPED_KINDS.iter().any(|(k, _)| *k == kind) || matches!(kind, "callFunction" | "runFunction");
    view.search = if doc.graph.nodes.iter().any(|n| reads_scripts(&n.kind)) { SearchChoices::gather(editor) } else { SearchChoices::default() };
    // The project's files each file setting of the graph's nodes can name, from the whole project.
    if doc.graph.nodes.iter().any(|n| n.kind == "dataFile") {
        view.search.files.push(("data", editor.project.data_files()));
    }
    // Each file setting offers the project's files of the kinds its description gives.
    let file_settings = doc.graph.nodes.iter().filter_map(|n| catalog.def_of(n)).flat_map(|d| d.settings.iter()).filter(|s| !s.files.is_empty());
    for setting in file_settings {
        if !view.search.files.iter().any(|(name, _)| *name == setting.name) {
            view.search.files.push((setting.name, editor.project.files_with(setting.files)));
        }
    }
    if doc.graph.nodes.iter().any(|n| n.kind == "enumValue") {
        let dir = editor.session.script_dir();
        view.search.enum_files = editor.project.enum_files();
        for path in doc.graph.nodes.iter().filter(|n| n.kind == "enumValue").filter_map(|n| n.values.get("enum").and_then(Value::as_str)) {
            if !path.is_empty() && !view.search.enums.iter().any(|(p, _)| p == path) {
                let read = editor.enums.list(&dir, path);
                view.search.enums.push((path.to_owned(), read));
            }
        }
    }
    refresh_script_fields(editor, &doc.graph, &view.search);
    refresh_script_bases(editor, &doc.graph, &view.search);
    refresh_interface_types(editor, &doc.graph);
    if doc.graph.nodes.iter().any(|n| n.kind == "dataFile") {
        refresh_data_fields(editor, &doc.graph, &mut view.data_files);
    }
    let problems = bayleaf_engine::graph_problems(&editor.session, &doc.graph);
    if catalog.domain == bayleaf_engine::script::visual::CATALOG.domain {
        debug::refresh(editor, doc.path.as_deref(), &doc.graph, &mut view);
    } else {
        view.debug = None;
    }

    toolbar(editor, ui, &doc, catalog, &mut view);
    debug::bar(editor, ui, &view);
    let t = theme::tokens(ui);
    let strip_height = if problems.is_empty() { theme::ROW_HEIGHT } else { (problems.len().min(4) as f32) * theme::ROW_HEIGHT + 8.0 };
    egui::Panel::bottom(ui.make_persistent_id("graph problems"))
        .exact_size(strip_height)
        .frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin::symmetric(8, 2)))
        .show(ui, |ui| {
            problem_strip(ui, &doc.graph, catalog, &problems, &mut view);
        });
    // A visual script's variables, properties and menu path, beside its graph.
    if catalog.domain == bayleaf_engine::script::visual::CATALOG.domain {
        egui::Panel::left(ui.make_persistent_id("script panel"))
            .resizable(true)
            .default_size(230.0)
            .min_size(160.0)
            .frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin::symmetric(6, 2)))
            .show(ui, |ui| {
                let center = if view.scene_rect.is_finite() && view.scene_rect.is_positive() { view.scene_rect.center() } else { egui::pos2(0.0, 0.0) };
                crate::script_panel::show(editor, ui, &doc.graph, [center.x, center.y], &mut view.script_panel);
            });
    }
    // A material's properties, beside its graph.
    if catalog.domain == bayleaf_render::material::CATALOG.domain {
        egui::Panel::left(ui.make_persistent_id("material panel"))
            .resizable(true)
            .default_size(230.0)
            .min_size(160.0)
            .frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin::symmetric(6, 2)))
            .show(ui, |ui| {
                let center = if view.scene_rect.is_finite() && view.scene_rect.is_positive() { view.scene_rect.center() } else { egui::pos2(0.0, 0.0) };
                crate::material_panel::show(editor, ui, &doc.graph, [center.x, center.y], &mut view.script_panel);
            });
    }
    // A behaviour tree's values, and while playing what it does, beside its graph.
    view.marks.clear();
    if catalog.domain == bayleaf_engine::behaviour_tree::CATALOG.domain {
        egui::Panel::left(ui.make_persistent_id("tree panel"))
            .resizable(true)
            .default_size(230.0)
            .min_size(160.0)
            .frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin::symmetric(6, 2)))
            .show(ui, |ui| {
                let center = if view.scene_rect.is_finite() && view.scene_rect.is_positive() { view.scene_rect.center() } else { egui::pos2(0.0, 0.0) };
                view.marks = crate::behaviour_panel::show(editor, ui, &doc.graph, doc.path.as_deref(), [center.x, center.y], &mut view.tree_panel);
            });
    }
    // The points of the selected Mix on a Plane, beside animation states.
    if let Some(plane) =
        crate::plane_panel::selected_plane(&doc.graph, &view.selected).filter(|_| catalog.domain == bayleaf_engine::anim::states::CATALOG.domain)
    {
        egui::Panel::left(ui.make_persistent_id("plane panel"))
            .resizable(true)
            .default_size(230.0)
            .min_size(160.0)
            .frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin::symmetric(6, 2)))
            .show(ui, |ui| crate::plane_panel::show(editor, ui, &doc.graph, plane));
    }
    let canvas_rect = egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(t.backdrop))
        .show(ui, |ui| {
            canvas(editor, ui, &doc.graph, catalog, &problems, &mut view);
        })
        .response
        .rect;
    if catalog.domain == bayleaf_render::material::CATALOG.domain && view.show_preview {
        material_preview(editor, ui, &doc.graph, gpu, &mut view, canvas_rect);
    }
    drop::offer_pending(editor, &mut view, canvas_rect);
    add_menu(editor, ui.ctx(), &doc.graph, catalog, &mut view);
    drop::menu(editor, ui.ctx(), &mut view);
    // The Inspector shows the nodes selected here, as it shows objects selected in the scene.
    if view.selected != selected_before {
        crate::node_inspector::follow(editor, doc.id, &view.selected);
    }
    editor.graph_view = view;
}

/// Offers the nodes the graph in use makes of `path`, a file of the project chosen in the Project
/// panel, in a menu at the middle of its canvas (Add to Graph): the keyboard's way to drop a file.
pub(crate) fn offer_file(editor: &mut Editor, path: String) {
    let Some(id) = editor.session.graph().map(|g| g.id) else { return };
    editor.graph_view.pending_drop = Some(path);
    editor.show_panel(crate::dock::Panel::Graph(id));
}

/// The open material on a sphere, in the canvas's top-right corner. It follows unsaved changes.
fn material_preview(editor: &mut Editor, ui: &egui::Ui, graph: &Graph, gpu: Option<&egui_wgpu::RenderState>, view: &mut GraphView, canvas: Rect) {
    let t = theme::tokens(ui);
    let size = vec2(PREVIEW_SIZE, PREVIEW_SIZE);
    if canvas.width() < size.x * 2.0 || canvas.height() < size.y + 40.0 {
        return;
    }
    let ppp = ui.ctx().pixels_per_point();
    let pixels = (PREVIEW_SIZE * ppp).round().max(1.0) as u32;
    let mut texture = None;
    let mut message = None;
    if let Some(gpu) = gpu {
        let preview = view.preview.get_or_insert_with(|| {
            let target = bayleaf_render::RenderTarget::new(&gpu.device, pixels, pixels);
            let texture = gpu.renderer.write().register_native_texture(&gpu.device, target.view(), bayleaf_render::wgpu::FilterMode::Linear);
            Preview {
                renderer: bayleaf_render::Renderer::new(&gpu.device, &bayleaf_engine::all_draw_paths()),
                target,
                texture,
                compiled: None,
                started: std::time::Instant::now(),
            }
        });
        if preview.target.size() != (pixels, pixels) {
            preview.target = bayleaf_render::RenderTarget::new(&gpu.device, pixels, pixels);
            gpu.renderer.write().update_egui_texture_from_wgpu_texture(
                &gpu.device,
                preview.target.view(),
                bayleaf_render::wgpu::FilterMode::Linear,
                preview.texture,
            );
        }
        if preview.compiled.as_ref().is_none_or(|(g, _)| g != graph) {
            preview.compiled = Some((graph.clone(), bayleaf_render::material::compile(graph).ok().map(std::sync::Arc::new)));
        }
        match preview.compiled.as_ref().and_then(|(_, m)| m.clone()) {
            Some(material) => {
                let base = editor.session.script_dir();
                let cache = &mut editor.scene_view.assets;
                let textures = bayleaf_render::material_images_from(&material, &Default::default(), None, &mut |path| cache.image(&base.join(path)).ok());
                if material.animated {
                    ui.ctx().request_repaint();
                }
                let frame = bayleaf_render::material_preview(material, textures, 1.0, preview.started.elapsed().as_secs_f32());
                preview.renderer.render(&gpu.device, &gpu.queue, &preview.target, &frame);
                texture = Some(preview.texture);
            }
            None => message = Some("Does not compile yet"),
        }
    } else {
        message = Some("Needs the GPU renderer");
    }
    let at = pos2(canvas.right() - size.x - 10.0, canvas.top() + 10.0);
    egui::Area::new(egui::Id::unique("graph material preview")).order(egui::Order::Middle).fixed_pos(at).show(ui.ctx(), |ui| {
        egui::Frame::new().fill(t.panel).corner_radius(theme::CARD_RADIUS).inner_margin(4.0).show(ui, |ui| {
            ui.set_width(size.x);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(tl("Preview")).small().color(t.text_muted));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let hide = ui.add(egui::Button::new(egui::RichText::new(tl("Hide")).small()).frame(false));
                    ui.ctx().accesskit_node_builder(hide.id, |node| node.set_label("Hide material preview"));
                    if hide.on_hover_text(tl("Show it again from the toolbar")).clicked() {
                        view.show_preview = false;
                    }
                });
            });
            match texture {
                Some(texture) => {
                    let image = ui.add(egui::Image::new(egui::load::SizedTexture::new(texture, size)).corner_radius(theme::RADIUS));
                    image.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Material preview: the material on a sphere"));
                }
                None => {
                    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
                    ui.painter().rect_filled(rect, theme::RADIUS, t.surface);
                    let text = message.unwrap_or_default();
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(12.0), t.text_muted);
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, crate::i18n::tf("Material preview: {text}", &[("text", text)])));
                }
            }
        });
    });
}

/// Shown when no graph is open.
fn empty_state(editor: &mut Editor, ui: &mut egui::Ui) {
    let t = theme::tokens(ui);
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.3).max(12.0));
        ui.label(egui::RichText::new(tl("No graph open")).heading().color(t.text));
        ui.add_space(theme::GAP);
        ui.label(
            egui::RichText::new(tl("Make a material, a visual script, animation states or a behaviour tree, or double-click one in the Project panel."))
                .color(t.text_muted),
        );
        ui.add_space(theme::GAP * 2.0);
        ui.horizontal(|ui| {
            let width = 5.0 * 150.0 + 4.0 * ui.spacing().item_spacing.x;
            ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
            if ui.add_sized([150.0, theme::ROW_HEIGHT], egui::Button::new(tl("New Material"))).clicked() {
                editor.dispatch("graph.new", &json!({ "domain": "material" }), None);
            }
            if ui.add_sized([150.0, theme::ROW_HEIGHT], egui::Button::new(tl("New Visual Script"))).clicked() {
                editor.dispatch("graph.new", &json!({ "domain": "script" }), None);
            }
            if ui.add_sized([150.0, theme::ROW_HEIGHT], egui::Button::new(tl("New Animation States"))).clicked() {
                editor.dispatch("graph.new", &json!({ "domain": "animation" }), None);
            }
            if ui.add_sized([150.0, theme::ROW_HEIGHT], egui::Button::new(tl("New Behaviour Tree"))).clicked() {
                editor.dispatch("graph.new", &json!({ "domain": "behaviour" }), None);
            }
            if ui.add_sized([150.0, theme::ROW_HEIGHT], egui::Button::new(tl("Open Graph…"))).clicked()
                && let Some(path) = crate::dialog::FileDialog::new().add_filter("Graphs", &["bmaterial", "bscript", "banim", "bbehaviour"]).pick_file()
            {
                editor.open_graph(&path);
            }
        });
    });
}

fn toolbar(editor: &mut Editor, ui: &mut egui::Ui, doc: &bayleaf_engine::GraphDoc, catalog: &Catalog, view: &mut GraphView) {
    let t = theme::tokens(ui);
    // Below this width the buttons go on a row of their own, so a narrow tab (graphs side by side)
    // never pushes them over the name or out of view.
    let narrow = ui.available_width() < 640.0;
    egui::Frame::new().inner_margin(egui::Margin::symmetric(6, 3)).show(ui, |ui| {
        let row = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui)| {
            if narrow {
                ui.horizontal_wrapped(|ui| add(ui));
            } else {
                ui.horizontal(|ui| add(ui));
            }
        };
        row(ui, &mut |ui: &mut egui::Ui| {
            let name = doc.path.as_ref().and_then(|p| p.file_name()).map_or_else(
                || crate::i18n::tf("Untitled {kind}", &[("kind", &tl(catalog.label).to_lowercase().to_string())]),
                |n| n.to_string_lossy().into_owned(),
            );
            ui.label(egui::RichText::new(&name).strong().color(t.text));
            ui.label(egui::RichText::new(tl(catalog.label)).small().color(t.text_muted));
            if doc.dirty {
                theme::tag(ui, tl("Modified"), t.surface_active, t.text);
            }
            if narrow {
                ui.end_row();
            }
            let layout =
                if narrow { egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true) } else { egui::Layout::right_to_left(egui::Align::Center) };
            ui.with_layout(layout, |ui| {
                if ui.button(tl("Close")).clicked() && (!doc.dirty || crate::confirm_discard_graph()) {
                    editor.dispatch("graph.close", &Value::Null, None);
                }
                if ui.button(tl("Save As…")).clicked() {
                    save_as(editor, catalog);
                }
                let save = ui.add_enabled(doc.dirty || doc.path.is_none(), egui::Button::new(tl("Save")));
                if save.clicked() {
                    if doc.path.is_some() {
                        editor.dispatch("graph.save", &Value::Null, None);
                    } else {
                        save_as(editor, catalog);
                    }
                }
                if ui.button(tl("Fit All")).on_hover_text(tl("Show every node (Ctrl+0)")).clicked() {
                    // The canvas fits the view to the nodes when it has none.
                    view.scene_rect = Rect::NOTHING;
                }
                if catalog.domain == bayleaf_render::material::CATALOG.domain
                    && !view.show_preview
                    && ui.button(tl("Show Preview")).on_hover_text(tl("Show the material on a sphere")).clicked()
                {
                    view.show_preview = true;
                }
                if ui.button(tl("Add Comment")).on_hover_text(tl("A box with a note, around the selected nodes")).clicked() {
                    add_comment(editor, view, &doc.graph, catalog);
                }
                let add = ui.button(tl("Add Node")).on_hover_text(tl("Add a node; with a link started on a pin, one that links to it"));
                if add.clicked() {
                    let at = if view.scene_rect.is_finite() && view.scene_rect.is_positive() { view.scene_rect.center() } else { pos2(0.0, 0.0) };
                    // A link started on a pin (by keyboard too) goes to the new node.
                    let from = view.picked.take();
                    view.add_menu = Some(AddMenu {
                        at,
                        screen: ui.min_rect().left_bottom(),
                        search: String::new(),
                        from,
                        focus_search: true,
                        fresh: true,
                        type_nodes: None,
                    });
                }
            });
        });
    });
}

/// Adds a comment around the selected nodes, or in the middle of the view, and starts typing its text.
fn add_comment(editor: &mut Editor, view: &mut GraphView, graph: &Graph, catalog: &Catalog) {
    let mut bounds = Rect::NOTHING;
    for node in view.selected.iter().filter_map(|id| graph.node(*id)) {
        if let Some(def) = catalog.def_of(node) {
            bounds = bounds.union(node_rect(node, def));
        }
    }
    let rect = if bounds.is_positive() {
        let mut rect = bounds.expand(COMMENT_PADDING);
        rect.min.y -= TITLE;
        rect
    } else {
        let [w, h] = bayleaf_engine::graph::COMMENT_SIZE;
        let center = if view.scene_rect.is_positive() { view.scene_rect.center() } else { pos2(0.0, 0.0) };
        Rect::from_center_size(center, vec2(w, h))
    };
    let params = json!({ "position": [rect.min.x, rect.min.y], "size": [rect.width(), rect.height()], "text": "Comment" });
    if let Some(id) = editor.dispatch("graph.comment.add", &params, None).and_then(|r| r["comment"].as_u64()).and_then(|v| u32::try_from(v).ok()) {
        view.editing_comment = Some((id, "Comment".to_owned()));
        view.focus_comment = Some(id);
    }
}

/// Saves the open graph (Ctrl+S while the graph is in use): to its file, or where the person chooses
/// for a graph never saved, as Save As does.
pub(crate) fn save_open(editor: &mut Editor) {
    let Some(doc) = editor.session.graph().cloned() else { return };
    let Some(catalog) = doc.catalog() else { return };
    if doc.path.is_some() {
        editor.dispatch("graph.save", &Value::Null, None);
    } else {
        save_as(editor, catalog);
    }
}

fn save_as(editor: &mut Editor, catalog: &Catalog) {
    if let Some(path) =
        crate::dialog::FileDialog::new().add_filter(catalog.label, &[catalog.extension]).set_file_name(format!("new.{}", catalog.extension)).save_file()
    {
        let path = if path.extension().is_none() { path.with_extension(catalog.extension) } else { path };
        editor.dispatch("graph.save", &json!({ "path": path }), None);
    }
}

fn problem_strip(ui: &mut egui::Ui, graph: &Graph, catalog: &Catalog, problems: &[Problem], view: &mut GraphView) {
    let t = theme::tokens(ui);
    if problems.is_empty() {
        ui.label(
            egui::RichText::new(crate::i18n::tf("Ready: this {kind} compiles.", &[("kind", &tl(catalog.label).to_lowercase().to_string())]))
                .color(t.text_muted),
        );
        return;
    }
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for problem in problems {
            ui.horizontal(|ui| {
                warning_badge(ui, t);
                let place = problem
                    .node
                    .and_then(|id| graph.node(id))
                    .map(|n| format!("{} {}: ", catalog.def_of(n).map_or(n.kind.as_str(), |d| tl(d.label)), n.id))
                    .unwrap_or_default();
                let text = format!("{place}{}", problem.message);
                if let Some(id) = problem.node {
                    if ui.link(egui::RichText::new(text).color(t.text)).on_hover_text(tl("Show this node")).clicked() {
                        view.selected = vec![id];
                        view.focus_node = Some(id);
                    }
                } else {
                    ui.label(egui::RichText::new(text).color(t.text));
                }
            });
        }
    });
}

/// A small "!" in a warning disc; the text beside it says what is wrong, so colour is not the only signal.
fn warning_badge(ui: &mut egui::Ui, t: &Tokens) {
    let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 7.0, t.warning);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "!", egui::FontId::proportional(11.0), t.on_warning);
}

/// What the canvas asks for after drawing.
#[derive(Default)]
struct Requests {
    commands: Vec<(&'static str, Value, Option<String>)>,
    /// Ends the current edit gesture, so the next edit gets its own undo step.
    end_gesture: bool,
    /// Copy (false) or duplicate (true) the selected nodes, from a node's menu.
    clipboard: Option<bool>,
}

impl Requests {
    fn run(&mut self, id: &'static str, params: Value) {
        self.commands.push((id, params, None));
    }

    fn merge(&mut self, id: &'static str, params: Value, key: String) {
        self.commands.push((id, params, Some(key)));
    }
}

fn canvas(editor: &mut Editor, ui: &mut egui::Ui, graph: &Graph, catalog: &Catalog, problems: &[Problem], view: &mut GraphView) {
    let t = theme::tokens(ui);
    let gesture = editor.gesture;
    let mut requests = Requests::default();
    if !view.scene_rect.is_finite() || !view.scene_rect.is_positive() {
        view.scene_rect = fit(graph, catalog, ui.available_rect_before_wrap().size());
    }
    if let Some(id) = view.focus_node
        && let Some(node) = graph.node(id)
        && let Some(def) = catalog.def_of(node)
    {
        // Bring a node that gets focus into view.
        let rect = node_rect(node, def);
        if !view.scene_rect.contains_rect(rect) {
            view.scene_rect = view.scene_rect.translate(rect.center() - view.scene_rect.center());
        }
    }
    zoom_keys(editor, ui, graph, catalog, view);
    view.focused = false;
    let mut hovered_pin: Option<PinPick> = None;
    let area = ui.available_rect_before_wrap();
    // Holding the right button pans, wherever the drag starts (over a node too); a right click
    // without moving still opens the menus.
    let (right_down, pressed_in, moved) =
        ui.input(|i| (i.pointer.button_down(egui::PointerButton::Secondary), i.pointer.press_origin().is_some_and(|p| area.contains(p)), i.pointer.delta()));
    if right_down && pressed_in && moved != Vec2::ZERO && area.width() > 0.0 {
        view.scene_rect = view.scene_rect.translate(-moved * (view.scene_rect.width() / area.width()));
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    let mut scene_rect = view.scene_rect;
    // The mouse wheel zooms around the pointer and the middle button pans; the left button on the
    // background draws a selection box.
    let response =
        egui::Scene::new().zoom_range(ZOOM_RANGE).scroll_zooms(true).drag_pan_buttons(egui::DragPanButtons::MIDDLE).show(ui, &mut scene_rect, |ui| {
            let to_scene = ui.ctx().layer_transform_from_global(ui.layer_id()).unwrap_or_default();
            let zoom = 1.0 / to_scene.scaling.max(1e-3);
            paint_dots(ui, t, zoom);
            // Comments under everything, so the nodes in them stay on top.
            for comment in &graph.comments {
                comment_ui(ui, t, graph, catalog, comment, gesture, view, &mut requests);
            }
            // Links under the nodes.
            for link in &graph.links {
                let ends = graph.node(link.from.node).zip(graph.node(link.to.node)).and_then(|(from, to)| {
                    let (fd, td) = (catalog.def_of(from)?, catalog.def_of(to)?);
                    fd.output(&link.from.pin)?;
                    // Coloured by what flows: a number-or-vector output by what it gives here.
                    let ty = graph.output_type(catalog, &link.from);
                    Some((pin_pos(from, fd, &link.from.pin, true)?, pin_pos(to, td, &link.to.pin, false)?, ty))
                });
                if let Some((a, b, ty)) = ends {
                    // A flow link that just carried the watched script's flow pulses.
                    let pulse = if ty == PinType::Flow { debug::link_style(view, link.from.node, link.to.node, t) } else { None };
                    let (color, width) = pulse.unwrap_or((pin_color(t, ty), if ty == PinType::Flow { 3.0 } else { 2.0 }));
                    paint_link(ui.painter(), a, b, color, width);
                }
            }
            let mut problem_nodes: Vec<u32> = problems.iter().filter_map(|p| p.node).collect();
            problem_nodes.dedup();
            for node in &graph.nodes {
                if let Some(def) = catalog.def_of(node) {
                    node_ui(ui, t, graph, catalog, node, def, problem_nodes.contains(&node.id), gesture, view, &mut requests, &mut hovered_pin);
                }
            }
            // The link being dragged follows the pointer.
            if let Some(drag) = &view.drag
                && let Some(start) = graph.node(drag.pin.node).and_then(|n| pin_pos(n, catalog.def_of(n)?, &drag.pin.pin, drag.output))
                && let Some(pointer) = ui.ctx().pointer_hover_pos()
            {
                let end = to_scene * pointer;
                let (a, b) = if drag.output { (start, end) } else { (end, start) };
                paint_link(ui.painter(), a, b, pin_color(t, drag.ty), 2.0);
            }
            to_scene
        });
    view.scene_rect = scene_rect;
    let to_scene = response.inner;
    let canvas_response = response.response;
    canvas_response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "Graph canvas"));
    // The canvas reports where it is on the screen; its response is measured in canvas units.
    ui.ctx().accesskit_node_builder(canvas_response.id, |node| {
        node.set_bounds(egui::accesskit::Rect { x0: area.min.x.into(), y0: area.min.y.into(), x1: area.max.x.into(), y1: area.max.y.into() });
    });

    // Dropping a dragged link: onto a pin links it, into empty space offers a linked new node.
    if let Some(drag) = view.drag.clone()
        && ui.input(|i| i.pointer.any_released())
    {
        view.drag = None;
        match hovered_pin {
            Some(target) => link_pins(&drag, &target, &mut requests),
            None => {
                if let Some(pointer) = ui.ctx().pointer_interact_pos() {
                    view.add_menu = Some(AddMenu {
                        at: to_scene * pointer,
                        screen: pointer,
                        search: String::new(),
                        from: Some(drag),
                        focus_search: true,
                        fresh: true,
                        type_nodes: None,
                    });
                }
            }
        }
    }
    // A file or object dropped on the canvas makes the node that uses it.
    drop::canvas(editor, ui, (graph, catalog), (&canvas_response, area, to_scene), view);
    if canvas_response.clicked() {
        view.selected.clear();
        view.picked = None;
        view.active = true;
    }
    box_select(ui, graph, catalog, &canvas_response, area, to_scene, view);
    // Delete removes the selected nodes while the graph is active and no node or pin has the
    // keyboard (a focused node removes them itself).
    if view.active && !view.focused && !view.selected.is_empty() && !ui.ctx().text_edit_focused() && ui.input(|i| i.key_pressed(egui::Key::Delete)) {
        for id in std::mem::take(&mut view.selected) {
            requests.merge("graph.node.remove", json!({ "node": id }), format!("graph delete {gesture}"));
        }
        requests.end_gesture = true;
    }
    if canvas_response.secondary_clicked()
        && let Some(pointer) = ui.ctx().pointer_interact_pos()
    {
        view.add_menu =
            Some(AddMenu { at: to_scene * pointer, screen: pointer, search: String::new(), from: None, focus_search: true, fresh: true, type_nodes: None });
    }
    if view.picked.is_some() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        view.picked = None;
        editor.status = "Linking cancelled".to_owned();
    }
    if requests.end_gesture {
        editor.gesture += 1;
    }
    for (id, params, key) in requests.commands {
        editor.dispatch(id, &params, key.as_deref());
    }
    match requests.clipboard {
        Some(false) => copy_nodes(editor, view),
        Some(true) => duplicate_nodes(editor, view),
        None => {}
    }
    if let Some(picked) = &view.picked {
        editor.status =
            crate::i18n::tf("Linking from pin {pin}: press Enter on the pin to link to, or Escape to cancel", &[("pin", &picked.pin.pin.to_string())]);
    }
}

/// Dragging the left button over the background draws a box; the nodes it touches when released
/// become the selection (added to it with Ctrl or Shift). The graph then takes Delete and the clipboard keys.
fn box_select(ui: &egui::Ui, graph: &Graph, catalog: &Catalog, canvas: &egui::Response, area: Rect, to_scene: egui::emath::TSTransform, view: &mut GraphView) {
    let t = theme::tokens(ui);
    if canvas.drag_started_by(egui::PointerButton::Primary) {
        view.boxing = ui.input(|i| i.pointer.press_origin());
    }
    let Some(start) = view.boxing else { return };
    let Some(pointer) = ui.ctx().pointer_latest_pos() else { return };
    let screen = Rect::from_two_pos(start, pointer);
    let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("selection box"))).with_clip_rect(area);
    painter.rect(screen, 2.0, t.accent.gamma_multiply(0.15), Stroke::new(1.0, t.accent), egui::StrokeKind::Inside);
    if canvas.drag_stopped_by(egui::PointerButton::Primary) || !ui.input(|i| i.pointer.primary_down()) {
        view.boxing = None;
        let area = Rect::from_two_pos(to_scene * start, to_scene * pointer);
        let inside: Vec<u32> = graph.nodes.iter().filter(|n| catalog.def_of(n).is_some_and(|def| node_rect(n, def).intersects(area))).map(|n| n.id).collect();
        if !ui.input(|i| i.modifiers.command || i.modifiers.shift) {
            view.selected.clear();
        }
        for id in inside {
            if !view.selected.contains(&id) {
                view.selected.push(id);
            }
        }
        view.active = true;
    }
}

/// Closest and farthest canvas zoom.
const ZOOM_RANGE: std::ops::RangeInclusive<f32> = 0.25..=2.0;
/// One keyboard zoom step.
const ZOOM_STEP: f32 = 1.25;

/// Ctrl + Plus and Ctrl + Minus zoom the canvas around its centre and Ctrl + 0 shows every node,
/// while a node has focus or the pointer is over the canvas. They are taken before egui's own
/// keys, which would scale the whole editor.
fn zoom_keys(editor: &mut Editor, ui: &egui::Ui, graph: &Graph, catalog: &Catalog, view: &mut GraphView) {
    let area = ui.available_rect_before_wrap();
    if !(view.focused || ui.rect_contains_pointer(area)) || !view.scene_rect.is_positive() {
        return;
    }
    use egui::gui_zoom::kb_shortcuts::{ZOOM_IN, ZOOM_IN_SECONDARY, ZOOM_OUT, ZOOM_RESET};
    let (zoom_in, zoom_out, reset) = ui
        .input_mut(|i| (i.consume_shortcut(&ZOOM_IN) | i.consume_shortcut(&ZOOM_IN_SECONDARY), i.consume_shortcut(&ZOOM_OUT), i.consume_shortcut(&ZOOM_RESET)));
    if reset {
        view.scene_rect = fit(graph, catalog, area.size());
    } else if zoom_in || zoom_out {
        let current = area.width() / view.scene_rect.width();
        let wanted = if zoom_in { current * ZOOM_STEP } else { current / ZOOM_STEP };
        let zoom = wanted.clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
        view.scene_rect = Rect::from_center_size(view.scene_rect.center(), area.size() / zoom);
    } else {
        return;
    }
    editor.status = crate::i18n::tf("Graph zoom {zoom}%", &[("zoom", &format!("{:.0}", area.width() / view.scene_rect.width() * 100.0))]);
}

/// A view that shows every node, or the area around the origin for an empty graph.
fn fit(graph: &Graph, catalog: &Catalog, size: Vec2) -> Rect {
    let mut bounds = Rect::NOTHING;
    for node in &graph.nodes {
        if let Some(def) = catalog.def_of(node) {
            bounds = bounds.union(node_rect(node, def));
        }
    }
    let size = size.max(vec2(200.0, 150.0));
    if !bounds.is_positive() {
        return Rect::from_center_size(pos2(200.0, 150.0), size);
    }
    Rect::from_center_size(bounds.center(), size.max(bounds.size() + vec2(80.0, 80.0)))
}

/// A dot grid, so panning is visible.
fn paint_dots(ui: &egui::Ui, t: &Tokens, zoom: f32) {
    let clip = ui.clip_rect();
    let step = if zoom < 0.5 { 80.0 } else { 40.0 };
    let color = t.divider;
    let radius = (1.2 / zoom).min(3.0);
    let mut x = (clip.left() / step).floor() * step;
    let painter = ui.painter();
    while x <= clip.right() {
        let mut y = (clip.top() / step).floor() * step;
        while y <= clip.bottom() {
            painter.circle_filled(pos2(x, y), radius, color);
            y += step;
        }
        x += step;
    }
}

fn paint_link(painter: &egui::Painter, a: Pos2, b: Pos2, color: Color32, width: f32) {
    let dx = ((b.x - a.x).abs() * 0.5).max(40.0);
    let points = [a, a + vec2(dx, 0.0), b - vec2(dx, 0.0), b];
    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, Stroke::new(width, color)));
}

/// Whether a node with a pin of type `to` is offered for a link from `from` in the Add Node menu: one
/// it links to, or a list or map node of another item type, which takes the linked list's type.
fn offered(catalog: &Catalog, from: PinType, to: PinType) -> bool {
    // A component offers the nodes that take components; those of its type come from its type.
    if matches!(from, PinType::Component | PinType::ComponentOf(_)) {
        return from.connects_to(to);
    }
    matches!((from, to), (PinType::List(_), PinType::List(_)) | (PinType::Map(..), PinType::Map(..))) || from.links_to(to, catalog.converts)
}

fn link_pins(a: &PinPick, b: &PinPick, requests: &mut Requests) {
    if a.output == b.output || a.pin.node == b.pin.node {
        return;
    }
    let (from, to) = if a.output { (&a.pin, &b.pin) } else { (&b.pin, &a.pin) };
    requests.run("graph.link.add", json!({ "from": from, "to": to }));
}

/// One comment box: its title moves it with the nodes inside, its corner resizes it. Keyboard: Tab
/// to the title, arrows move, Ctrl + arrows resize, Enter edits the text, Delete removes it.
#[allow(clippy::too_many_arguments)]
fn comment_ui(
    ui: &mut egui::Ui,
    t: &Tokens,
    graph: &Graph,
    catalog: &Catalog,
    comment: &bayleaf_engine::graph::Comment,
    gesture: u64,
    view: &mut GraphView,
    requests: &mut Requests,
) {
    let rect = Rect::from_min_size(pos2(comment.position[0], comment.position[1]), vec2(comment.size[0], comment.size[1]));
    let painter = ui.painter().clone();
    painter.rect_filled(rect, theme::CARD_RADIUS, t.panel);
    let title_rect = Rect::from_min_size(rect.min, vec2(rect.width(), TITLE));
    painter.rect_filled(title_rect, egui::CornerRadius { nw: theme::CARD_RADIUS, ne: theme::CARD_RADIUS, sw: 0, se: 0 }, t.surface_hover);
    let id = ui.scope_id().with(("graph comment", comment.id));
    let first_line = comment.text.lines().next().unwrap_or_default().to_owned();
    let name = if first_line.is_empty() { "Comment".to_owned() } else { crate::i18n::tf("Comment: {first_line}", &[("first_line", &first_line.to_string())]) };

    // Typing the text.
    if let Some((editing, mut text)) = view.editing_comment.clone()
        && editing == comment.id
    {
        let field = title_rect.shrink2(vec2(6.0, 3.0));
        let response = ui.put(field, egui::TextEdit::singleline(&mut text).id(id.with("text")).char_limit(bayleaf_engine::graph::MAX_COMMENT_TEXT));
        labelled(ui, &response, "Comment text");
        if view.focus_comment == Some(comment.id) {
            response.request_focus();
            view.focus_comment = None;
        }
        if response.lost_focus() {
            // Enter or a click elsewhere keeps the text; Escape keeps the old one.
            if !ui.input(|i| i.key_pressed(egui::Key::Escape)) && text != comment.text {
                requests.run("graph.comment.set", json!({ "comment": comment.id, "text": text }));
            }
            view.editing_comment = None;
            view.focus_comment = Some(comment.id);
        } else {
            view.editing_comment = Some((editing, text));
        }
        view.focused |= response.has_focus();
        return;
    }
    painter.with_clip_rect(title_rect.shrink(4.0)).text(
        pos2(title_rect.left() + 10.0, title_rect.center().y),
        egui::Align2::LEFT_CENTER,
        if first_line.is_empty() { "Comment" } else { &first_line },
        egui::FontId::proportional(14.0),
        t.text,
    );

    let title = ui.interact(title_rect, id, Sense::click_and_drag());
    title.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    screen_bounds(ui, &title);
    if view.focus_comment == Some(comment.id) {
        title.request_focus();
        view.focus_comment = None;
    }
    // The nodes inside move with the box.
    let inside: Vec<&Node> = graph.nodes.iter().filter(|n| catalog.def_of(n).is_some_and(|d| rect.contains_rect(node_rect(n, d)))).collect();
    let move_by = |delta: Vec2, requests: &mut Requests, key: Option<String>| {
        let mut moves = vec![("graph.comment.set", json!({ "comment": comment.id, "position": [rect.min.x + delta.x, rect.min.y + delta.y] }))];
        for node in &inside {
            moves.push(("graph.node.move", json!({ "node": node.id, "position": [node.position[0] + delta.x, node.position[1] + delta.y] })));
        }
        for (command, params) in moves {
            match &key {
                Some(key) => requests.merge(command, params, key.clone()),
                None => requests.run(command, params),
            }
        }
    };
    if title.dragged_by(egui::PointerButton::Primary) {
        let delta = title.drag_delta();
        if delta != Vec2::ZERO {
            move_by(delta, requests, Some(format!("graph move {gesture}")));
        }
    }
    if title.drag_stopped() {
        requests.end_gesture = true;
    }
    let edit = title.double_clicked() || (title.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
    view.focused |= title.has_focus();
    ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
    if title.has_focus() {
        let (step, resize, delete) = ui.input(|i| {
            let mut d = Vec2::ZERO;
            for (key, v) in [
                (egui::Key::ArrowLeft, vec2(-1.0, 0.0)),
                (egui::Key::ArrowRight, vec2(1.0, 0.0)),
                (egui::Key::ArrowUp, vec2(0.0, -1.0)),
                (egui::Key::ArrowDown, vec2(0.0, 1.0)),
            ] {
                if i.key_pressed(key) {
                    d += v;
                }
            }
            let amount = if i.modifiers.shift { NUDGE / 4.0 } else { NUDGE };
            (d * amount, i.modifiers.command, i.key_pressed(egui::Key::Delete))
        });
        if step != Vec2::ZERO && resize {
            requests.run("graph.comment.set", json!({ "comment": comment.id, "size": [comment.size[0] + step.x, comment.size[1] + step.y] }));
        } else if step != Vec2::ZERO {
            move_by(step, requests, None);
        }
        if delete {
            requests.run("graph.comment.remove", json!({ "comment": comment.id }));
        }
        painter.rect_stroke(rect.expand(2.0), theme::CARD_RADIUS, Stroke::new(2.0, t.focus), egui::StrokeKind::Outside);
    }
    let mut start_editing = edit;
    title.context_menu(|ui| {
        if ui.add(egui::Button::new(tl("Edit Text")).shortcut_text("Enter")).clicked() {
            start_editing = true;
            ui.close();
        }
        if ui.add(egui::Button::new(tl("Delete Comment")).shortcut_text("Delete")).clicked() {
            requests.run("graph.comment.remove", json!({ "comment": comment.id }));
            ui.close();
        }
    });
    if start_editing {
        view.editing_comment = Some((comment.id, comment.text.clone()));
        view.focus_comment = Some(comment.id);
    }
    title.on_hover_text(tl("Drag to move it with the nodes inside; double-click to edit the text"));

    // The corner handle resizes the box.
    let handle_rect = Rect::from_min_max(rect.max - vec2(COMMENT_HANDLE, COMMENT_HANDLE), rect.max);
    let handle = ui.interact(handle_rect, id.with("size"), Sense::drag());
    handle.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, crate::i18n::tf("Resize {name}", &[("name", &name.to_string())])));
    screen_bounds(ui, &handle);
    let handle_color = if handle.hovered() || handle.dragged() { t.text } else { t.text_muted };
    for k in [4.0, 8.0, 12.0] {
        painter.line_segment([pos2(rect.max.x - k, rect.max.y - 3.0), pos2(rect.max.x - 3.0, rect.max.y - k)], Stroke::new(1.5, handle_color));
    }
    if handle.hovered() || handle.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
    }
    if handle.dragged() {
        let delta = handle.drag_delta();
        if delta != Vec2::ZERO {
            requests.merge(
                "graph.comment.set",
                json!({ "comment": comment.id, "size": [comment.size[0] + delta.x, comment.size[1] + delta.y] }),
                format!("graph comment size {gesture}"),
            );
        }
    }
    if handle.drag_stopped() {
        requests.end_gesture = true;
    }
}

/// The focused node's keys: the arrows move it a grid step (a quarter of one with Shift), and Delete
/// removes it, or the selection it is in, as one undo step.
fn node_keys(ui: &egui::Ui, node: &Node, gesture: u64, view: &GraphView, requests: &mut Requests) {
    let (step, delete) = ui.input(|i| {
        let mut d = Vec2::ZERO;
        for (key, v) in [
            (egui::Key::ArrowLeft, vec2(-1.0, 0.0)),
            (egui::Key::ArrowRight, vec2(1.0, 0.0)),
            (egui::Key::ArrowUp, vec2(0.0, -1.0)),
            (egui::Key::ArrowDown, vec2(0.0, 1.0)),
        ] {
            if i.key_pressed(key) {
                d += v;
            }
        }
        let amount = if i.modifiers.shift { NUDGE / 4.0 } else { NUDGE };
        (d * amount, i.key_pressed(egui::Key::Delete))
    });
    if step != Vec2::ZERO {
        requests.run("graph.node.move", json!({ "node": node.id, "position": [node.position[0] + step.x, node.position[1] + step.y] }));
    }
    if delete {
        let removing = if view.selected.contains(&node.id) { view.selected.clone() } else { vec![node.id] };
        for id in removing {
            requests.merge("graph.node.remove", json!({ "node": id }), format!("graph delete {gesture}"));
        }
        requests.end_gesture = true;
    }
}

#[allow(clippy::too_many_arguments)]
fn node_ui(
    ui: &mut egui::Ui,
    t: &Tokens,
    graph: &Graph,
    catalog: &Catalog,
    node: &Node,
    def: &NodeDef,
    has_problem: bool,
    gesture: u64,
    view: &mut GraphView,
    requests: &mut Requests,
    hovered_pin: &mut Option<PinPick>,
) {
    let rect = node_rect(node, def);
    let selected = view.selected.contains(&node.id);
    let painter = ui.painter().clone();
    painter.rect_filled(rect, theme::CARD_RADIUS, t.surface);
    let title_rect = Rect::from_min_size(rect.min, vec2(rect.width(), TITLE));
    let title_fill = if selected { t.accent } else { t.surface_active };
    let title_text = if selected { t.on_accent } else { t.text };
    painter.rect_filled(title_rect, egui::CornerRadius { nw: theme::CARD_RADIUS, ne: theme::CARD_RADIUS, sw: 0, se: 0 }, title_fill);
    let mut title_x = rect.left() + 10.0;
    if has_problem {
        painter.circle_filled(pos2(title_x + 6.0, title_rect.center().y), 7.0, t.warning);
        painter.text(pos2(title_x + 6.0, title_rect.center().y), egui::Align2::CENTER_CENTER, "!", egui::FontId::proportional(11.0), t.on_warning);
        title_x += 18.0;
    }
    painter.text(pos2(title_x, title_rect.center().y), egui::Align2::LEFT_CENTER, tl(def.label), egui::FontId::proportional(14.0), title_text);
    painter.text(
        pos2(rect.right() - 10.0, title_rect.center().y),
        egui::Align2::RIGHT_CENTER,
        format!("{}", node.id),
        egui::FontId::proportional(11.0),
        title_text,
    );

    let mark_note = view.marks.get(&node.id).map_or("", |mark| paint_mark(&painter, t, rect, *mark));
    let mark_note = format!("{mark_note}{}", debug::paint_node(&painter, t, rect, node.id, view));
    let breaks = debug::runs(def) && catalog.domain == bayleaf_engine::script::visual::CATALOG.domain;

    // The title is the node's handle: click selects, drag moves, keys move and delete.
    let id = ui.scope_id().with(("graph node", node.id));
    let title = ui.interact(title_rect, id, Sense::click_and_drag());
    let problem_note = if has_problem { ", has a problem" } else { "" };
    title.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            true,
            selected,
            crate::i18n::tf(
                "{node} node {id}{problem_note}{mark_note}",
                &[("node", tl(def.label)), ("id", &node.id.to_string()), ("problem_note", problem_note), ("mark_note", &mark_note)],
            ),
        )
    });
    screen_bounds(ui, &title);
    if view.focus_node == Some(node.id) {
        title.request_focus();
        view.focus_node = None;
    }
    let toggle = ui.input(|i| i.modifiers.command);
    let primary_drag_started = title.drag_started_by(egui::PointerButton::Primary);
    if title.clicked() && toggle {
        // Ctrl + click adds the node to the selection or takes it out.
        if selected {
            view.selected.retain(|id| *id != node.id);
        } else {
            view.selected.push(node.id);
        }
    } else if title.clicked() || ((primary_drag_started || title.gained_focus()) && !selected) {
        view.selected = vec![node.id];
    }
    // Clicking or dragging a node gives it the keyboard, so Delete and the arrows act on the graph.
    if title.clicked() || primary_drag_started {
        title.request_focus();
    }
    // Only the left button moves nodes; the right one pans the canvas.
    let pointer = ui.ctx().pointer_interact_pos().map(|p| ui.ctx().layer_transform_from_global(ui.layer_id()).unwrap_or_default() * p);
    let anchor = ui.input(|i| i.pointer.press_origin()).map(|p| ui.ctx().layer_transform_from_global(ui.layer_id()).unwrap_or_default() * p);
    if title.clicked() || primary_drag_started {
        view.active = true;
    }
    if primary_drag_started && let Some(pointer) = anchor {
        // Dragging a selected node moves every selected node, as one undo step.
        let moving = if view.selected.contains(&node.id) { view.selected.clone() } else { vec![node.id] };
        view.moving = Some((pointer, moving.iter().filter_map(|id| graph.node(*id)).map(|n| (n.id, n.position)).collect()));
    }
    if title.dragged_by(egui::PointerButton::Primary)
        && let (Some(pointer), Some((anchor, starts))) = (pointer, &view.moving)
    {
        // Each node goes where it was plus how far the pointer went on the canvas, so it keeps up at any zoom.
        let delta = pointer - *anchor;
        for (id, start) in starts {
            let position = [start[0] + delta.x, start[1] + delta.y];
            if graph.node(*id).is_some_and(|n| n.position != position) {
                requests.merge("graph.node.move", json!({ "node": id, "position": position }), format!("graph move {}", gesture));
            }
        }
    }
    if title.drag_stopped_by(egui::PointerButton::Primary) {
        view.moving = None;
        requests.end_gesture = true;
    }
    view.focused |= title.has_focus();
    // Arrows move the focused node instead of moving focus to the next widget.
    ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
    if title.has_focus() {
        // F9 sets or clears a breakpoint on a node that runs.
        if breaks {
            debug::break_key(ui, view, node.id, requests);
        }
        node_keys(ui, node, gesture, view, requests);
        painter.rect_stroke(rect.expand(2.0), theme::CARD_RADIUS, Stroke::new(2.0, t.focus), egui::StrokeKind::Outside);
    }
    title.context_menu(|ui| {
        ui.label(egui::RichText::new(tl(def.description)).small().color(t.text_muted));
        ui.separator();
        if !view.selected.contains(&node.id) {
            view.selected = vec![node.id];
        }
        if ui.add(egui::Button::new(tl("Copy")).shortcut_text("Ctrl+C")).clicked() {
            requests.clipboard = Some(false);
            ui.close();
        }
        if ui.add(egui::Button::new(tl("Duplicate")).shortcut_text("Ctrl+D")).clicked() {
            requests.clipboard = Some(true);
            ui.close();
        }
        if ui.add(egui::Button::new(tl("Delete Node")).shortcut_text("Delete")).clicked() {
            requests.run("graph.node.remove", json!({ "node": node.id }));
            ui.close();
        }
        if breaks {
            ui.separator();
            let toggle = ui.add_enabled(debug::can_break(view), egui::Button::new(tl("Toggle Breakpoint")).shortcut_text("F9"));
            if toggle.on_disabled_hover_text(tl("Save the script first: breakpoints are kept by file")).clicked() {
                debug::toggle(view, node.id, requests);
                ui.close();
            }
        }
    });
    title.on_hover_text(tl(def.description));

    let label_font = egui::FontId::proportional(13.0);
    let text_width = |text: &str| painter.layout_no_wrap(text.to_owned(), label_font.clone(), t.text).size().x;
    let column = field_column(def, rect, text_width);
    let rows = pin_rows(def);
    let mut y = rect.top() + TITLE + 3.0;
    for setting in def.settings.iter().filter(|s| s.shown()) {
        let rows = setting_rows(setting) as f32;
        let row = Rect::from_min_max(pos2(rect.left() + FIELD_INSET, y), pos2(rect.right() - FIELD_INSET, y + ROW * rows));
        setting_row(ui, &Lists { graph, search: &view.search }, node, setting, (row, column), gesture, requests);
        y += ROW * rows;
    }
    for (index, pin) in def.inputs.iter().enumerate() {
        let center = pin_pos(node, def, pin.name, false).unwrap_or(rect.left_top());
        let right = field_end(def, &rows, index, rect, column, text_width);
        pin_ui(ui, t, graph, catalog, node, def, pin, false, center, view, requests, hovered_pin);
        let linked = graph.link_into(node.id, pin.name).is_some();
        let has_field = !linked && pin.ty != PinType::Flow && !matches!(pin.default, PinDefault::Implicit(_));
        // A label longer than the column is cut where a field starts, never drawn under it.
        let label_end = if has_field { column - 4.0 } else { right };
        let label_rect = Rect::from_min_max(pos2(rect.left() + FIELD_INSET, center.y - ROW / 2.0), pos2(label_end, center.y + ROW / 2.0));
        ui.interact(label_rect, ui.scope_id().with(("pin label", node.id, pin.name, false)), Sense::hover()).on_hover_text(pin_hint(pin));
        painter.with_clip_rect(label_rect.intersect(painter.clip_rect())).text(
            pos2(label_rect.left(), center.y),
            egui::Align2::LEFT_CENTER,
            tl(pin.label),
            label_font.clone(),
            t.text,
        );
        if has_field {
            let field = Rect::from_min_max(pos2(column, center.y - ROW / 2.0 + 2.0), pos2(right, center.y + ROW / 2.0 - 2.0));
            input_editor(ui, (node, def), pin, field, gesture, requests, input_files(&view.search, node, pin));
        } else if let PinDefault::Implicit(meaning) = pin.default
            && !linked
        {
            // What the pin means without a link: a material's surface, or a field Set Component leaves as it is.
            let shown = if meaning == "unchanged" { tl("unchanged") } else { tl("surface") };
            painter.text(pos2(right, center.y), egui::Align2::RIGHT_CENTER, shown, egui::FontId::proportional(12.0), t.text_muted);
        }
    }
    for pin in def.outputs {
        let pin = &shown_output(graph, catalog, node, pin);
        let center = pin_pos(node, def, pin.name, true).unwrap_or(rect.right_top());
        pin_ui(ui, t, graph, catalog, node, def, pin, true, center, view, requests, hovered_pin);
        // Only the label itself, so an input's field beside it keeps its own hover.
        let width = painter.layout_no_wrap(tl(pin.label).to_owned(), egui::FontId::proportional(13.0), t.text).size().x;
        let label_rect = Rect::from_min_max(pos2(rect.right() - 12.0 - width - 4.0, center.y - ROW / 2.0), pos2(rect.right() - 12.0, center.y + ROW / 2.0));
        ui.interact(label_rect, ui.scope_id().with(("pin label", node.id, pin.name, true)), Sense::hover()).on_hover_text(pin_hint(pin));
        painter.text(pos2(rect.right() - 12.0, center.y), egui::Align2::RIGHT_CENTER, tl(pin.label), egui::FontId::proportional(13.0), t.text);
    }
}

/// Where the fields of a node's settings and inputs start: every label ends before this one
/// column, between a third and half of the node's width.
/// While a behaviour tree plays: an outline and a word under the card for what the node does now or
/// gave last (the word, so colour is not the only sign). Returns what its name says of it.
fn paint_mark(painter: &egui::Painter, t: &Tokens, rect: Rect, mark: crate::behaviour_panel::Mark) -> &'static str {
    use crate::behaviour_panel::Mark;
    let color = mark.color(t);
    let width = if mark == Mark::Running { 3.0 } else { 2.0 };
    painter.rect_stroke(rect.expand(2.0), theme::CARD_RADIUS, egui::Stroke::new(width, color), egui::StrokeKind::Outside);
    painter.text(rect.left_bottom() + vec2(2.0, 6.0), egui::Align2::LEFT_TOP, tl(mark.label()), egui::FontId::proportional(12.0), color);
    match mark {
        Mark::Running => ", running",
        Mark::Succeeded => ", succeeded last",
        Mark::Failed => ", failed last",
    }
}

fn field_column(def: &NodeDef, rect: Rect, text_width: impl Fn(&str) -> f32) -> f32 {
    // Colour stops span the node, with no label beside them.
    let widest = def
        .settings
        .iter()
        .filter(|s| s.shown() && setting_rows(s) == 1)
        .map(|s| text_width(tl(s.label)))
        .chain(def.inputs.iter().map(|p| text_width(tl(p.label))))
        .fold(0.0_f32, f32::max);
    rect.left() + (FIELD_INSET + widest + FIELD_GAP).clamp(rect.width() * 0.3, rect.width() * 0.5)
}

/// Where the field of input `index` ends: before the label of the output beside it, if there is one.
fn field_end(def: &NodeDef, rows: &[(Option<usize>, Option<usize>)], index: usize, rect: Rect, column: f32, text_width: impl Fn(&str) -> f32) -> f32 {
    let beside = rows.iter().find(|(i, _)| *i == Some(index)).and_then(|(_, o)| *o).and_then(|o| def.outputs.get(o));
    match beside {
        Some(beside) => (rect.right() - FIELD_INSET - text_width(tl(beside.label)) - FIELD_GAP).max(column + 36.0),
        None => rect.right() - FIELD_INSET,
    }
}

#[allow(clippy::too_many_arguments)]
fn pin_ui(
    ui: &mut egui::Ui,
    t: &Tokens,
    graph: &Graph,
    catalog: &Catalog,
    node: &Node,
    def: &NodeDef,
    pin: &PinDef,
    output: bool,
    center: Pos2,
    view: &mut GraphView,
    requests: &mut Requests,
    hovered_pin: &mut Option<PinPick>,
) {
    let pick = PinPick { pin: PinRef::new(node.id, pin.name), output, ty: pin.ty };
    let hit = Rect::from_center_size(center, vec2(PIN_RADIUS * 4.0, PIN_RADIUS * 4.0));
    let response = ui.interact(hit, ui.scope_id().with(("graph pin", node.id, pin.name, output)), Sense::click_and_drag());
    let links: Vec<String> = if output {
        graph.links_from(node.id, pin.name).filter_map(|l| graph.node(l.to.node).map(|n| node_name(catalog, n))).collect()
    } else {
        graph
            .links
            .iter()
            .filter(|l| l.to.node == node.id && l.to.pin == pin.name)
            .filter_map(|l| graph.node(l.from.node).map(|n| node_name(catalog, n)))
            .collect()
    };
    let side = if output { tl("Output") } else { tl("Input") };
    // A visual script node's Object input with nothing linked works on this object (or every object).
    let unlinked_object = (!output
        && links.is_empty()
        && pin.name == "target"
        && pin.ty == PinType::Object
        && catalog.domain == bayleaf_engine::script::visual::CATALOG.domain
        && node.values.get("object").and_then(Value::as_str).is_none_or(|name| name.trim().is_empty()))
    .then(|| bayleaf_engine::script::visual::unlinked_object(&node.kind))
    .flatten();
    let linked = if let Some(object) = unlinked_object {
        crate::i18n::tf("not linked: {object}", &[("object", tl(object))])
    } else if links.is_empty() {
        tl("not linked").to_owned()
    } else if output {
        crate::i18n::tf("linked to {nodes}", &[("nodes", &links.join(", "))])
    } else {
        crate::i18n::tf("linked from {nodes}", &[("nodes", &links.join(", "))])
    };
    let picked_here = view.picked.as_ref() == Some(&pick);
    // The value it carried last, while the watched script runs.
    let last = debug::pin_value(view, graph, (node.id, pin.name, output)).map(str::to_owned);
    let last_note = last.as_ref().map_or_else(String::new, |value| crate::i18n::tf(", last value {value}", &[("value", value)]));
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            true,
            picked_here,
            crate::i18n::tf(
                "{side} {pin} ({type}) of {node} {id}, {linked}{last}",
                &[
                    ("side", side),
                    ("pin", tl(pin.label)),
                    ("type", tl(pin.ty.label())),
                    ("node", tl(def.label)),
                    ("id", &node.id.to_string()),
                    ("linked", &linked.to_string()),
                    ("last", &last_note),
                ],
            ),
        )
    });
    let mut hint = pin_hint(pin);
    if let Some(object) = unlinked_object {
        hint = format!("{hint}\n{}", crate::i18n::tf("Not linked: works on {object}", &[("object", tl(object))]));
    }
    if let Some(value) = &last {
        hint = format!("{hint}\n{}", crate::i18n::tf("Last value: {value}", &[("value", value)]));
    }
    let response = response.on_hover_text(hint);
    screen_bounds(ui, &response);

    let hot = response.hovered() || response.has_focus() || picked_here;
    let r = if hot { PIN_RADIUS + 1.5 } else { PIN_RADIUS };
    let painter = ui.painter();
    let filled = !links.is_empty();
    paint_pin(painter, t, pin.ty, center, r, filled);
    view.focused |= response.has_focus();
    if response.has_focus() {
        painter.circle_stroke(center, r + 4.0, Stroke::new(2.0, t.focus));
    }
    if response.contains_pointer() {
        *hovered_pin = Some(pick.clone());
    }

    if response.drag_started() {
        // Dragging from a linked input picks up its link from the other end.
        match (output, graph.link_into(node.id, pin.name)) {
            (false, Some(link)) if pin.ty != PinType::Flow => {
                let from = link.from.clone();
                let ty = graph.node(from.node).and_then(|n| catalog.def_of(n)).and_then(|d| d.output(&from.pin)).map_or(pin.ty, |p| p.ty);
                requests.run("graph.link.remove", json!({ "node": node.id, "pin": pin.name }));
                view.drag = Some(PinPick { pin: from, output: true, ty });
            }
            _ => view.drag = Some(pick.clone()),
        }
    }
    if response.clicked() {
        // Click or Enter: start a link here, or finish the one started on another pin.
        match view.picked.take() {
            Some(first) if first != pick => link_pins(&first, &pick, requests),
            Some(_) => {}
            None => view.picked = Some(pick.clone()),
        }
    }
    response.context_menu(|ui| {
        if ui.add_enabled(!links.is_empty(), egui::Button::new(tl("Remove Links"))).clicked() {
            requests.run("graph.link.remove", json!({ "node": node.id, "pin": pin.name }));
            ui.close();
        }
        if ui.button(tl("Start Link Here")).clicked() {
            view.picked = Some(pick.clone());
            ui.close();
        }
    });
}

/// Draws a pin of type `ty` at `center`, `r` across from its middle: filled while it is linked. Each
/// kind of pin has a shape of its own as well as a colour.
pub(crate) fn paint_pin(painter: &egui::Painter, t: &Tokens, ty: PinType, center: Pos2, r: f32, filled: bool) {
    let color = pin_color(t, ty);
    if ty == PinType::Flow {
        // Flow pins are arrows, so they differ from data pins by shape as well as colour.
        let points = vec![center + vec2(-r, -r), center + vec2(r, 0.0), center + vec2(-r, r)];
        painter.add(egui::Shape::convex_polygon(points, if filled { color } else { t.surface }, Stroke::new(2.0, color)));
    } else if ty == PinType::Int {
        // Whole-number pins are rings with a dot.
        painter.circle(center, r, if filled { color } else { t.surface }, Stroke::new(2.0, color));
        painter.circle_filled(center, r * 0.35, if filled { t.surface } else { color });
    } else if ty == PinType::Text {
        // Text pins are squares.
        let rect = Rect::from_center_size(center, vec2(r * 2.0, r * 2.0));
        painter.rect(rect, 1.0, if filled { color } else { t.surface }, Stroke::new(2.0, color), egui::StrokeKind::Middle);
    } else if let PinType::List(_) | PinType::Map(..) = ty {
        // List pins are three rows, map pins two columns of them (keys and values), so they differ
        // from one value's pin by shape as well as by name.
        let frame = Rect::from_center_size(center, vec2(r * 2.0, r * 2.0));
        painter.rect(frame, 1.5, if filled { color } else { t.surface }, Stroke::new(1.5, color), egui::StrokeKind::Middle);
        let ink = if filled { t.surface } else { color };
        let columns: &[(f32, f32)] = if matches!(ty, PinType::Map(..)) { &[(-0.6, -0.1), (0.1, 0.6)] } else { &[(-0.6, 0.6)] };
        for (left, right) in columns {
            for row in [-0.45, 0.0, 0.45] {
                let y = center.y + row * r;
                painter.line_segment([pos2(center.x + left * r, y), pos2(center.x + right * r, y)], Stroke::new(1.5, ink));
            }
        }
    } else if ty == PinType::Object {
        // Object pins are diamonds.
        let d = r + 1.0;
        let points = vec![center + vec2(0.0, -d), center + vec2(d, 0.0), center + vec2(0.0, d), center + vec2(-d, 0.0)];
        painter.add(egui::Shape::convex_polygon(points, if filled { color } else { t.surface }, Stroke::new(2.0, color)));
    } else {
        painter.circle(center, r, if filled { color } else { t.surface }, Stroke::new(2.0, color));
    }
}

/// What hovering a pin, its label or its value says: the pin's name and the type of data it carries.
/// An output pin as its node's inputs make it: a number-or-vector output shows what it gives (a
/// vector, a number or a whole number), in its colour, hint and accessible name.
fn shown_output(graph: &Graph, catalog: &Catalog, node: &Node, pin: &PinDef) -> PinDef {
    if pin.ty == PinType::Any { PinDef { ty: graph.output_type(catalog, &PinRef::new(node.id, pin.name)), ..*pin } } else { *pin }
}

fn pin_hint(pin: &PinDef) -> String {
    let meaning = match pin.ty {
        PinType::Flow => "what runs next",
        PinType::Float => "one number",
        PinType::Vec3 => "three numbers: X, Y and Z",
        PinType::Color => "red, green and blue",
        PinType::Bool => "true or false",
        PinType::Any => "a number or a vector, by what is linked",
        PinType::Value => "any one value: a number, vector, true/false, whole number, text or object",
        PinType::Object => "an object in the scene, or none",
        PinType::Text => "letters, words and numbers as written",
        PinType::Int => "a whole number",
        PinType::Component => "a component of any type on an object: a script or a built-in one, or none",
        PinType::ComponentOf(_) => "a component of this type, or of a type derived from it, on an object, or none",
        PinType::Motion => "what plays on a skeleton: a clip, a mix or a layer",
        PinType::Behaviour => "a node of the tree and the nodes below it",
        PinType::List(_) => "values of one type in order, by index from 0",
        PinType::Map(..) => "values of one type under keys of one type",
    };
    crate::i18n::tf("{pin}: {type} ({meaning})", &[("pin", tl(pin.label)), ("type", tl(pin.ty.label())), ("meaning", meaning)])
}

fn node_name(catalog: &Catalog, node: &Node) -> String {
    format!("{} {}", catalog.def_of(node).map_or(node.kind.as_str(), |d| tl(d.label)), node.id)
}

/// The stored value of an input or setting, or its default.
fn value_or(node: &Node, name: &str, default: Value) -> Value {
    node.values.get(name).cloned().unwrap_or(default)
}

fn triple(value: &Value, default: [f32; 3]) -> [f32; 3] {
    bayleaf_engine::graph::as_triple(value).unwrap_or(default)
}

/// The project's files an unlinked input chooses from, when it names a file: the data files, for
/// the file a Data File node reads.
fn input_files<'a>(search: &'a SearchChoices, node: &Node, pin: &PinDef) -> Option<&'a [String]> {
    let named = node.kind == "dataFile" && pin.name == "file";
    search.files.iter().find(|(name, _)| named && *name == "data").map(|(_, files)| files.as_slice())
}

/// The field of an unlinked input; `files` are the project's files it chooses from when it names one.
fn input_editor(ui: &mut egui::Ui, (node, def): (&Node, &NodeDef), pin: &PinDef, rect: Rect, gesture: u64, requests: &mut Requests, files: Option<&[String]>) {
    if let Some(files) = files {
        file_input(ui, (node, def), pin, files, rect, requests);
        return;
    }
    let key = format!("graph set {} {} {gesture}", node.id, pin.name);
    let name = crate::i18n::tf("{pin} of {node} {id}", &[("pin", tl(pin.label)), ("node", tl(def.label)), ("id", &node.id.to_string())]);
    let hint = pin_hint(pin);
    match pin.ty {
        PinType::Float | PinType::Any | PinType::Value => {
            let default = match pin.default {
                PinDefault::Float(v) => v,
                _ => 0.0,
            };
            let current = value_or(node, pin.name, json!(default));
            if let Some(mut v) = bayleaf_engine::graph::as_f32(&current) {
                let response = ui.put(rect, egui::DragValue::new(&mut v).speed(0.01).max_decimals(3)).wrap_drag().on_hover_text(&hint);
                labelled(ui, &response, &name);
                commit(&response, requests, || ("graph.node.set", json!({ "node": node.id, "name": pin.name, "value": v })), key);
            } else {
                ui.put(rect, egui::Label::new(tl("vector")));
            }
        }
        PinType::Vec3 => {
            let default = match pin.default {
                PinDefault::Vec3(v) => v,
                PinDefault::Float(v) => [v; 3],
                _ => [0.0; 3],
            };
            let mut v = triple(&value_or(node, pin.name, Value::Null), default);
            vec3_editor(ui, rect, &mut v, &name, Some(&hint), requests, node.id, pin.name, key);
        }
        PinType::Color => {
            let default = match pin.default {
                PinDefault::Color(v) => v,
                _ => [0.0; 3],
            };
            let mut v = triple(&value_or(node, pin.name, Value::Null), default);
            let response = ui
                .put(Rect::from_min_size(rect.min, vec2(rect.width().min(48.0), rect.height())), |ui: &mut egui::Ui| ui.color_edit_button_rgb(&mut v))
                .on_hover_text(&hint);
            labelled(ui, &response, &name);
            commit(&response, requests, || ("graph.node.set", json!({ "node": node.id, "name": pin.name, "value": v })), key);
        }
        PinType::Bool => {
            let default = matches!(pin.default, PinDefault::Bool(true));
            let mut b = value_or(node, pin.name, json!(default)).as_bool().unwrap_or(default);
            let response = ui.put(Rect::from_min_size(rect.min, vec2(rect.height(), rect.height())), egui::Checkbox::without_text(&mut b)).on_hover_text(&hint);
            labelled(ui, &response, &name);
            if response.changed() {
                requests.run("graph.node.set", json!({ "node": node.id, "name": pin.name, "value": b }));
            }
        }
        PinType::Int => {
            let default = match pin.default {
                PinDefault::Int(n) => n,
                _ => 0,
            };
            let mut v = value_or(node, pin.name, json!(default)).as_i64().and_then(|n| i32::try_from(n).ok()).unwrap_or(default);
            let response = ui.put(rect, crate::number::whole(&mut v, |d| d.speed(0.1))).wrap_drag().on_hover_text(&hint);
            labelled(ui, &response, &name);
            commit(&response, requests, || ("graph.node.set", json!({ "node": node.id, "name": pin.name, "value": v })), key);
        }
        PinType::Text => {
            let default = match pin.default {
                PinDefault::Text(text) => text,
                _ => "",
            };
            let mut text = value_or(node, pin.name, json!(default)).as_str().unwrap_or(default).to_owned();
            let response = text_field(ui, rect, &mut text).on_hover_text(&hint);
            labelled(ui, &response, &name);
            // A file pin takes a file of its kind dragged from the Project panel: its path.
            if let Some(setting) = file_pin(&node.kind, pin.name)
                && let Some(path) = crate::value_editor::file_drop(ui, &response, |path| file_setting_takes(setting, path))
            {
                requests.run("graph.node.set", json!({ "node": node.id, "name": pin.name, "value": path }));
                return;
            }
            commit(&response, requests, || ("graph.node.set", json!({ "node": node.id, "name": pin.name, "value": text })), key);
        }
        // An unlinked object input means the node's own choice (named in its settings, or this object).
        PinType::Flow | PinType::Object | PinType::Component | PinType::ComponentOf(_) | PinType::Motion | PinType::Behaviour => {}
        // A list or map comes only from a link; unlinked, the node works on the one it names.
        PinType::List(_) | PinType::Map(..) => {}
    }
}

/// A one-line text field filling `rect` and no taller, so fields in rows one under another stay apart.
fn text_field(ui: &mut egui::Ui, rect: Rect, text: &mut String) -> egui::Response {
    ui.put(rect, |ui: &mut egui::Ui| {
        ui.spacing_mut().interact_size.y = rect.height();
        ui.add(egui::TextEdit::singleline(text).margin(FIELD_MARGIN).align(egui::Align2::LEFT_CENTER).desired_width(rect.width()).min_size(rect.size()))
    })
}

#[allow(clippy::too_many_arguments)]
fn vec3_editor(ui: &mut egui::Ui, rect: Rect, v: &mut [f32; 3], name: &str, hint: Option<&str>, requests: &mut Requests, node: u32, field: &str, key: String) {
    let width = (rect.width() - 4.0) / 3.0;
    let mut changed = false;
    let mut ended = false;
    for (i, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
        let cell = Rect::from_min_size(rect.min + vec2(i as f32 * (width + 2.0), 0.0), vec2(width, rect.height()));
        let response = ui.put(cell, egui::DragValue::new(&mut v[i]).speed(0.01).max_decimals(2)).wrap_drag();
        let response = match hint {
            Some(hint) => response.on_hover_text(hint),
            None => response,
        };
        labelled(ui, &response, &format!("{name} {axis}"));
        changed |= response.changed();
        ended |= response.drag_stopped() || response.lost_focus();
    }
    if changed {
        requests.merge("graph.node.set", json!({ "node": node, "name": field, "value": v }), key);
    }
    if ended {
        requests.end_gesture = true;
    }
}

/// What a node's settings choose from: the graph (its variables) and what searches can name.
struct Lists<'a> {
    graph: &'a Graph,
    search: &'a SearchChoices,
}

fn setting_row(
    ui: &mut egui::Ui,
    lists: &Lists<'_>,
    node: &Node,
    setting: &bayleaf_engine::graph::SettingDef,
    (row, column): (Rect, f32),
    gesture: u64,
    requests: &mut Requests,
) {
    let t = theme::tokens(ui);
    let key = format!("graph set {} {} {gesture}", node.id, setting.name);
    // Colour stops: their bar across the node, and the chosen stop's row under it.
    if let SettingKind::Stops(_) = setting.kind {
        let stops = bayleaf_render::material::stops_of(lists.graph, node.id);
        let interpolation = bayleaf_render::material::interpolation_of(lists.graph, node.id);
        let area = row.shrink2(vec2(0.0, (row.height() - crate::ramp_editor::height(crate::ramp_editor::ON_NODE)).max(0.0) / 2.0));
        let edited =
            crate::ramp_editor::show(ui, area, ui.scope_id().with(("node stops", node.id, setting.name)), &stops, interpolation, crate::ramp_editor::ON_NODE);
        if let Some(stops) = edited.stops {
            requests.merge("graph.node.set", json!({ "node": node.id, "name": setting.name, "value": bayleaf_engine::graph::stops_json(&stops) }), key);
        }
        if edited.ended {
            requests.end_gesture = true;
        }
        return;
    }
    // The label is cut where the field starts, never drawn under it.
    let label = Rect::from_min_max(row.min, pos2(column - 4.0, row.bottom()));
    ui.painter().with_clip_rect(label.intersect(ui.painter().clip_rect())).text(
        pos2(row.left(), row.center().y),
        egui::Align2::LEFT_CENTER,
        tl(setting.label),
        egui::FontId::proportional(13.0),
        t.text_muted,
    );
    let field = Rect::from_min_max(pos2(column, row.top() + 2.0), pos2(row.right(), row.bottom() - 2.0));
    let name = crate::i18n::tf("{setting} of node {id}", &[("setting", tl(setting.label)), ("id", &node.id.to_string())]);
    // A variable node picks its variable from the script's own; its Value takes that one's type.
    if setting.name == "name" && bayleaf_engine::script::visual::VARIABLE_KINDS.contains(&node.kind.as_str()) {
        variable_picker(ui, lists.graph, node, bayleaf_engine::script::visual::item_type(node), setting, field, requests);
        return;
    }
    // A list or map node picks one the script declares, of its kind; it keeps what that one holds.
    if setting.name == "name" && bayleaf_engine::script::visual::COLLECTION_KINDS.contains(&node.kind.as_str()) {
        collection_picker(ui, lists.graph, node, setting, field, requests);
        return;
    }
    // A node naming an event picks it from a list: this script's events, or (for another script's)
    // the events of the script its component input names, else every script's.
    if setting.name == "event" && bayleaf_engine::script::visual::EVENT_KINDS.contains(&node.kind.as_str()) {
        own_event_picker(ui, lists.graph, node, setting, field, requests);
        return;
    }
    if setting.name == "event" && bayleaf_engine::script::visual::SCRIPT_EVENT_KINDS.contains(&node.kind.as_str()) {
        script_event_picker(ui, lists, node, setting, field, requests);
        return;
    }
    // The script a node names another's event of follows the event chosen; it is shown, not typed.
    if setting.name == "script" && bayleaf_engine::script::visual::SCRIPT_EVENT_KINDS.contains(&node.kind.as_str()) {
        let shown = node.values.get("script").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("—").to_owned();
        let response = ui.put(field, egui::Label::new(egui::RichText::new(shown.clone()).color(theme::tokens(ui).text_muted)).truncate());
        labelled(ui, &response, &crate::i18n::tf("Script of node {id}: {current}", &[("id", &node.id.to_string()), ("current", &shown)]));
        return;
    }
    if setting.name == "function" && bayleaf_engine::script::visual::FUNCTION_KINDS.contains(&node.kind.as_str()) {
        function_picker(ui, lists, node, setting, field, requests);
        return;
    }
    // The script whose function a Call Function calls follows the function chosen.
    if setting.name == "script" && node.kind == "callFunction" {
        let shown = node.values.get("script").and_then(Value::as_str).filter(|s| !s.is_empty()).map_or_else(|| tl("This script").to_owned(), str::to_owned);
        let response = ui.put(field, egui::Label::new(egui::RichText::new(shown.clone()).color(theme::tokens(ui).text_muted)).truncate());
        labelled(ui, &response, &crate::i18n::tf("Script of node {id}: {current}", &[("id", &node.id.to_string()), ("current", &shown)]));
        return;
    }
    // A behaviour tree's Run Function names a function of its object's scripts: typed, or chosen
    // from those they declare.
    if setting.name == "function" && node.kind == "runFunction" {
        tree_function_field(ui, lists.search, node, setting, field, requests);
        return;
    }
    // A Property or Set Property node picks a property; its Value takes that one's type.
    if setting.name == "name" && bayleaf_engine::script::visual::PROPERTY_KINDS.contains(&node.kind.as_str()) {
        property_picker(ui, lists.graph, node, bayleaf_engine::script::visual::item_type(node), setting, field, requests);
        return;
    }
    // Get, Try Get and Set Component pick a component whose fields scripts can use; the node's
    // pins follow the choice.
    if setting.name == "component" && COMPONENT_KINDS.contains(&node.kind.as_str()) {
        component_picker(ui, lists.search, node, setting, field, requests);
        return;
    }
    // A search picks a component, a script or a tag, or takes a script dragged from the Project panel.
    if setting.name == "kind" && SEARCH_KINDS.contains(&node.kind.as_str()) {
        kind_picker(ui, lists.search, node, setting, field, requests);
        return;
    }
    // An Enum Value picks an enum of the project, then one of its names (or flags).
    if node.kind == "enumValue" && setting.name == "enum" {
        enum_file_picker(ui, lists.search, node, setting, field, requests);
        return;
    }
    if node.kind == "enumValue" && setting.name == "value" {
        enum_name_picker(ui, lists.search, node, setting, field, requests);
        return;
    }
    match setting.kind {
        // Kept by the node, not shown; colour stops are drawn above.
        SettingKind::Names | SettingKind::Points(_) | SettingKind::Stops(_) => {}
        SettingKind::Float(default) => {
            let mut v = bayleaf_engine::graph::as_f32(&value_or(node, setting.name, json!(default))).unwrap_or(default);
            let response = ui.put(field, egui::DragValue::new(&mut v).speed(0.01).max_decimals(3)).wrap_drag();
            labelled(ui, &response, &name);
            commit(&response, requests, || ("graph.node.set", json!({ "node": node.id, "name": setting.name, "value": v })), key);
        }
        SettingKind::Color(default) => {
            let mut v = triple(&value_or(node, setting.name, Value::Null), default);
            let response = ui.put(Rect::from_min_size(field.min, vec2(48.0, field.height())), |ui: &mut egui::Ui| ui.color_edit_button_rgb(&mut v));
            labelled(ui, &response, &name);
            commit(&response, requests, || ("graph.node.set", json!({ "node": node.id, "name": setting.name, "value": v })), key);
        }
        SettingKind::Vec3(default) => {
            let mut v = triple(&value_or(node, setting.name, Value::Null), default);
            vec3_editor(ui, field, &mut v, &name, None, requests, node.id, setting.name, key);
        }
        SettingKind::Text(default) | SettingKind::Name(default) => {
            // A file setting chooses one of the project's files of its kind, searched in a popup.
            if !setting.files.is_empty()
                && let Some((_, files)) = lists.search.files.iter().find(|(name, _)| *name == setting.name)
            {
                file_setting(ui, node, setting, files, field, requests);
                return;
            }
            let mut text = value_or(node, setting.name, json!(default)).as_str().unwrap_or(default).to_owned();
            let response = text_field(ui, field, &mut text);
            labelled(ui, &response, &name);
            if response.changed() {
                requests.merge("graph.node.set", json!({ "node": node.id, "name": setting.name, "value": text }), key);
            }
            if response.lost_focus() {
                requests.end_gesture = true;
            }
        }
        SettingKind::Choice(choices) => {
            let default = choices.first().copied().unwrap_or_default();
            let current = value_or(node, setting.name, json!(default)).as_str().unwrap_or(default).to_owned();
            let mut picked = None;
            let response = ui.put(field, |ui: &mut egui::Ui| {
                craft_ui::ComboBox::from_id_salt(("graph choice", node.id, setting.name))
                    .selected_text(current.as_str())
                    .width(field.width())
                    .truncate()
                    .show_ui(ui, |ui| {
                        for choice in choices {
                            if ui.selectable_label(current == *choice, *choice).clicked() && current != *choice {
                                picked = Some(*choice);
                            }
                        }
                    })
                    .response
            });
            labelled(ui, &response, &format!("{name}: {current}"));
            if let Some(choice) = picked {
                requests.merge("graph.node.set", json!({ "node": node.id, "name": setting.name, "value": choice }), key);
                requests.end_gesture = true;
            }
        }
    }
}

/// The component a Get, Try Get or Set Component node reads or sets: a component whose fields scripts
/// can use (Set Component leaves out those physics reads only when play starts), or a project script
/// that declares properties, chosen from the list or dragged from the Project panel. Choosing a
/// script also keeps its property names on the node, as one undo step.
fn component_picker(ui: &mut egui::Ui, search: &SearchChoices, node: &Node, setting: &bayleaf_engine::graph::SettingDef, field: Rect, requests: &mut Requests) {
    let current = bayleaf_engine::script::visual::component_of(node)
        .map_or_else(|| node.values.get(setting.name).and_then(Value::as_str).unwrap_or_default().to_owned(), |c| c.label.to_owned());
    let setting_it = node.kind == "setComponent";
    let mut chosen = None;
    let mut script_chosen: Option<String> = None;
    let response = ui.put(field, |ui: &mut egui::Ui| {
        craft_ui::ComboBox::from_id_salt(("component", node.id))
            .width(field.width())
            .truncate()
            .selected_text(current.clone())
            .show_ui(ui, |ui| {
                let t = theme::tokens(ui);
                ui.label(egui::RichText::new(tl("Components")).small().color(t.text_muted));
                for component in bayleaf_engine::script::visual::COMPONENTS.iter().filter(|c| !setting_it || c.settable()) {
                    if ui.selectable_label(component.label == current, tl(component.label)).clicked() && component.label != current {
                        chosen = Some(component.label);
                    }
                }
                let scripts: Vec<&(String, Vec<String>)> = search.scripts.iter().filter(|(_, p)| !p.is_empty()).collect();
                if !scripts.is_empty() {
                    ui.label(egui::RichText::new(tl("Scripts")).small().color(t.text_muted));
                }
                for (name, _) in scripts {
                    if ui.selectable_label(*name == current, name).clicked() && *name != current {
                        script_chosen = Some(name.clone());
                    }
                }
            })
            .response
    });
    labelled(
        ui,
        &response,
        &crate::i18n::tf(
            "{setting} of node {id}: {current}",
            &[("setting", tl(setting.label)), ("id", &node.id.to_string()), ("current", &current.to_string())],
        ),
    );
    // A script dragged from the Project panel, when it declares properties.
    let declared = |module: &str| search.scripts.iter().any(|(n, p)| *n == script_name(module) && !p.is_empty());
    if let Some(module) = crate::value_editor::file_drop(ui, &response, |path| (path.ends_with(".bscript") || path.ends_with(".wasm")) && declared(path)) {
        script_chosen = Some(script_name(&module));
    }
    if let Some(choice) = chosen {
        requests.run("graph.node.set", json!({ "node": node.id, "name": setting.name, "value": choice }));
    }
    if let Some(name) = script_chosen
        && let Some((_, properties)) = search.scripts.iter().find(|(n, _)| *n == name)
    {
        let key = format!("component {} {}", node.id, name);
        requests.merge("graph.node.set", json!({ "node": node.id, "name": setting.name, "value": name }), key.clone());
        requests.merge("graph.node.set", json!({ "node": node.id, "name": "fields", "value": properties }), key);
    }
}

/// What a search node looks for: a list of components, the project's scripts and the scene's tags.
/// A script dragged from the Project panel onto it is chosen by its name.
fn kind_picker(ui: &mut egui::Ui, search: &SearchChoices, node: &Node, setting: &bayleaf_engine::graph::SettingDef, field: Rect, requests: &mut Requests) {
    let default = match setting.kind {
        SettingKind::Text(default) => default,
        _ => "",
    };
    let current = node.values.get(setting.name).and_then(Value::as_str).unwrap_or(default).to_owned();
    let mut chosen = None;
    let response = ui.put(field, |ui: &mut egui::Ui| {
        let t = theme::tokens(ui);
        craft_ui::ComboBox::from_id_salt(("search kind", node.id))
            .width(field.width())
            .truncate()
            .selected_text(current.clone())
            .show_ui(ui, |ui| {
                let groups: [(&str, Vec<&str>); 3] = [
                    ("Components", search.components.clone()),
                    ("Scripts", search.scripts.iter().map(|(n, _)| n.as_str()).collect()),
                    ("Tags", search.tags.iter().map(String::as_str).collect()),
                ];
                for (heading, choices) in groups.iter().filter(|(_, c)| !c.is_empty()) {
                    ui.label(egui::RichText::new(tl(heading)).small().color(t.text_muted));
                    for choice in choices {
                        if ui.selectable_label(*choice == current, *choice).clicked() && *choice != current {
                            chosen = Some((*choice).to_owned());
                        }
                    }
                }
            })
            .response
    });
    labelled(
        ui,
        &response,
        &crate::i18n::tf(
            "{setting} of node {id}: {current}",
            &[("setting", tl(setting.label)), ("id", &node.id.to_string()), ("current", &current.to_string())],
        ),
    );
    if let Some(module) = crate::value_editor::file_drop(ui, &response, |path| path.ends_with(".bscript") || path.ends_with(".wasm")) {
        chosen = Some(script_name(&module));
    }
    if let Some(choice) = chosen {
        requests.run("graph.node.set", json!({ "node": node.id, "name": setting.name, "value": choice }));
    }
}

/// The variable a variable node reads or sets: one of the script's variables of its type (and any
/// name other nodes of that type use without a declaration), or a new one.
fn variable_picker(
    ui: &mut egui::Ui,
    graph: &Graph,
    node: &Node,
    ty: bayleaf_engine::graph::VariableType,
    setting: &bayleaf_engine::graph::SettingDef,
    field: Rect,
    requests: &mut Requests,
) {
    let default = match setting.kind {
        bayleaf_engine::graph::SettingKind::Name(default) => default,
        _ => "",
    };
    let kinds = bayleaf_engine::script::visual::VARIABLE_KINDS;
    let current = node.values.get("name").and_then(Value::as_str).unwrap_or(default).to_owned();
    // Every variable that holds one value, of any type: the node takes the type of the one chosen.
    let mut names: Vec<String> = graph.variables.iter().filter(|v| v.shape.is_single()).map(|v| v.name.clone()).collect();
    for other in graph.nodes.iter().filter(|n| kinds.contains(&n.kind.as_str())) {
        if let Some(used) = other.values.get("name").and_then(Value::as_str).or(Some(default))
            && !names.iter().any(|n| n == used)
        {
            names.push(used.to_owned());
        }
    }
    let shown = if current.is_empty() { "Choose a variable".to_owned() } else { current.clone() };
    let response = ui.put(field, |ui: &mut egui::Ui| {
        craft_ui::ComboBox::from_id_salt(("variable", node.id))
            .width(field.width())
            .truncate()
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for choice in &names {
                    if ui.selectable_label(*choice == current, choice).clicked() && *choice != current {
                        requests.run("graph.node.set", json!({ "node": node.id, "name": "name", "value": choice }));
                    }
                }
                if !names.is_empty() {
                    ui.separator();
                }
                if ui
                    .button(tl("New Variable…"))
                    .on_hover_text(crate::i18n::tf("Declare a new {type} variable for this node", &[("type", tl(ty.label()))]))
                    .clicked()
                {
                    let stem = kinds[0];
                    let fresh =
                        (1..).map(|n| format!("{stem}{n}")).find(|n| graph.variable(n).is_none() && !names.contains(n)).unwrap_or_else(|| stem.to_owned());
                    requests.run("graph.variable.add", json!({ "name": fresh, "type": ty }));
                    requests.run("graph.node.set", json!({ "node": node.id, "name": "name", "value": fresh }));
                }
            })
            .response
    });
    labelled(
        ui,
        &response,
        &crate::i18n::tf(
            "{setting} of node {id}: {current}",
            &[("setting", tl(setting.label)), ("id", &node.id.to_string()), ("current", &current.to_string())],
        ),
    );
}

/// A Function, Return or Call Function node picks one of the script's functions; its pins follow
/// the function's inputs and outputs.
fn function_picker(ui: &mut egui::Ui, lists: &Lists<'_>, node: &Node, setting: &bayleaf_engine::graph::SettingDef, field: Rect, requests: &mut Requests) {
    let graph = lists.graph;
    let current = node.values.get("function").and_then(Value::as_str).unwrap_or_default().to_owned();
    if node.kind == "callFunction"
        && let Some(scripts) = called_scripts(lists, node)
    {
        other_function_picker(ui, lists.search, node, &scripts, setting, field, requests);
        return;
    }
    let shown = if current.is_empty() { tl("Choose a function").to_owned() } else { current.clone() };
    let response = ui.put(field, |ui: &mut egui::Ui| {
        craft_ui::ComboBox::from_id_salt(("function", node.id))
            .width(field.width())
            .truncate()
            .selected_text(shown)
            .show_ui(ui, |ui| {
                if graph.functions.is_empty() {
                    ui.label(egui::RichText::new(tl("No functions yet: Add Function in the panel beside the graph")).small());
                }
                for function in &graph.functions {
                    if ui.selectable_label(function.name == current, &function.name).clicked() && function.name != current {
                        // The pins first, so links to pins the new function also has stay.
                        requests
                            .run("graph.node.set", json!({ "node": node.id, "name": "inputs", "value": bayleaf_engine::graph::param_pins(&function.inputs) }));
                        requests.run(
                            "graph.node.set",
                            json!({ "node": node.id, "name": "outputs", "value": bayleaf_engine::graph::param_pins(&function.outputs) }),
                        );
                        requests.run("graph.node.set", json!({ "node": node.id, "name": "function", "value": function.name }));
                    }
                }
            })
            .response
    });
    labelled(
        ui,
        &response,
        &crate::i18n::tf("{setting} of node {id}: {current}", &[("setting", tl(setting.label)), ("id", &node.id.to_string()), ("current", &current)]),
    );
}

/// The scripts whose functions a Call Function can call when it calls another script's: the one
/// it names, else that of the typed component linked in, else (a component of any type linked)
/// every script that declares functions. `None` when it calls this script's own.
fn called_scripts(lists: &Lists<'_>, node: &Node) -> Option<Vec<String>> {
    if let Some(named) = node.values.get("script").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        return Some(vec![named.to_owned()]);
    }
    let link = lists.graph.link_into(node.id, "component")?;
    let from = lists.graph.node(link.from.node)?;
    let ty = bayleaf_engine::script::visual::catalog().def_of(from).and_then(|d| d.output(&link.from.pin)).map(|p| p.ty);
    match ty {
        Some(bayleaf_engine::graph::PinType::ComponentOf(ty)) => Some(ty.script_name().map(str::to_owned).into_iter().collect()),
        _ => Some(lists.search.functions.iter().map(|(name, _)| name.clone()).collect()),
    }
}

/// Call Function on another script's component: picks one of the functions `scripts` let others
/// call (their bases' too). Choosing names the script, then the function, as one undo step; the
/// node's inputs follow the function.
fn other_function_picker(
    ui: &mut egui::Ui,
    search: &SearchChoices,
    node: &Node,
    scripts: &[String],
    setting: &bayleaf_engine::graph::SettingDef,
    field: Rect,
    requests: &mut Requests,
) {
    let current = node.values.get("function").and_then(Value::as_str).unwrap_or_default().to_owned();
    let script = node.values.get("script").and_then(Value::as_str).unwrap_or_default().to_owned();
    let shown = if current.is_empty() { tl("Choose a function").to_owned() } else { format!("{current} · {script}") };
    let response = ui.put(field, |ui: &mut egui::Ui| {
        craft_ui::ComboBox::from_id_salt(("function", node.id))
            .width(field.width())
            .truncate()
            .selected_text(shown)
            .show_ui(ui, |ui| {
                let t = theme::tokens(ui);
                let mut any = false;
                for name in scripts {
                    let callable: Vec<_> = search.functions_of(name).into_iter().filter(|(_, f)| f.invoke).collect();
                    if callable.is_empty() {
                        continue;
                    }
                    any = true;
                    ui.label(egui::RichText::new(name.as_str()).small().color(t.text_muted));
                    for (declared_by, function) in callable {
                        let picked = function.name == current && name.eq_ignore_ascii_case(&script);
                        let label = if declared_by.eq_ignore_ascii_case(name) { function.name.clone() } else { format!("{} · {declared_by}", function.name) };
                        if ui.selectable_label(picked, label).clicked() && !picked {
                            let key = format!("call function {} {} {}", node.id, name, function.name);
                            requests.merge("graph.node.set", json!({ "node": node.id, "name": "script", "value": name }), key.clone());
                            requests.merge("graph.node.set", json!({ "node": node.id, "name": "function", "value": function.name }), key);
                        }
                    }
                }
                if !any {
                    ui.label(egui::RichText::new(tl("The script declares no function others can call")).small());
                }
            })
            .response
    });
    labelled(
        ui,
        &response,
        &crate::i18n::tf("{setting} of node {id}: {current}", &[("setting", tl(setting.label)), ("id", &node.id.to_string()), ("current", &current)]),
    );
}

/// Run Function's function: typed, or chosen from those the scripts on the objects running this
/// tree let a tree call (every project script's when no object runs it yet).
fn tree_function_field(
    ui: &mut egui::Ui,
    search: &SearchChoices,
    node: &Node,
    setting: &bayleaf_engine::graph::SettingDef,
    field: Rect,
    requests: &mut Requests,
) {
    let key = format!("graph set {} {}", node.id, setting.name);
    let mut text = node.values.get(setting.name).and_then(Value::as_str).unwrap_or_default().to_owned();
    let button_width = field.height().max(20.0);
    let text_rect = Rect::from_min_max(field.min, pos2(field.right() - button_width - 2.0, field.bottom()));
    let response = text_field(ui, text_rect, &mut text);
    labelled(ui, &response, &crate::i18n::tf("{setting} of node {id}", &[("setting", tl(setting.label)), ("id", &node.id.to_string())]));
    if response.changed() {
        requests.merge("graph.node.set", json!({ "node": node.id, "name": setting.name, "value": text }), key);
    }
    if response.lost_focus() {
        requests.end_gesture = true;
    }
    let scripts: Vec<String> =
        if search.tree_scripts.is_empty() { search.functions.iter().map(|(name, _)| name.clone()).collect() } else { search.tree_scripts.clone() };
    let button = Rect::from_min_max(pos2(field.right() - button_width, field.top()), field.max);
    let response = ui.put(button, |ui: &mut egui::Ui| {
        ui.menu_button("…", |ui| {
            let t = theme::tokens(ui);
            let mut any = false;
            for name in &scripts {
                let callable: Vec<_> = search.functions_of(name).into_iter().filter(|(_, f)| f.tree).collect();
                if callable.is_empty() {
                    continue;
                }
                any = true;
                ui.label(egui::RichText::new(name.as_str()).small().color(t.text_muted));
                for (_, function) in callable {
                    if ui.selectable_label(function.name == text, &function.name).clicked() {
                        requests.run("graph.node.set", json!({ "node": node.id, "name": setting.name, "value": function.name }));
                        ui.close();
                    }
                }
            }
            if !any {
                ui.label(egui::RichText::new(tl("No script on the tree's objects declares a function a tree can call")).small());
            }
        })
        .response
    });
    labelled(ui, &response, &crate::i18n::tf("Functions of the scripts for node {id}", &[("id", &node.id.to_string())]));
}

/// On Event and Trigger Event pick one of this script's events; the node's pins follow it.
/// A list or map node picks one of the script's variables or properties of its own shape (a list or a
/// map); the node keeps its name and what it holds, as one undo step.
fn collection_picker(ui: &mut egui::Ui, graph: &Graph, node: &Node, setting: &bayleaf_engine::graph::SettingDef, field: Rect, requests: &mut Requests) {
    use bayleaf_engine::graph::Shape;
    let kind = if bayleaf_engine::script::visual::MAP_KINDS.contains(&node.kind.as_str()) { Shape::Map } else { Shape::List };
    let current = node.values.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
    let shown = if current.is_empty() { tl(if kind == Shape::Map { "Choose a map" } else { "Choose a list" }).to_owned() } else { current.clone() };
    let response = ui.put(field, |ui: &mut egui::Ui| {
        craft_ui::ComboBox::from_id_salt(("collection", node.id))
            .width(field.width())
            .truncate()
            .selected_text(shown)
            .show_ui(ui, |ui| {
                let variables = graph.variables.iter().filter(|v| v.shape == kind).map(|v| (v.name.as_str(), v.ty, v.key, "variable"));
                let properties = graph.properties.iter().filter(|p| p.shape == kind).map(|p| (p.name.as_str(), p.ty, p.key, "property"));
                let offered: Vec<_> = variables.chain(properties).collect();
                if offered.is_empty() {
                    ui.label(egui::RichText::new(tl("None yet: make a variable or property a list or map in the panel beside the graph")).small());
                }
                for (name, item, key, what) in offered {
                    // A map says its keys' type too.
                    let holds = if kind == Shape::Map { tl(item.pin(kind, key).label()) } else { tl(item.label()) };
                    let label = crate::i18n::tf("{name} · {type} {what}", &[("name", name), ("type", holds), ("what", tl(what))]);
                    if ui.selectable_label(name == current, label).clicked() && name != current {
                        let key_type = key;
                        let key = format!("collection {} {name}", node.id);
                        requests.merge("graph.node.set", json!({ "node": node.id, "name": "item", "value": [item.code(), key_type.code()] }), key.clone());
                        requests.merge("graph.node.set", json!({ "node": node.id, "name": "name", "value": name }), key);
                    }
                }
            })
            .response
    });
    labelled(
        ui,
        &response,
        &crate::i18n::tf("{setting} of node {id}: {current}", &[("setting", tl(setting.label)), ("id", &node.id.to_string()), ("current", &current)]),
    );
}

fn own_event_picker(ui: &mut egui::Ui, graph: &Graph, node: &Node, setting: &bayleaf_engine::graph::SettingDef, field: Rect, requests: &mut Requests) {
    let current = node.values.get("event").and_then(Value::as_str).unwrap_or_default().to_owned();
    let shown = if current.is_empty() { tl("Choose an event").to_owned() } else { current.clone() };
    let response = ui.put(field, |ui: &mut egui::Ui| {
        craft_ui::ComboBox::from_id_salt(("event", node.id))
            .width(field.width())
            .truncate()
            .selected_text(shown)
            .show_ui(ui, |ui| {
                if graph.events.is_empty() {
                    ui.label(egui::RichText::new(tl("No events yet: Add Event in the panel beside the graph")).small());
                }
                for event in &graph.events {
                    if ui.selectable_label(event.name == current, &event.name).clicked() && event.name != current {
                        let key = format!("event {} {}", node.id, event.name);
                        requests.merge(
                            "graph.node.set",
                            json!({ "node": node.id, "name": "params", "value": bayleaf_engine::graph::param_pins(&event.params) }),
                            key.clone(),
                        );
                        requests.merge("graph.node.set", json!({ "node": node.id, "name": "event", "value": event.name }), key);
                    }
                }
            })
            .response
    });
    labelled(
        ui,
        &response,
        &crate::i18n::tf("{setting} of node {id}: {current}", &[("setting", tl(setting.label)), ("id", &node.id.to_string()), ("current", &current)]),
    );
}

/// A node naming another script's event picks it from that script's list: the script of the Get
/// Component linked into its component input, else every script's events, by script. The node keeps
/// the script, the event and its values' pins, as one undo step.
fn script_event_picker(ui: &mut egui::Ui, lists: &Lists<'_>, node: &Node, setting: &bayleaf_engine::graph::SettingDef, field: Rect, requests: &mut Requests) {
    let current = node.values.get("event").and_then(Value::as_str).unwrap_or_default().to_owned();
    let script = node.values.get("script").and_then(Value::as_str).unwrap_or_default().to_owned();
    let shown = if current.is_empty() { tl("Choose an event").to_owned() } else { format!("{current} · {script}") };
    // The script of the component linked in, when a Get Component names one.
    let linked = lists
        .graph
        .link_into(node.id, "component")
        .and_then(|link| lists.graph.node(link.from.node))
        .filter(|from| matches!(from.kind.as_str(), "getComponent" | "tryGetComponent"))
        .and_then(|from| from.values.get("component").and_then(Value::as_str))
        .map(str::to_owned);
    let response = ui.put(field, |ui: &mut egui::Ui| {
        craft_ui::ComboBox::from_id_salt(("script event", node.id))
            .width(field.width())
            .truncate()
            .selected_text(shown)
            .show_ui(ui, |ui| {
                let t = theme::tokens(ui);
                let scripts: Vec<&(String, Vec<bayleaf_engine::script::DeclaredEvent>)> =
                    lists.search.events.iter().filter(|(name, _)| linked.as_ref().is_none_or(|l| l.eq_ignore_ascii_case(name))).collect();
                if scripts.is_empty() {
                    ui.label(egui::RichText::new(tl("No script of the project declares an event")).small());
                }
                for (name, events) in scripts {
                    ui.label(egui::RichText::new(name.as_str()).small().color(t.text_muted));
                    for event in events {
                        let picked = event.name == current && *name == script;
                        if ui.selectable_label(picked, &event.name).clicked() && !picked {
                            let key = format!("script event {} {} {}", node.id, name, event.name);
                            requests.merge("graph.node.set", json!({ "node": node.id, "name": "params", "value": event.params }), key.clone());
                            requests.merge("graph.node.set", json!({ "node": node.id, "name": "script", "value": name }), key.clone());
                            requests.merge("graph.node.set", json!({ "node": node.id, "name": "event", "value": event.name }), key);
                        }
                    }
                }
            })
            .response
    });
    labelled(
        ui,
        &response,
        &crate::i18n::tf("{setting} of node {id}: {current}", &[("setting", tl(setting.label)), ("id", &node.id.to_string()), ("current", &current)]),
    );
}

/// A Property or Set Property node picks one of the script's properties of its type; New
/// Property… declares one and picks it.
fn property_picker(
    ui: &mut egui::Ui,
    graph: &Graph,
    node: &Node,
    ty: bayleaf_engine::graph::VariableType,
    setting: &bayleaf_engine::graph::SettingDef,
    field: Rect,
    requests: &mut Requests,
) {
    let current = node.values.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
    // Every property that holds one value, of any type: the node takes the type of the one chosen.
    let names: Vec<String> = graph.properties.iter().filter(|p| p.shape.is_single()).map(|p| p.name.clone()).collect();
    let shown = if current.is_empty() { tl("Choose a property").to_owned() } else { current.clone() };
    let response = ui.put(field, |ui: &mut egui::Ui| {
        craft_ui::ComboBox::from_id_salt(("property", node.id))
            .width(field.width())
            .truncate()
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for choice in &names {
                    if ui.selectable_label(*choice == current, choice).clicked() && *choice != current {
                        requests.run("graph.node.set", json!({ "node": node.id, "name": "name", "value": choice }));
                    }
                }
                if !names.is_empty() {
                    ui.separator();
                }
                if ui
                    .button(tl("New Property…"))
                    .on_hover_text(crate::i18n::tf("Declare a new {type} property for this node", &[("type", tl(ty.label()))]))
                    .clicked()
                {
                    let fresh = (1..).map(|n| format!("property{n}")).find(|n| graph.property(n).is_none()).unwrap_or_else(|| "property".to_owned());
                    requests.run("graph.property.add", json!({ "name": fresh, "type": ty }));
                    requests.run("graph.node.set", json!({ "node": node.id, "name": "name", "value": fresh }));
                }
            })
            .response
    });
    labelled(
        ui,
        &response,
        &crate::i18n::tf("{setting} of node {id}: {current}", &[("setting", tl(setting.label)), ("id", &node.id.to_string()), ("current", &current)]),
    );
}

/// The enum an Enum Value names: one of the project's, or one dragged from the Project panel. A new
/// enum starts at its first name.
fn enum_file_picker(ui: &mut egui::Ui, search: &SearchChoices, node: &Node, setting: &bayleaf_engine::graph::SettingDef, field: Rect, requests: &mut Requests) {
    let current = node.values.get("enum").and_then(Value::as_str).unwrap_or_default().to_owned();
    let is_enum = |p: &str| p.to_ascii_lowercase().ends_with(&format!(".{}", bayleaf_engine::scene::enums::EXTENSION));
    // The project's enums, searched in a popup; one dragged from the Project panel chooses it too.
    let choice = crate::asset_picker::Choice {
        current: &current,
        files: &search.enum_files,
        none: None,
        no_files: "No enums in the project: make one with Create > Data > Enum.",
    };
    let (response, chosen) = file_field(ui, ("enum file", node.id), &choice, is_enum, field);
    labelled(
        ui,
        &response,
        &crate::i18n::tf("{setting} of node {id}: {current}", &[("setting", tl(setting.label)), ("id", &node.id.to_string()), ("current", &current)]),
    );
    if let Some(path) = chosen {
        requests.run("graph.node.set", json!({ "node": node.id, "name": "enum", "value": path }));
        requests.run("graph.node.set", json!({ "node": node.id, "name": "value", "value": 0 }));
    }
}

/// The project-file field of a node, in `field`: the file chosen and a search button that opens
/// a popup of the project's files (`crate::asset_picker`); a file dragged from the Project panel
/// chooses it too. Gives the field and the file picked, when it is another.
fn file_field(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    choice: &crate::asset_picker::Choice<'_>,
    accepts: impl Fn(&str) -> bool,
    field: Rect,
) -> (egui::Response, Option<String>) {
    let mut picked = None;
    let response = ui.put(field, |ui: &mut egui::Ui| {
        let (response, chosen) = crate::asset_picker::pick_sized(ui, salt, choice, accepts, field.size());
        picked = chosen;
        response
    });
    (response, picked)
}

/// A node's text input that names a data file of the project when nothing is linked to it: None or
/// one of `files`, the project's data files.
fn file_input(ui: &mut egui::Ui, (node, def): (&Node, &NodeDef), pin: &PinDef, files: &[String], field: Rect, requests: &mut Requests) {
    let current = node.values.get(pin.name).and_then(Value::as_str).unwrap_or_default().to_owned();
    let choice = crate::asset_picker::Choice { current: &current, files, none: Some("None"), no_files: "No data files in the project." };
    let is_data = |path: &str| path.to_ascii_lowercase().ends_with(&format!(".{}", bayleaf_engine::scene::data::DATA_EXTENSION));
    let (response, chosen) = file_field(ui, ("file input", node.id, pin.name), &choice, is_data, field);
    // Named as the node's other inputs are; the field's value is the file chosen.
    labelled(ui, &response, &crate::i18n::tf("{pin} of {node} {id}", &[("pin", tl(pin.label)), ("node", tl(def.label)), ("id", &node.id.to_string())]));
    if let Some(path) = chosen {
        requests.run("graph.node.set", json!({ "node": node.id, "name": pin.name, "value": path }));
    }
}

/// A node's setting that names a file of the project (its description gives the file kinds): None or one of
/// `files`, the project's files of its kind.
fn file_setting(ui: &mut egui::Ui, node: &Node, setting: &bayleaf_engine::graph::SettingDef, files: &[String], field: Rect, requests: &mut Requests) {
    let current = node.values.get(setting.name).and_then(Value::as_str).unwrap_or_default().to_owned();
    let choice = crate::asset_picker::Choice { current: &current, files, none: Some("None"), no_files: "No files of this kind in the project." };
    let (response, chosen) = file_field(ui, ("file setting", node.id, setting.name), &choice, |path| setting.takes_file(path), field);
    // Named as the setting; the field's value is the file chosen.
    labelled(ui, &response, &crate::i18n::tf("{setting} of node {id}", &[("setting", tl(setting.label)), ("id", &node.id.to_string())]));
    if let Some(path) = chosen {
        requests.run("graph.node.set", json!({ "node": node.id, "name": setting.name, "value": path }));
    }
}

/// The name (or, for an enum of flags, the names) an Enum Value gives, kept as the whole number a
/// property choosing it holds. A value no name gives shows as such.
fn enum_name_picker(ui: &mut egui::Ui, search: &SearchChoices, node: &Node, setting: &bayleaf_engine::graph::SettingDef, field: Rect, requests: &mut Requests) {
    use bayleaf_engine::scene::enums::{flag_bit, flags_text};
    let path = node.values.get("enum").and_then(Value::as_str).unwrap_or_default();
    let value = node.values.get("value").and_then(Value::as_f64).unwrap_or(0.0) as i64;
    let list = match search.enums.iter().find(|(p, _)| p == path).map(|(_, read)| read) {
        Some(Ok(list)) => list,
        other => {
            let note = match other {
                Some(Err(problem)) => crate::i18n::tf("Cannot read the enum: {problem}", &[("problem", problem)]),
                _ => tl("Choose an enum first").to_owned(),
            };
            let response = ui.put(field, egui::Label::new(egui::RichText::new(note.clone()).color(theme::tokens(ui).text_muted)).truncate());
            labelled(
                ui,
                &response,
                &crate::i18n::tf("{setting} of node {id}: {current}", &[("setting", tl(setting.label)), ("id", &node.id.to_string()), ("current", &note)]),
            );
            return;
        }
    };
    let held: Vec<usize> = (0..list.values.len()).filter(|&i| flag_bit(i).is_some_and(|bit| value & bit != 0)).collect();
    let not_a_choice = || crate::i18n::tf("{value} (not a choice)", &[("value", &value.to_string())]);
    let shown = if list.flags {
        let known: i64 = (0..list.values.len()).filter_map(flag_bit).sum();
        match (held.is_empty(), value & !known) {
            (_, rest) if rest != 0 => not_a_choice(),
            (true, _) => tl("None").to_owned(),
            (false, _) => flags_text(&list.values, &held),
        }
    } else {
        usize::try_from(value).ok().and_then(|i| list.values.get(i)).cloned().unwrap_or_else(not_a_choice)
    };
    let mut picked = None;
    let response = ui.put(field, |ui: &mut egui::Ui| {
        let combo = craft_ui::ComboBox::from_id_salt(("enum name", node.id)).width(field.width()).truncate().selected_text(shown.clone());
        // Flags stay open while they are ticked.
        let combo = if list.flags { combo.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside) } else { combo };
        combo
            .show_ui(ui, |ui| {
                for (i, name) in list.values.iter().enumerate() {
                    if list.flags {
                        let Some(bit) = flag_bit(i) else { continue };
                        let mut on = value & bit != 0;
                        if ui.checkbox(&mut on, name).changed() {
                            picked = Some(if on { value | bit } else { value & !bit });
                        }
                    } else if ui.selectable_label(i64::try_from(i).is_ok_and(|i| i == value), name).clicked() {
                        picked = i64::try_from(i).ok();
                    }
                }
            })
            .response
    });
    labelled(
        ui,
        &response,
        &crate::i18n::tf("{setting} of node {id}: {current}", &[("setting", tl(setting.label)), ("id", &node.id.to_string()), ("current", &shown)]),
    );
    if let Some(new) = picked.filter(|new| *new != value) {
        requests.run("graph.node.set", json!({ "node": node.id, "name": "value", "value": new }));
    }
}

fn labelled(ui: &egui::Ui, response: &egui::Response, name: &str) {
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(name.to_owned()));
    screen_bounds(ui, response);
}

/// egui reports a widget's bounds to assistive technology in canvas units, before the pan and
/// zoom of the canvas. Report where the widget really is on screen.
pub(crate) fn screen_bounds(ui: &egui::Ui, response: &egui::Response) {
    if let Some(to_global) = ui.ctx().layer_transform_to_global(ui.layer_id()) {
        let rect = to_global * response.rect;
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_bounds(egui::accesskit::Rect { x0: rect.min.x.into(), y0: rect.min.y.into(), x1: rect.max.x.into(), y1: rect.max.y.into() });
        });
    }
}

/// Sends a value edit; drags and typing merge into one undo step until the gesture ends.
fn commit(response: &egui::Response, requests: &mut Requests, edit: impl FnOnce() -> (&'static str, Value), key: String) {
    if response.changed() {
        let (id, params) = edit();
        requests.merge(id, params, key);
    }
    if response.drag_stopped() || response.lost_focus() {
        requests.end_gesture = true;
    }
}

/// Height of the add-node popup's list.
const MENU_HEIGHT: f32 = 320.0;

/// One node of the add-node popup; returns whether it was chosen.
fn node_button(ui: &mut egui::Ui, def: &NodeDef) -> bool {
    ui.add(egui::Button::new(tl(def.label)).min_size(vec2(ui.available_width(), theme::LIST_ROW))).on_hover_text(tl(def.description)).clicked()
}

/// The searchable add-node popup.
fn add_menu(editor: &mut Editor, ctx: &egui::Context, graph: &Graph, catalog: &'static Catalog, view: &mut GraphView) {
    let Some(mut menu) = view.add_menu.take() else { return };
    let mut close = false;
    let mut chosen: Option<&'static NodeDef> = None;
    let mut chosen_typed: Option<bayleaf_engine::script::visual::TypeNode> = None;
    if menu.type_nodes.is_none() {
        let typed = menu.from.as_ref().filter(|f| f.output).and_then(|f| f.ty.component_type());
        menu.type_nodes = Some(
            typed.map_or_else(Vec::new, |ty| bayleaf_engine::component_types::nodes_of(&bayleaf_engine::component_types::project_scripts(&editor.session), ty)),
        );
    }
    // Nodes of modules the project turned off are not offered.
    let session = &editor.session;
    // A kind of a module or plugin that does not run here is not offered.
    let module_off_kind = |kind: &str| {
        bayleaf_engine::modules::node_off_in(session, catalog, kind).is_some() || bayleaf_engine::plugins::nodes::node_off(session, catalog, kind).is_some()
    };
    let module_off = |def: &NodeDef| module_off_kind(def.kind);
    let area = egui::Area::new(egui::Id::unique("graph add node")).order(egui::Order::Foreground).fixed_pos(menu.screen).show(ctx, |ui| {
        let t = theme::tokens(ui);
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_width(240.0);
            let search = ui.add(egui::TextEdit::singleline(&mut menu.search).hint_text(tl("Search nodes")));
            ui.ctx().accesskit_node_builder(search.id, |node| node.set_label("Search nodes"));
            if menu.focus_search {
                search.request_focus();
                menu.focus_search = false;
            }
            let needle = menu.search.to_lowercase();
            let fits = |def: &NodeDef| match &menu.from {
                None => true,
                Some(from) if from.output => def.inputs.iter().any(|p| offered(catalog, from.ty, p.ty)),
                Some(from) => def.outputs.iter().any(|p| offered(catalog, p.ty, from.ty)),
            };
            let unique_taken = |def: &NodeDef| def.unique && graph.nodes.iter().any(|n| n.kind == def.kind);
            let matches: Vec<&'static NodeDef> = catalog
                .nodes
                .iter()
                .filter(|d| fits(d) && !unique_taken(d) && !module_off(d))
                .filter(|d| {
                    needle.is_empty()
                        || tl(d.label).to_lowercase().contains(&needle)
                        || tl(d.category).to_lowercase().contains(&needle)
                        || d.search.iter().any(|word| word.contains(needle.as_str()))
                        || FORMER_LABELS.iter().any(|(kind, old)| *kind == d.kind && old.to_lowercase().contains(&needle))
                })
                .collect();
            // Enter takes the first match (the type's own first). A one-line field gives up focus on
            // Enter in the same frame.
            let typed: Vec<&bayleaf_engine::script::visual::TypeNode> = menu
                .type_nodes
                .iter()
                .flatten()
                .filter(|n| !module_off_kind(n.kind) && (needle.is_empty() || n.label.to_lowercase().contains(&needle)))
                .collect();
            if typed.is_empty()
                && (search.has_focus() || search.lost_focus())
                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                && let Some(first) = matches.first()
            {
                chosen = Some(first);
            } else if (search.has_focus() || search.lost_focus())
                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                && let Some(first) = typed.first()
            {
                chosen_typed = Some((*first).clone());
            }
            // A fixed size, so the popup does not jump or shrink while the search narrows the list.
            egui::ScrollArea::vertical().max_height(MENU_HEIGHT).min_scrolled_height(MENU_HEIGHT).auto_shrink([false, false]).show(ui, |ui| {
                // The type's own nodes first, under its name.
                if let Some(ty) = menu.from.as_ref().and_then(|f| f.ty.component_type())
                    && !typed.is_empty()
                {
                    ui.label(egui::RichText::new(tl(ty.label())).small().color(t.text_muted));
                    for entry in &typed {
                        let button = egui::Button::new(tl(&entry.label)).min_size(vec2(ui.available_width(), theme::LIST_ROW));
                        if ui.add(button).clicked() {
                            chosen_typed = Some((*entry).clone());
                        }
                    }
                }
                let mut categories: Vec<&'static str> = Vec::new();
                for def in &matches {
                    if !categories.contains(&def.category) {
                        categories.push(def.category);
                    }
                }
                // While searching, or when only a few nodes fit a dragged pin, every match shows;
                // otherwise each category opens on a click.
                let flat = !needle.is_empty() || (menu.from.is_some() && matches.len() <= 12);
                for category in categories {
                    let in_category = matches.iter().filter(|d| d.category == category);
                    if flat {
                        ui.label(egui::RichText::new(tl(category)).small().color(t.text_muted));
                        for def in in_category {
                            if node_button(ui, def) {
                                chosen = Some(def);
                            }
                        }
                    } else {
                        egui::CollapsingHeader::new(category).id_salt(("add node category", category)).default_open(false).show(ui, |ui| {
                            for def in in_category {
                                if node_button(ui, def) {
                                    chosen = Some(def);
                                }
                            }
                        });
                    }
                }
                if matches.is_empty() && typed.is_empty() {
                    ui.label(egui::RichText::new(tl("No matching nodes")).color(t.text_muted));
                }
            });
        });
    });
    // The click that opened the menu is not a click outside it.
    let opened_now = std::mem::replace(&mut menu.fresh, false);
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) || (area.response.clicked_elsewhere() && !opened_now) {
        close = true;
    }
    if let Some(entry) = chosen_typed {
        // One of the type's own nodes, made with its values and linked from the pin in one step.
        let key = format!("graph add typed {}", editor.gesture);
        editor.gesture += 1;
        let made = json!({ "kind": entry.kind, "position": [menu.at.x, menu.at.y], "values": entry.values });
        if let Some(created) = editor.dispatch("graph.node.add", &made, Some(&key))
            && let Some(id) = created.get("node").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok())
        {
            view.selected = vec![id];
            view.focus_node = Some(id);
            if let Some(from) = &menu.from {
                editor.dispatch("graph.link.add", &json!({ "from": from.pin, "to": PinRef::new(id, entry.input) }), Some(&key));
            }
        }
        close = true;
    }
    if let Some(def) = chosen {
        if let Some(created) = editor.dispatch("graph.node.add", &json!({ "kind": def.kind, "position": [menu.at.x, menu.at.y] }), None)
            && let Some(id) = created.get("node").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok())
        {
            view.selected = vec![id];
            view.focus_node = Some(id);
            if let Some(from) = &menu.from {
                let target = if from.output {
                    def.inputs.iter().find(|p| offered(catalog, from.ty, p.ty))
                } else {
                    def.outputs.iter().find(|p| offered(catalog, p.ty, from.ty))
                };
                if let Some(pin) = target {
                    let other = PinPick { pin: PinRef::new(id, pin.name), output: !from.output, ty: pin.ty };
                    let mut requests = Requests::default();
                    link_pins(from, &other, &mut requests);
                    for (id, params, _) in requests.commands {
                        editor.dispatch(id, &params, None);
                    }
                }
            }
        }
        close = true;
    }
    if !close {
        view.add_menu = Some(menu);
    }
}

/// Copies the selected nodes and the links between them to the clipboard.
fn copy_nodes(editor: &mut Editor, view: &GraphView) {
    if view.selected.is_empty() {
        editor.status = "Copy: select a node first.".to_owned();
        return;
    }
    if let Some(text) = editor.dispatch("graph.node.copy", &json!({ "nodes": view.selected }), None).and_then(|r| r["text"].as_str().map(str::to_owned)) {
        let count = view.selected.len();
        editor.clipboard = Some(text.clone());
        editor.copy_out = Some(text);
        editor.status = crate::i18n::tn(count as u64, "Copy: the node is on the clipboard", "Copy: {n} nodes are on the clipboard");
    }
}

/// Adds copies of copied nodes and selects them. Returns false when `text` holds no nodes.
fn paste_nodes(editor: &mut Editor, view: &mut GraphView, text: &str) -> bool {
    let is_nodes =
        serde_json::from_str::<Value>(text).ok().is_some_and(|v| v.get("format").and_then(Value::as_str) == Some(bayleaf_engine::graph::FRAGMENT_FORMAT));
    if !is_nodes {
        return false;
    }
    if let Some(result) = editor.dispatch("graph.node.paste", &json!({ "text": text }), None) {
        select_new(editor, view, &result);
    }
    true
}

fn duplicate_nodes(editor: &mut Editor, view: &mut GraphView) {
    if view.selected.is_empty() {
        editor.status = "Duplicate: select a node first.".to_owned();
        return;
    }
    if let Some(result) = editor.dispatch("graph.node.duplicate", &json!({ "nodes": view.selected }), None) {
        select_new(editor, view, &result);
    }
}

/// Selects the nodes a paste or duplicate added, focuses the first, and says what was left out.
fn select_new(editor: &mut Editor, view: &mut GraphView, result: &Value) {
    view.selected = result["nodes"].as_array().into_iter().flatten().filter_map(|v| v.as_u64().and_then(|n| u32::try_from(n).ok())).collect();
    view.focus_node = view.selected.first().copied();
    let skipped: Vec<&str> = result["skipped"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if !skipped.is_empty() {
        editor.status = crate::i18n::tf("{nodes} left out: a graph has only one", &[("nodes", &(skipped.join(", ")).to_string())]);
    }
}

/// The graph editor's share of Ctrl+C, Ctrl+V and Ctrl+D while one of its nodes has focus.
/// `paste` is the clipboard's text; `cut` copies, then removes the nodes as one undo step.
pub(crate) fn clipboard_keys(editor: &mut Editor, copy: bool, cut: bool, paste: Option<String>, duplicate: bool) {
    if editor.session.graph().is_none() {
        return;
    }
    let mut view = std::mem::take(&mut editor.graph_view);
    let selected_before = view.selected.clone();
    if copy || cut {
        copy_nodes(editor, &view);
    }
    if cut {
        let key = format!("graph cut {}", editor.gesture);
        for id in std::mem::take(&mut view.selected) {
            editor.dispatch("graph.node.remove", &json!({ "node": id }), Some(&key));
        }
        editor.gesture += 1;
    }
    if let Some(text) = paste
        && !paste_nodes(editor, &mut view, &text)
    {
        editor.status = "Paste: the clipboard holds no nodes.".to_owned();
    }
    if duplicate {
        duplicate_nodes(editor, &mut view);
    }
    if view.selected != selected_before
        && let Some(graph) = editor.session.graph().map(|g| g.id)
    {
        crate::node_inspector::follow(editor, graph, &view.selected);
    }
    editor.graph_view = view;
}

//! Graph editor commands: open, edit and save material graphs and visual scripts.
//!
//! One graph is open at a time. Edits are undo steps in the same history as scene edits.

use std::path::{Path, PathBuf};

use bayleaf_graph::{Catalog, Graph, Link, PinRef, Problem};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

/// Why graph edits are disabled with no graph open.
pub(crate) const NO_GRAPH: &str = "open or create a graph first";

/// The graph open in the graph editor.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphDoc {
    /// Which open graph it is, for as long as it is open.
    pub id: u64,
    pub graph: Graph,
    /// File the graph was opened from or last saved to.
    pub path: Option<PathBuf>,
    /// True when the graph has changes that are not saved.
    pub dirty: bool,
    /// What its file held when it was opened or last saved ([`crate::disk_changes`]).
    pub disk: Option<bayleaf_core::files::OnDisk>,
}

impl GraphDoc {
    pub fn catalog(&self) -> Option<&'static Catalog> {
        catalog_for_domain(&self.graph.domain)
    }
}

/// Each graph domain's own node kinds, before the modules add theirs.
const CATALOGS: [&Catalog; 4] =
    [&bayleaf_render::material::CATALOG, &bayleaf_script::visual::CATALOG, &bayleaf_animation::states::CATALOG, &bayleaf_behaviour::CATALOG];

/// The node kinds the engine's modules add through the node framework (`docs/plugins.md`), each
/// set with the domain it goes into. Every module's set is registered, on in the project or not
/// and in this build or not, so graphs that use them always open; a project with the module off
/// keeps such nodes, reported, and cannot add more ([`crate::modules::node_off_in`]).
pub fn module_kinds() -> [(&'static Catalog, &'static bayleaf_graph::KindSet); 1] {
    [(&bayleaf_script::visual::CATALOG, &crate::spline_nodes::SET)]
}

/// Registers [`module_kinds`] once, when the engine starts: before any command runs and before
/// any graph is read.
pub fn register_kinds() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        for (base, set) in module_kinds() {
            // A refused set is a mistake in the engine's own kinds, which the tests catch; the rest
            // still register.
            let _ = bayleaf_graph::register(base, *set);
        }
    });
}

/// The node kinds of `domain` (`material`, `script`, `animation` or `behaviour`): its own and
/// those the modules registered.
pub fn catalog_for_domain(domain: &str) -> Option<&'static Catalog> {
    register_kinds();
    CATALOGS.into_iter().find(|c| c.domain == domain).map(bayleaf_graph::registered)
}

/// The domain whose files have `path`'s extension.
pub fn catalog_for_path(path: &Path) -> Option<&'static Catalog> {
    let extension = path.extension()?.to_str()?;
    register_kinds();
    CATALOGS.into_iter().find(|c| c.extension == extension).map(bayleaf_graph::registered)
}

/// Every graph domain's catalog, with the kinds the modules registered.
pub fn catalogs() -> Vec<&'static Catalog> {
    register_kinds();
    CATALOGS.into_iter().map(bayleaf_graph::registered).collect()
}

/// What stops `graph` from compiling, or nothing.
pub fn problems(graph: &Graph) -> Vec<Problem> {
    register_kinds();
    let result = match graph.domain.as_str() {
        "material" => bayleaf_render::material::compile(graph).map(|_| ()),
        "script" => bayleaf_script::visual::compile(graph).map(|_| ()),
        "animation" => bayleaf_animation::states::compile(graph).map(|_| ()),
        "behaviour" => bayleaf_behaviour::compile(graph).map(|_| ()),
        other => Err(vec![Problem::graph(format!("unknown graph domain {other}"))]),
    };
    result.err().unwrap_or_default()
}

/// [`problems`], then each node whose kind belongs to a module the project turned off: the node
/// stays as it was, but does nothing until the module is on again.
pub fn graph_problems(session: &Session, graph: &Graph) -> Vec<Problem> {
    let mut out = problems(graph);
    let Some(catalog) = catalog_for_domain(&graph.domain) else { return out };
    for node in &graph.nodes {
        if let Some(module) = crate::modules::node_off_in(session, catalog, &node.kind) {
            let label = catalog.get(&node.kind).map_or(node.kind.as_str(), |d| d.label);
            out.push(Problem::on(node.id, crate::modules::off_message(label, module)));
        }
        // A plugin's node whose plugin does not run here: kept, reported (its compile says so too).
        if let Some(why) = crate::plugins::nodes::node_off(session, catalog, &node.kind)
            && !out.iter().any(|p| p.node == Some(node.id) && p.message == why)
        {
            out.push(Problem::on(node.id, why));
        }
    }
    out
}

fn has_graph(session: &Session) -> Result<(), crate::Message> {
    if session.graph.is_some() { Ok(()) } else { Err(crate::msg!("open or create a graph first")) }
}

pub(crate) fn spec(id: &'static str, label: &'static str, params: &'static str, mutates: Mutates, run: crate::RunFn) -> CommandSpec {
    let enabled: crate::EnabledFn = if id.starts_with("graph.node.")
        || id.starts_with("graph.nodes.")
        || id.starts_with("graph.link.")
        || id.starts_with("graph.comment.")
        || matches!(id, "graph.save")
    {
        has_graph
    } else {
        always
    };
    CommandSpec { id, label, menu: "", shortcut: "", params, prompt: Prompt::None, mutates, enabled, run }
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        spec(
            "graph.catalog",
            "Graph Node Kinds",
            "{domain: \"material\" | \"script\" | \"animation\" | \"behaviour\"}: every node kind of the domain, the modules' and the project's plugins' registered ones too: {kind, label, category, description, inputs, outputs, settings, version, search?, module?, plugin?, off?}; each setting is {name, label, kind: its type and default ({float}, {color}, {vec3}, {text}, {name}, {choice: [...]}, \"names\", {points}, {stops: [{position, color: [r, g, b, a]}]}), range?: [low, high], unit?, files?: the extensions of the project files it names}; module is the module that added the kind, plugin the plugin (its kind is the plugin's id, a dot and a name), off that module or plugin when it does not run in the project (its nodes are kept and reported, and not added)",
            Mutates::No,
            graph_catalog,
        ),
        spec("graph.new", "New Graph", "{domain: \"material\" | \"script\" | \"animation\" | \"behaviour\"}", Mutates::No, graph_new),
        spec(
            "graph.open",
            "Open Graph",
            "{path} (.bmaterial, .bscript, .banim or .bbehaviour): returns what graph.get does, with {warnings} when values kept for inputs that no longer fit the input's type were dropped to open it (the graph is then unsaved)",
            Mutates::No,
            graph_open,
        ),
        spec(
            "graph.save",
            "Save Graph",
            "{path?, force?}: path is needed for a graph that has no file yet. Saving to its own file is refused when another program changed the file since it was opened or last saved (edit.changedOnDisk); force writes over it",
            Mutates::No,
            graph_save,
        ),
        spec(
            "graph.close",
            "Close Graph",
            "{id?}: closes the graph in use (or the open graph id) with its undo steps; the one opened before it is then in use",
            Mutates::No,
            graph_close,
        ),
        spec(
            "graph.get",
            "Show Graph",
            "none; returns the graph in use: {id, domain, path, dirty, graph, problems, outputTypes}; outputTypes says what each number-or-vector output gives now, by its inputs: [{node, pin, type}]",
            Mutates::No,
            graph_get,
        ),
        spec(
            "graph.list",
            "Open Graphs",
            "none; the open graphs, each in a tab of its own: {graphs: [{id, domain, path, dirty, inUse}]}",
            Mutates::No,
            graph_list,
        ),
        spec("graph.activate", "Use Graph", "{id} or {path}: makes that open graph the one the graph.* commands work on", Mutates::No, graph_activate),
        spec("graph.node.add", "Add Node", "{kind, position: [x, y], values?: {name: value}}", Mutates::Graph, node_add),
        spec("graph.node.remove", "Remove Node", "{node}", Mutates::Graph, node_remove),
        spec("graph.node.move", "Move Node", "{node, position: [x, y]}", Mutates::Graph, node_move),
        spec("graph.node.set", "Set Node Value", "{node, name, value} (null restores the default)", Mutates::Graph, node_set),
        spec(
            "graph.nodes.set",
            "Set Value of Nodes",
            "{nodes: [id], name, value}: sets the setting or input value name of every node listed to value (null restores each one's default), as graph.node.set does each, in one undo step; refused, changing none, when any node lacks it or refuses the value",
            Mutates::Graph,
            nodes_set,
        ),
        spec("graph.node.copy", "Copy Nodes", "{nodes: [id]}: returns {text}, the nodes and the links between them as clipboard text", Mutates::No, node_copy),
        spec(
            "graph.node.paste",
            "Paste Nodes",
            "{text, offset?: [x, y]}: adds copies of copied nodes with new ids; returns {nodes, skipped}",
            Mutates::Graph,
            node_paste,
        ),
        spec(
            "graph.node.duplicate",
            "Duplicate Nodes",
            "{nodes: [id]}: adds copies beside them, linked as the originals are to each other; returns {nodes, skipped}",
            Mutates::Graph,
            node_duplicate,
        ),
        spec("graph.link.add", "Link Pins", "{from: {node, pin}, to: {node, pin}}", Mutates::Graph, link_add),
        spec("graph.link.remove", "Unlink Pin", "{node, pin}: removes every link at that pin", Mutates::Graph, link_remove),
        spec(
            "graph.comment.add",
            "Add Comment",
            "{position: [x, y], size?: [w, h], text?}: a box behind nodes, with a note; returns {comment}",
            Mutates::Graph,
            comment_add,
        ),
        spec("graph.comment.set", "Edit Comment", "{comment, text?, position?, size?}", Mutates::Graph, comment_set),
        spec("graph.comment.remove", "Remove Comment", "{comment}: the nodes in it stay", Mutates::Graph, comment_remove),
        spec(
            "graph.variable.add",
            "Add Variable",
            "{name, type: \"number\" | \"wholeNumber\" | \"vector\" | \"trueFalse\" | \"text\" | \"object\" | \"color\" | \"prefab\" | \"sound\" | \"material\" | \"data\" | \"component\" | a component type's valueType (\"component/Character\", from graph.types), shape?, key?, start?}: declares a variable of a visual script, starting at start (else zero; a component starts as none); a file type (prefab, sound, material, data) holds a path in the project of a file of that kind, or \"\" for none, which nodes read as text; shape \"list\" or \"map\" makes it a list (items in order, by index from 0) or a map (values under keys of type key, else text; not a file type) of that type, starting empty or with start ([...] or {...}); in a behaviour tree it declares a tree value, of one number, whole number, true/false, vector, object, text or file, or a list of them, or a map of them by text",
            Mutates::Graph,
            variable_add,
        ),
        spec(
            "graph.variable.set",
            "Change Variable",
            "{name, rename?, type?, shape?, key?, start?}: a new start value, a new name that the variable's nodes follow, or a new type, shape (\"single\", \"list\", \"map\") or map key type (key); the start stays where it still fits, else it goes to zero, and its nodes follow the new type",
            Mutates::Graph,
            variable_set,
        ),
        spec("graph.variable.remove", "Remove Variable", "{name}: its nodes keep working, starting from zero", Mutates::Graph, variable_remove),
        spec(
            "graph.property.add",
            "Add Property",
            "{name, type, shape?, key?, default?, fromModel?}: declares a property of a visual script (type and shape as for variables), with a default (else zero); the Inspector sets it per object. In a material graph: type \"number\", \"vector\", \"color\" or \"image\" (a .png or .jpg path, \"\" for none), one value; an image's fromModel (\"baseColor\", \"normal\", \"metallicRoughness\" or \"emission\") takes that map of the model the material is drawn on, before its default; each object (mesh.materialValues) and each material variant may set it",
            Mutates::Graph,
            property_add,
        ),
        spec(
            "graph.property.set",
            "Change Property",
            "{name, rename?, type?, shape?, key?, default?, inspector?}: a new default, a new type or shape (as for variables; options that no longer fit go), a new name that its Property and Set Property nodes follow, or how the Inspector shows it ({label?, hint?, group?, range?, slider?, overridable?, readOnly?, choices?, choicesFrom?, showIf?}; choicesFrom names an enum file (.benum) whose names are the choices; {} for a plain row). In a material graph also fromModel (null for none), and of inspector only label, hint, range, slider and overridable",
            Mutates::Graph,
            property_set,
        ),
        spec("graph.property.remove", "Remove Property", "{name}: its nodes stay, reading zero where no object sets it", Mutates::Graph, property_remove),
        spec(
            "graph.function.add",
            "Add Function",
            "{name}: declares a function of a visual script, with no inputs or outputs yet; its Function node begins its actions, Return gives back its outputs and Call Function runs it",
            Mutates::Graph,
            function_add,
        ),
        spec(
            "graph.function.set",
            "Change Function",
            "{name, rename?, inputs?, outputs?}: a new name, or new inputs or outputs ([{name, type}], type as for variables); the function's nodes follow, and links to pins that went away go",
            Mutates::Graph,
            function_set,
        ),
        spec("graph.function.remove", "Remove Function", "{name}: its nodes stay, and say they name no function", Mutates::Graph, function_remove),
        spec(
            "graph.event.add",
            "Add Event",
            "{name}: declares an event of a visual script, bringing no values yet; its On Event nodes run when a script or the interface triggers it on the object, and Trigger Event nodes trigger it",
            Mutates::Graph,
            event_add,
        ),
        spec(
            "graph.event.set",
            "Change Event",
            "{name, rename?, params?}: a new name, or new values ([{name, type}], type as for variables); the event's nodes follow, and links to pins that went away go",
            Mutates::Graph,
            event_set,
        ),
        spec("graph.event.remove", "Remove Event", "{name}: its nodes stay (a Trigger Event may name another script's event)", Mutates::Graph, event_remove),
        spec(
            "graph.menu.set",
            "Set Menu Path",
            "{path}: where Add Component lists the visual script (Light/Flicker); empty for under Scripts",
            Mutates::Graph,
            menu_set,
        ),
        spec(
            "graph.types",
            "List Component Types",
            "{type?}: every component type pins and values may be of (the built-in components, then the project's scripts), or only the one named: its id, code, label, bases, valueType (for variables and functions) and the nodes a component of it goes into, its bases' too ({label, kind, values, input}: graph.node.add with kind and values, then a link into input)",
            Mutates::No,
            types,
        ),
        spec(
            "graph.functions",
            "List Script Functions",
            "{script?, object?}: the functions scripts let others call: the named script's (its bases' too), else those of the scripts on the object (what a behaviour tree's Run Function on it calls), else every project script's. Each {script, name, inputs, outputs, invoke, tree}: invoke when Call Function calls it through a component (graph.node.set script, then function, fills the node's inputs and outputs, which it gives back at once with Called), tree when Run Function does",
            Mutates::No,
            functions,
        ),
        spec(
            "graph.base.set",
            "Set Base Script",
            "{base}: the script the visual script derives from, by name (Mover); empty for none. Its components are then of that script's type too",
            Mutates::Graph,
            base_set,
        ),
    ]
}

/// The open graph, when it has variables: a visual script, or a behaviour tree (its tree values).
fn open_values(session: &mut Session) -> Result<(&mut Graph, &'static Catalog), CommandError> {
    let (graph, catalog) = open(session)?;
    if catalog.domain != bayleaf_script::visual::CATALOG.domain && catalog.domain != bayleaf_behaviour::CATALOG.domain {
        return Err(CommandError::Said(crate::msg!("only visual scripts and behaviour trees have variables")));
    }
    Ok((graph, catalog))
}

/// Whether `catalog` is the behaviour trees'.
fn is_behaviour(catalog: &Catalog) -> bool {
    catalog.domain == bayleaf_behaviour::CATALOG.domain
}

/// A tree value holds one number, whole number, true/false, vector, object, text or file, or a
/// list of them, or a map of them by text.
fn check_tree_value(
    ty: bayleaf_graph::VariableType,
    shape: Option<bayleaf_graph::Shape>,
    key: Option<bayleaf_graph::VariableType>,
) -> Result<(), CommandError> {
    let by_other = shape == Some(bayleaf_graph::Shape::Map) && key.is_some_and(|k| k != bayleaf_graph::VariableType::Text);
    if !bayleaf_behaviour::catalog::VALUE_TYPES.contains(&ty) || shape.is_some_and(|s| !bayleaf_behaviour::catalog::VALUE_SHAPES.contains(&s)) || by_other {
        return Err(CommandError::Said(crate::msg!(
            "a tree value holds one number, whole number, true/false, vector, object, text or file, or a list of them, or a map of them by text"
        )));
    }
    Ok(())
}

/// The behaviour tree node kinds that name a tree value by their `name` setting.
fn tree_value_kinds() -> Vec<&'static str> {
    let catalog = &bayleaf_behaviour::catalog::VALUE_KINDS;
    catalog.iter().chain(&bayleaf_behaviour::catalog::LIST_KINDS).chain(&bayleaf_behaviour::catalog::MAP_KINDS).copied().collect()
}

/// The `item` a behaviour tree node of `kind` naming a value of `ty` and `shape` keeps: a list
/// node always works on a list, a map node on a map (and names another value only by mistake,
/// which the tree says).
fn tree_item(kind: &str, ty: bayleaf_graph::VariableType, shape: bayleaf_graph::Shape) -> Value {
    let shape = if bayleaf_behaviour::catalog::LIST_KINDS.contains(&kind) {
        bayleaf_graph::Shape::List
    } else if bayleaf_behaviour::catalog::MAP_KINDS.contains(&kind) {
        bayleaf_graph::Shape::Map
    } else {
        shape
    };
    bayleaf_behaviour::catalog::shaped_item_value(ty, shape)
}

/// After a tree value `name` changed type or shape: its Tree Value, Set Value and list nodes take
/// the new type.
fn follow_tree_value(graph: &mut Graph, name: &str, ty: bayleaf_graph::VariableType, shape: bayleaf_graph::Shape) -> Result<(), CommandError> {
    let catalog = bayleaf_graph::registered(&bayleaf_behaviour::CATALOG);
    let kinds = tree_value_kinds();
    let named: Vec<(u32, String)> = graph
        .nodes
        .iter()
        .filter(|n| kinds.contains(&n.kind.as_str()) && n.values.get("name").and_then(Value::as_str) == Some(name))
        .map(|n| (n.id, n.kind.clone()))
        .collect();
    for (id, kind) in named {
        graph.set_value(catalog, id, "item", tree_item(&kind, ty, shape)).map_err(failed)?;
        graph.drop_unfit_links(catalog, id);
    }
    Ok(())
}

/// Whether the graph in use is a material graph (whose properties `crate::material_props` keeps).
fn is_material(session: &Session) -> bool {
    session.graph.as_ref().is_some_and(|g| g.graph.domain == bayleaf_render::material::CATALOG.domain)
}

/// The open graph, when it is a visual script: only scripts have properties, functions and events.
fn open_script(session: &mut Session) -> Result<&mut Graph, CommandError> {
    let (graph, catalog) = open(session)?;
    if catalog.domain != bayleaf_script::visual::CATALOG.domain {
        return Err(CommandError::Said(crate::msg!("only visual scripts have variables, functions and a menu path")));
    }
    Ok(graph)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VariableAddParams {
    name: String,
    #[serde(rename = "type")]
    ty: bayleaf_graph::VariableType,
    #[serde(default)]
    shape: Option<bayleaf_graph::Shape>,
    /// A map's keys' type (text when left out).
    #[serde(default)]
    key: Option<bayleaf_graph::VariableType>,
    #[serde(default)]
    start: Option<Value>,
}

fn variable_add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: VariableAddParams = parse(params)?;
    let (graph, catalog) = open_values(session)?;
    if is_behaviour(catalog) {
        check_tree_value(p.ty, p.shape, p.key)?;
    }
    let mut trial = graph.clone();
    trial.add_variable(&p.name, p.ty, None).map_err(failed)?;
    trial.retype_variable(&p.name, p.ty, p.shape.unwrap_or_default(), p.key.unwrap_or(bayleaf_graph::VariableType::Text)).map_err(failed)?;
    if let Some(start) = p.start {
        trial.set_variable(&p.name, None, Some(start), &[]).map_err(failed)?;
    }
    *graph = trial;
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VariableSetParams {
    name: String,
    #[serde(default)]
    rename: Option<String>,
    #[serde(default, rename = "type")]
    ty: Option<bayleaf_graph::VariableType>,
    #[serde(default)]
    shape: Option<bayleaf_graph::Shape>,
    /// A map's keys' type (text when left out).
    #[serde(default)]
    key: Option<bayleaf_graph::VariableType>,
    #[serde(default)]
    start: Option<Value>,
}

/// The node kinds that name a declaration by their `name` setting: its Get and Set nodes (`kinds`),
/// and Get List and Get Map.
fn naming_kinds(kinds: [&'static str; 2]) -> Vec<&'static str> {
    kinds.into_iter().chain(bayleaf_script::visual::COLLECTION_GETTERS).collect()
}

/// After a declaration `name` went from `old` to `new` type and shape: its Get and Set nodes (`kinds`)
/// take the new type, keeping their kind, their places and the links that still fit, and its list
/// and map nodes take what it now holds and the type of a map's keys.
fn follow_retype(
    graph: &mut Graph,
    name: &str,
    old: bayleaf_graph::VariableType,
    new: (bayleaf_graph::VariableType, bayleaf_graph::Shape, bayleaf_graph::VariableType),
    kinds: [&'static str; 2],
) -> Result<(), CommandError> {
    let catalog = bayleaf_script::visual::catalog();
    if old != new.0 {
        let named: Vec<u32> = graph
            .nodes
            .iter()
            .filter(|n| kinds.contains(&n.kind.as_str()) && n.values.get("name").and_then(Value::as_str) == Some(name))
            .map(|n| n.id)
            .collect();
        for id in named {
            graph.set_value(catalog, id, "item", bayleaf_script::visual::item_value(new.0)).map_err(failed)?;
            graph.drop_unfit_links(catalog, id);
        }
    }
    if !new.1.is_single() {
        // The list and map nodes its Get List or Get Map feeds take what it now holds too, so the
        // links between them stay; their links that no longer fit go.
        let code = json!([new.0.code(), new.2.code()]);
        let getters: Vec<u32> = graph
            .nodes
            .iter()
            .filter(|n| bayleaf_script::visual::COLLECTION_GETTERS.contains(&n.kind.as_str()) && n.values.get("name").and_then(Value::as_str) == Some(name))
            .map(|n| n.id)
            .collect();
        let fed: Vec<u32> =
            graph.links.iter().filter(|l| getters.contains(&l.from.node) && matches!(l.to.pin.as_str(), "list" | "map")).map(|l| l.to.node).collect();
        for id in &fed {
            if graph.value(*id, "item") != Some(&code) {
                graph.set_value(catalog, *id, "item", code.clone()).map_err(failed)?;
            }
        }
        graph.follow_item(catalog, name, new.0, new.2, &bayleaf_script::visual::COLLECTION_GETTERS).map_err(failed)?;
        for id in fed {
            graph.drop_unfit_links(catalog, id);
        }
    }
    Ok(())
}

fn variable_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: VariableSetParams = parse(params)?;
    let (graph, catalog) = open_values(session)?;
    let (ty, shape, key) =
        graph.variable(&p.name).map(|v| (v.ty, v.shape, v.key)).ok_or_else(|| CommandError::BadParams(format!("there is no variable {}", p.name)))?;
    let new = (p.ty.unwrap_or(ty), p.shape.unwrap_or(shape), p.key.unwrap_or(key));
    let mut trial = graph.clone();
    if is_behaviour(catalog) {
        check_tree_value(new.0, Some(new.1), Some(new.2))?;
        if new.0 != ty || new.1 != shape || new.2 != key {
            trial.retype_variable(&p.name, new.0, new.1, new.2).map_err(failed)?;
            follow_tree_value(&mut trial, &p.name, new.0, new.1)?;
        }
        trial.set_variable(&p.name, p.rename.as_deref(), p.start, &tree_value_kinds()).map_err(failed)?;
        // The senses and Spawn keep what they find in values they name: those follow a rename too.
        if let Some(new) = p.rename.as_deref() {
            for node in &mut trial.nodes {
                for key in ["keep", "keepObject", "keepPlace"] {
                    if node.values.get(key).and_then(Value::as_str) == Some(p.name.as_str()) {
                        node.values.insert(key.to_owned(), Value::from(new));
                    }
                }
            }
        }
        *graph = trial;
        return Ok(json!({}));
    }
    if new != (ty, shape, key) {
        trial.retype_variable(&p.name, new.0, new.1, new.2).map_err(failed)?;
        follow_retype(&mut trial, &p.name, ty, new, bayleaf_script::visual::VARIABLE_KINDS)?;
    }
    trial.set_variable(&p.name, p.rename.as_deref(), p.start, &naming_kinds(bayleaf_script::visual::VARIABLE_KINDS)).map_err(failed)?;
    *graph = trial;
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VariableNameParams {
    name: String,
}

fn variable_remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: VariableNameParams = parse(params)?;
    open_values(session)?.0.remove_variable(&p.name).map_err(failed)?;
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PropertyAddParams {
    name: String,
    #[serde(rename = "type")]
    ty: bayleaf_graph::VariableType,
    #[serde(default)]
    shape: Option<bayleaf_graph::Shape>,
    /// A map's keys' type (text when left out).
    #[serde(default)]
    key: Option<bayleaf_graph::VariableType>,
    #[serde(default)]
    default: Option<Value>,
}

fn property_add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    if is_material(session) {
        return crate::material_props::property_add(session, params);
    }
    let p: PropertyAddParams = parse(params)?;
    let graph = open_script(session)?;
    let mut trial = graph.clone();
    trial.add_property(&p.name, p.ty, None).map_err(failed)?;
    trial.retype_property(&p.name, p.ty, p.shape.unwrap_or_default(), p.key.unwrap_or(bayleaf_graph::VariableType::Text)).map_err(failed)?;
    if let Some(default) = p.default {
        trial.set_property(&p.name, None, Some(default), &[]).map_err(failed)?;
    }
    *graph = trial;
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PropertySetParams {
    name: String,
    #[serde(default)]
    rename: Option<String>,
    #[serde(default, rename = "type")]
    ty: Option<bayleaf_graph::VariableType>,
    #[serde(default)]
    shape: Option<bayleaf_graph::Shape>,
    /// A map's keys' type (text when left out).
    #[serde(default)]
    key: Option<bayleaf_graph::VariableType>,
    #[serde(default)]
    default: Option<Value>,
    #[serde(default)]
    inspector: Option<bayleaf_graph::PropertyOptions>,
}

fn property_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    if is_material(session) {
        return crate::material_props::property_set(session, params);
    }
    let p: PropertySetParams = parse(params)?;
    let graph = open_script(session)?;
    let property = graph.property(&p.name).ok_or_else(|| CommandError::BadParams(format!("there is no property {}", p.name)))?;
    let (ty, shape, key) = (property.ty, property.shape, property.key);
    let new = (p.ty.unwrap_or(ty), p.shape.unwrap_or(shape), p.key.unwrap_or(key));
    let mut trial = graph.clone();
    if new != (ty, shape, key) {
        trial.retype_property(&p.name, new.0, new.1, new.2).map_err(failed)?;
        follow_retype(&mut trial, &p.name, ty, new, bayleaf_script::visual::PROPERTY_KINDS)?;
        // Options of the old type that no longer fit (a range on text) go; its words stay.
        if bayleaf_script::visual::check_inspector(&trial).is_err()
            && let Some(kept) = trial.property(&p.name).map(|p| bayleaf_graph::PropertyOptions {
                label: p.inspector.label.clone(),
                hint: p.inspector.hint.clone(),
                group: p.inspector.group.clone(),
                read_only: p.inspector.read_only,
                ..Default::default()
            })
        {
            trial.set_property_options(&p.name, kept).map_err(failed)?;
        }
    }
    if let Some(options) = &p.inspector {
        trial.set_property_options(&p.name, options.clone()).map_err(failed)?;
    }
    // Options are checked as the script host checks them, before anything changes.
    bayleaf_script::visual::check_inspector(&trial).map_err(CommandError::BadParams)?;
    trial.set_property(&p.name, p.rename.as_deref(), p.default, &naming_kinds(bayleaf_script::visual::PROPERTY_KINDS)).map_err(failed)?;
    *graph = trial;
    Ok(json!({}))
}

fn property_remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    if is_material(session) {
        return crate::material_props::property_remove(session, params);
    }
    let p: VariableNameParams = parse(params)?;
    open_script(session)?.remove_property(&p.name).map_err(failed)?;
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FunctionAddParams {
    name: String,
}

fn function_add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: FunctionAddParams = parse(params)?;
    open_script(session)?.add_function(&p.name).map_err(failed)?;
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FunctionSetParams {
    name: String,
    #[serde(default)]
    rename: Option<String>,
    #[serde(default)]
    inputs: Option<Vec<bayleaf_graph::Param>>,
    #[serde(default)]
    outputs: Option<Vec<bayleaf_graph::Param>>,
}

fn function_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: FunctionSetParams = parse(params)?;
    let catalog = bayleaf_script::visual::catalog();
    open_script(session)?.set_function(catalog, &p.name, p.rename.as_deref(), p.inputs, p.outputs, &bayleaf_script::visual::FUNCTION_KINDS).map_err(failed)?;
    Ok(json!({}))
}

fn function_remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: FunctionAddParams = parse(params)?;
    open_script(session)?.remove_function(&p.name).map_err(failed)?;
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EventSetParams {
    name: String,
    #[serde(default)]
    rename: Option<String>,
    #[serde(default)]
    params: Option<Vec<bayleaf_graph::Param>>,
}

fn event_add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: FunctionAddParams = parse(params)?;
    open_script(session)?.add_event(&p.name).map_err(failed)?;
    Ok(json!({}))
}

fn event_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: EventSetParams = parse(params)?;
    let catalog = bayleaf_script::visual::catalog();
    open_script(session)?.set_event(catalog, &p.name, p.rename.as_deref(), p.params, &bayleaf_script::visual::EVENT_KINDS).map_err(failed)?;
    Ok(json!({}))
}

fn event_remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: FunctionAddParams = parse(params)?;
    open_script(session)?.remove_event(&p.name).map_err(failed)?;
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MenuParams {
    path: String,
}

fn menu_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: MenuParams = parse(params)?;
    let path = if p.path.trim().is_empty() { String::new() } else { bayleaf_script::menu_path(&p.path).map_err(CommandError::BadParams)? };
    open_script(session)?.menu = path.clone();
    Ok(json!({ "path": path }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BaseParams {
    base: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TypesParams {
    #[serde(default, rename = "type")]
    ty: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FunctionsParams {
    #[serde(default)]
    script: Option<String>,
    #[serde(default)]
    object: Option<bayleaf_core::StableId>,
}

fn functions(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: FunctionsParams = parse(params)?;
    crate::component_types::functions(session, p.script.as_deref(), p.object).map_err(CommandError::Failed)
}

fn types(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: TypesParams = parse(params)?;
    crate::component_types::types(session, p.ty.as_deref()).map_err(CommandError::Failed)
}

fn base_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: BaseParams = parse(params)?;
    let base = p.base.trim().to_owned();
    bayleaf_graph::check_base(&base).map_err(CommandError::BadParams)?;
    open_script(session)?.base = base.clone();
    Ok(json!({ "base": base }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommentAddParams {
    position: [f32; 2],
    #[serde(default)]
    size: Option<[f32; 2]>,
    #[serde(default)]
    text: Option<String>,
}

fn comment_add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: CommentAddParams = parse(params)?;
    let (graph, _) = open(session)?;
    let id = graph.add_comment(p.text.as_deref().unwrap_or("Comment"), p.position, p.size.unwrap_or(bayleaf_graph::COMMENT_SIZE)).map_err(failed)?;
    Ok(json!({ "comment": id }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommentSetParams {
    comment: u32,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    position: Option<[f32; 2]>,
    #[serde(default)]
    size: Option<[f32; 2]>,
}

fn comment_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: CommentSetParams = parse(params)?;
    if p.text.is_none() && p.position.is_none() && p.size.is_none() {
        return Err(CommandError::BadParams("give text, position or size".to_owned()));
    }
    let (graph, _) = open(session)?;
    graph.edit_comment(p.comment, p.text.as_deref(), p.position, p.size).map_err(failed)?;
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommentParams {
    comment: u32,
}

fn comment_remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: CommentParams = parse(params)?;
    let (graph, _) = open(session)?;
    graph.remove_comment(p.comment).map_err(failed)?;
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DomainParams {
    domain: String,
}

fn domain(params: &Value) -> Result<&'static Catalog, CommandError> {
    let p: DomainParams = parse(params)?;
    catalog_for_domain(&p.domain)
        .ok_or_else(|| CommandError::BadParams(format!("unknown domain \"{}\"; use \"material\", \"script\", \"animation\" or \"behaviour\"", p.domain)))
}

fn graph_catalog(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let catalog = domain(params)?;
    let mut out = catalog.to_json();
    // A kind of a module the project turned off says so: it is kept in graphs but not added.
    for node in out["nodes"].as_array_mut().into_iter().flatten() {
        let kind = node["kind"].as_str().unwrap_or_default().to_owned();
        if let Some(module) = crate::modules::node_off_in(session, catalog, &kind) {
            node["off"] = json!(module.id);
        }
    }
    crate::plugins::nodes::describe(session, catalog, &mut out);
    Ok(out)
}

fn graph_new(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let catalog = domain(params)?;
    session.add_graph(GraphDoc { id: 0, graph: Graph::new(catalog), path: None, dirty: false, disk: None });
    graph_get(session, &Value::Null)
}

/// One spelling per file, to tell whether a graph is open already.
fn same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
    let canonical = |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    canonical(a) == canonical(b)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathParams {
    path: PathBuf,
}

fn graph_open(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PathParams = parse(params)?;
    let catalog = catalog_for_path(&p.path).ok_or_else(|| CommandError::BadParams("graph files end in .bmaterial or .bscript".to_owned()))?;
    let path = session.allowed_in_project(&p.path, Access::Read)?;
    // A graph open already is brought forward, with its changes.
    if let Some(id) = session.graphs().iter().find(|g| g.path.as_deref().is_some_and(|open| same_file(open, &path))).map(|g| g.id) {
        session.activate_graph(id)?;
        return graph_get(session, &Value::Null);
    }
    let (graph, dropped, disk) = read_graph(&path, catalog)?;
    // Values that no longer fit their input were dropped to open it: the graph differs from its file.
    let dirty = !dropped.is_empty();
    session.add_graph(GraphDoc { id: 0, graph, path: Some(path), dirty, disk: Some(disk) });
    let mut opened = graph_get(session, &Value::Null)?;
    if dirty {
        opened["warnings"] = json!(dropped);
    }
    Ok(opened)
}

/// The graph file at `path`, the values dropped that no longer fit their input, and what the file
/// held.
pub(crate) fn read_graph(path: &Path, catalog: &'static Catalog) -> Result<(Graph, Vec<String>, bayleaf_core::files::OnDisk), CommandError> {
    let (bytes, disk) =
        bayleaf_core::files::OnDisk::read(path).map_err(|e| CommandError::Said(crate::msg!("cannot read {path}: {e}", path = path.display(), e = e)))?;
    let text = String::from_utf8(bytes).map_err(|e| CommandError::Said(crate::msg!("cannot read {path}: {e}", path = path.display(), e = e)))?;
    if bayleaf_render::material::variant::MaterialVariant::is_variant(&text) {
        return Err(CommandError::Said(crate::msg!(
            "{path} is a material variant: it keeps values over its base, not a graph; material.variant.get and material.variant.set read and change it",
            path = path.display()
        )));
    }
    let (graph, dropped) =
        Graph::from_json_mending(&text, catalog).map_err(|e| CommandError::Said(crate::msg!("{path}: {e}", path = path.display(), e = e)))?;
    Ok((graph, dropped, disk))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveParams {
    #[serde(default)]
    path: Option<PathBuf>,
    /// Writes over the graph's own file when another program changed it since it was opened or
    /// last saved.
    #[serde(default)]
    force: bool,
}

fn graph_save(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SaveParams = parse(params)?;
    let doc = session.graph.as_ref().ok_or_else(|| CommandError::Failed(NO_GRAPH.to_owned()))?;
    let catalog = doc.catalog().ok_or_else(|| CommandError::Said(crate::msg!("unknown graph domain")))?;
    let path = p.path.or_else(|| doc.path.clone()).ok_or_else(|| CommandError::BadParams("this graph has no file yet; give a path".to_owned()))?;
    if path.extension().is_none_or(|e| e != catalog.extension) {
        return Err(CommandError::BadParams(format!("{} files end in .{}", catalog.label, catalog.extension)));
    }
    let path = session.allowed_in_project(&path, Access::Write)?;
    let own = doc.path.as_deref().is_some_and(|own| crate::disk_changes::same_file(own, &path));
    if own
        && !p.force
        && let Some(doc) = session.graph.as_mut()
    {
        crate::disk_changes::refuse_changed(&mut doc.disk, &path)?;
    }
    let doc = session.graph.as_ref().ok_or_else(|| CommandError::Failed(NO_GRAPH.to_owned()))?;
    let text = doc.graph.to_json();
    std::fs::write(&path, &text).map_err(|e| CommandError::Said(crate::msg!("cannot write {path}: {e}", path = path.display(), e = e)))?;
    let disk = bayleaf_core::files::OnDisk::written(&path, text.as_bytes());
    if let Some(doc) = session.graph.as_mut() {
        doc.path = Some(path.clone());
        doc.disk = Some(disk);
        doc.dirty = false;
        let id = doc.id;
        session.mark_saved(crate::Doc::Graph(id));
    }
    Ok(json!({ "path": path }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CloseParams {
    #[serde(default)]
    id: Option<u64>,
}

fn graph_close(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: CloseParams = parse(params)?;
    if let Some(id) = p.id {
        session.activate_graph(id)?;
    }
    if session.graph.is_none() {
        return Err(CommandError::Failed(NO_GRAPH.to_owned()));
    }
    session.close_graph();
    Ok(json!({ "inUse": session.graph.as_ref().map(|g| g.id) }))
}

fn graph_list(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let _: Empty = parse(params)?;
    let in_use = session.graph.as_ref().map(|g| g.id);
    let graphs: Vec<Value> = session
        .graphs()
        .iter()
        .map(|g| json!({ "id": g.id, "domain": g.graph.domain, "path": g.path, "dirty": g.dirty, "inUse": Some(g.id) == in_use }))
        .collect();
    Ok(json!({ "graphs": graphs }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ActivateParams {
    #[serde(default)]
    id: Option<u64>,
    #[serde(default)]
    path: Option<PathBuf>,
}

fn graph_activate(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ActivateParams = parse(params)?;
    let id = match (p.id, p.path) {
        (Some(id), None) => id,
        (None, Some(path)) => session
            .graphs()
            .iter()
            .find(|g| g.path.as_deref().is_some_and(|open| same_file(open, &path)))
            .map(|g| g.id)
            .ok_or_else(|| CommandError::BadParams(format!("{} is not open", path.display())))?,
        _ => return Err(CommandError::BadParams("give the graph's id or its path".to_owned())),
    };
    session.activate_graph(id)?;
    Ok(json!({ "id": id }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

fn graph_get(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let _: Empty = parse(params)?;
    let doc = session.graph.as_ref().ok_or_else(|| CommandError::Failed(NO_GRAPH.to_owned()))?;
    Ok(json!({
        "id": doc.id,
        "domain": doc.graph.domain,
        "path": doc.path,
        "dirty": doc.dirty,
        "graph": doc.graph,
        "problems": graph_problems(session, &doc.graph),
        "outputTypes": output_types(&doc.graph),
    }))
}

/// What each number-or-vector output gives now (a vector, a number or a whole number), as the
/// graph editor shows it.
fn output_types(graph: &Graph) -> Vec<Value> {
    let Some(catalog) = catalog_for_domain(&graph.domain) else { return Vec::new() };
    let mut out = Vec::new();
    for node in &graph.nodes {
        let Some(def) = catalog.def_of(node) else { continue };
        for pin in def.outputs.iter().filter(|p| p.ty == bayleaf_graph::PinType::Any) {
            let ty = graph.output_type(catalog, &bayleaf_graph::PinRef::new(node.id, pin.name));
            out.push(json!({ "node": node.id, "pin": pin.name, "type": ty }));
        }
    }
    out
}

/// The open graph and its catalog, for an edit.
fn open(session: &mut Session) -> Result<(&mut Graph, &'static Catalog), CommandError> {
    let doc = session.graph.as_mut().ok_or_else(|| CommandError::Failed(NO_GRAPH.to_owned()))?;
    let catalog = catalog_for_domain(&doc.graph.domain).ok_or_else(|| CommandError::Said(crate::msg!("unknown graph domain")))?;
    Ok((&mut doc.graph, catalog))
}

fn failed(error: bayleaf_graph::GraphError) -> CommandError {
    CommandError::Failed(error.to_string())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddParams {
    kind: String,
    #[serde(default)]
    position: [f32; 2],
    /// Settings and input values it is made with, by name, as graph.node.set sets them.
    #[serde(default)]
    values: serde_json::Map<String, Value>,
}

fn node_add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: AddParams = parse(params)?;
    if let Some(catalog) = session.graph.as_ref().and_then(|g| catalog_for_domain(&g.graph.domain))
        && let Some(module) = crate::modules::node_off_in(session, catalog, &p.kind)
    {
        return Err(CommandError::Failed(crate::modules::off_message(&format!("The node {}", p.kind), module)));
    }
    if let Some(catalog) = session.graph.as_ref().and_then(|g| catalog_for_domain(&g.graph.domain))
        && let Some(why) = crate::plugins::nodes::node_off(session, catalog, &p.kind)
    {
        return Err(CommandError::Failed(why));
    }
    let (graph, catalog) = open(session)?;
    let mut trial = graph.clone();
    let id = trial.add_node(catalog, &p.kind, p.position).map_err(failed)?;
    for (name, value) in p.values {
        trial.set_value(catalog, id, &name, value).map_err(failed)?;
    }
    follow_name(&mut trial, catalog, id)?;
    *graph = trial;
    Ok(json!({ "node": id }))
}

/// A Variable, Set Variable, Property or Set Property node takes the type the variable or property
/// it names is declared with (its Value pin follows), dropping links that no longer fit.
fn follow_name(graph: &mut Graph, catalog: &bayleaf_graph::Catalog, id: u32) -> Result<(), CommandError> {
    if is_behaviour(catalog) {
        let Some(node) = graph.nodes.iter().find(|n| n.id == id && tree_value_kinds().contains(&n.kind.as_str())) else {
            return Ok(());
        };
        let Some((ty, shape)) = node.values.get("name").and_then(Value::as_str).and_then(|name| graph.variable(name)).map(|v| (v.ty, v.shape)) else {
            return Ok(());
        };
        let item = tree_item(&node.kind, ty, shape);
        if node.values.get("item") != Some(&item) {
            graph.set_value(catalog, id, "item", item).map_err(failed)?;
            graph.drop_unfit_links(catalog, id);
        }
        return Ok(());
    }
    if catalog.domain == bayleaf_render::material::CATALOG.domain {
        return crate::material_props::follow_name(graph, catalog, id);
    }
    if catalog.domain != bayleaf_script::visual::CATALOG.domain {
        return Ok(());
    }
    let Some(node) = graph.nodes.iter().find(|n| n.id == id) else { return Ok(()) };
    let Some(ty) = bayleaf_script::visual::named_type(graph, node) else { return Ok(()) };
    if bayleaf_script::visual::item_type(node) == ty {
        return Ok(());
    }
    graph.set_value(catalog, id, "item", bayleaf_script::visual::item_value(ty)).map_err(failed)?;
    graph.drop_unfit_links(catalog, id);
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeParams {
    node: u32,
}

fn node_remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: NodeParams = parse(params)?;
    let (graph, _) = open(session)?;
    graph.remove_node(p.node).map_err(failed)?;
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveParams {
    node: u32,
    position: [f32; 2],
}

fn node_move(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: MoveParams = parse(params)?;
    let (graph, _) = open(session)?;
    graph.move_node(p.node, p.position).map_err(failed)?;
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetParams {
    node: u32,
    name: String,
    value: Value,
}

fn node_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SetParams = parse(params)?;
    let called = called_after(session, &p)?;
    let (graph, catalog) = open(session)?;
    let mut trial = graph.clone();
    set_one(&mut trial, catalog, p, called)?;
    *graph = trial;
    Ok(json!({}))
}

/// Sets one node's value in `trial`, and what follows from it.
fn set_one(trial: &mut Graph, catalog: &Catalog, p: SetParams, called: Option<crate::component_types::CalledFunction>) -> Result<(), CommandError> {
    trial.set_value(catalog, p.node, &p.name, p.value).map_err(failed)?;
    if p.name == "name" {
        follow_name(trial, catalog, p.node)?;
    }
    // A Call Function naming another script's function takes that function's inputs and gives its
    // outputs, with a component of that script's type.
    if let Some(called) = called {
        trial.set_value(catalog, p.node, "bases", json!(called.bases)).map_err(failed)?;
        trial.set_value(catalog, p.node, "inputs", json!(called.inputs)).map_err(failed)?;
        trial.set_value(catalog, p.node, "outputs", json!(called.outputs)).map_err(failed)?;
        trial.drop_unfit_links(catalog, p.node);
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetManyParams {
    nodes: Vec<u32>,
    name: String,
    value: Value,
}

/// Sets one value on several nodes at once (the Inspector's edit of nodes selected together).
fn nodes_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SetManyParams = parse(params)?;
    if p.nodes.is_empty() {
        return Err(CommandError::BadParams("name at least one node".to_owned()));
    }
    if p.nodes.len() > bayleaf_graph::MAX_NODES {
        return Err(CommandError::BadParams(format!("a graph has at most {} nodes", bayleaf_graph::MAX_NODES)));
    }
    let mut asks = Vec::new();
    for node in p.nodes.iter().copied().filter({
        let mut seen = std::collections::HashSet::new();
        move |n| seen.insert(*n)
    }) {
        let ask = SetParams { node, name: p.name.clone(), value: p.value.clone() };
        let called = called_after(session, &ask)?;
        asks.push((ask, called));
    }
    let (graph, catalog) = open(session)?;
    let mut trial = graph.clone();
    for (ask, called) in asks {
        let node = ask.node;
        set_one(&mut trial, catalog, ask, called).map_err(|e| match e {
            CommandError::Failed(why) => CommandError::Failed(format!("node {node}: {why}")),
            other => other,
        })?;
    }
    *graph = trial;
    Ok(json!({}))
}

/// What a Call Function calls once `p` is set, when it names another script's function and the
/// project can tell: that script's bases and the function's inputs and outputs.
fn called_after(session: &Session, p: &SetParams) -> Result<Option<crate::component_types::CalledFunction>, CommandError> {
    let Some(doc) = session.graph.as_ref() else { return Ok(None) };
    let Some(node) = doc.graph.node(p.node).filter(|n| n.kind == "callFunction") else { return Ok(None) };
    if !matches!(p.name.as_str(), "script" | "function") {
        return Ok(None);
    }
    let text = |key: &str| if p.name == key { p.value.as_str().map(str::to_owned) } else { node.values.get(key).and_then(Value::as_str).map(str::to_owned) };
    let (Some(script), Some(function)) = (text("script"), text("function")) else { return Ok(None) };
    if script.trim().is_empty() || function.trim().is_empty() {
        return Ok(None);
    }
    crate::component_types::called_function(session, &script, &function).map_err(CommandError::Failed)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkParams {
    from: PinRef,
    to: PinRef,
}

fn link_add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: LinkParams = parse(params)?;
    let (graph, catalog) = open(session)?;
    let link = Link { from: p.from, to: p.to };
    // A list or map node takes the type of the list linked into it (one undo step with the link).
    let mut trial = graph.clone();
    if catalog.domain == bayleaf_script::visual::CATALOG.domain
        && let Some((id, item, key)) = bayleaf_script::visual::adopted_item(&trial, &link)
    {
        trial.set_value(catalog, id, "item", json!([item.code(), key.code()])).map_err(failed)?;
        trial.drop_unfit_links(catalog, id);
    }
    trial.connect(catalog, link).map_err(failed)?;
    *graph = trial;
    Ok(json!({}))
}

fn link_remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PinRef = parse(params)?;
    let (graph, _) = open(session)?;
    match graph.disconnect(&p) {
        0 => Err(CommandError::Said(crate::msg!("node {node} pin \"{pin}\" has no links", node = p.node, pin = p.pin))),
        removed => Ok(json!({ "removed": removed })),
    }
}

/// Where pasted and duplicated nodes go, from the originals: down and to the right.
const DUPLICATE_OFFSET: [f32; 2] = [40.0, 40.0];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NodesParams {
    nodes: Vec<u32>,
}

/// The ids in `ids` that are not nodes of `graph`, refused so a typo does not copy nothing quietly.
fn known(graph: &Graph, ids: &[u32]) -> Result<(), CommandError> {
    match ids.iter().find(|id| graph.node(**id).is_none()) {
        Some(id) => Err(CommandError::Said(crate::msg!("there is no node {id}", id = id))),
        None if ids.is_empty() => Err(CommandError::BadParams("name at least one node".to_owned())),
        None => Ok(()),
    }
}

fn node_copy(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: NodesParams = parse(params)?;
    let (graph, _) = open(session)?;
    known(graph, &p.nodes)?;
    let text = serde_json::to_string(&graph.copy(&p.nodes)).map_err(|e| CommandError::Failed(e.to_string()))?;
    Ok(json!({ "text": text }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PasteParams {
    text: String,
    #[serde(default)]
    offset: Option<[f32; 2]>,
}

fn node_paste(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PasteParams = parse(params)?;
    let fragment: bayleaf_graph::Fragment = serde_json::from_str(&p.text).map_err(|e| CommandError::BadParams(format!("the text is not copied nodes: {e}")))?;
    let (graph, catalog) = open(session)?;
    let pasted = graph.paste(catalog, &fragment, p.offset.unwrap_or(DUPLICATE_OFFSET)).map_err(failed)?;
    if pasted.ids.is_empty() {
        return Err(CommandError::Said(crate::msg!("nothing to paste: a graph has only one {skipped}", skipped = pasted.skipped.join(", "))));
    }
    Ok(json!({ "nodes": pasted.ids, "skipped": pasted.skipped }))
}

fn node_duplicate(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: NodesParams = parse(params)?;
    let (graph, catalog) = open(session)?;
    known(graph, &p.nodes)?;
    let fragment = graph.copy(&p.nodes);
    let pasted = graph.paste(catalog, &fragment, DUPLICATE_OFFSET).map_err(failed)?;
    if pasted.ids.is_empty() {
        return Err(CommandError::Said(crate::msg!("nothing to duplicate: a graph has only one {skipped}", skipped = pasted.skipped.join(", "))));
    }
    Ok(json!({ "nodes": pasted.ids, "skipped": pasted.skipped }))
}

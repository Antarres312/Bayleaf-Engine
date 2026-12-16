//! The component types of a project, as visual scripts type their pins: Component, the root;
//! each built-in component scripts read (`bayleaf_script::visual::COMPONENTS`); and each script of
//! the project, Rust or visual, with the script it derives from (its description's `base`). Nodes
//! keep a script's line of bases (`bases`) so a graph checks its links without reading other
//! files; the commands here fill it in from the project.

use std::path::{Path, PathBuf};

use bayleaf_graph::ComponentType;

use crate::Session;

/// Most scripts read for their types.
const MAX_SCRIPTS: usize = 1024;

/// A script of the project as a component type.
#[derive(Clone, Debug)]
pub struct ScriptType {
    /// Its name, as the Inspector shows it and nodes name it (`Spin`).
    pub name: String,
    /// Its file, relative to the project folder (`scripts/spin.bscript`).
    pub module: String,
    /// What it declares, when it can be read (a Rust script not built yet cannot).
    pub description: Option<bayleaf_script::Description>,
}

impl ScriptType {
    /// The script it derives from, by name, if it says.
    pub fn base(&self) -> Option<&str> {
        self.description.as_ref().and_then(|d| d.base.as_deref())
    }
}

/// The name a script's file goes by: the name the Inspector shows for it.
pub fn script_name(module: &str) -> String {
    bayleaf_scene::components::ScriptRef { module: module.to_owned(), properties: Default::default() }.display_name()
}

/// Reads what the script at `path` declares.
pub fn describe(path: &Path) -> Option<bayleaf_script::Description> {
    let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let bytes = bayleaf_script::module_bytes(path).ok()?;
    bayleaf_script::ScriptHost::new().describe_all(&file, &bytes).ok()
}

/// The project's scripts (`.bscript` and `.wasm`), each once by name, in path order.
pub fn project_scripts(session: &Session) -> Vec<ScriptType> {
    let base = session.script_dir();
    let mut files: Vec<(PathBuf, String)> = ["bscript", "wasm"].iter().flat_map(|e| crate::data_cmds::project_files(session, e, MAX_SCRIPTS).0).collect();
    files.sort_by(|a, b| a.1.cmp(&b.1));
    let mut out: Vec<ScriptType> = Vec::new();
    for (path, module) in files.into_iter().take(MAX_SCRIPTS) {
        let name = script_name(&module);
        if out.iter().any(|s| s.name.eq_ignore_ascii_case(&name)) {
            continue;
        }
        let path = if path.is_absolute() { path } else { base.join(&path) };
        out.push(ScriptType { name, module, description: describe(&path) });
    }
    out
}

/// The scripts `name` derives from, nearest first, as `scripts` declare them; it stops at a script
/// that is not there, at one met before (a loop) and at [`bayleaf_graph::MAX_TYPE_DEPTH`].
pub fn bases_of(scripts: &[ScriptType], name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut at = name.to_owned();
    while out.len() + 1 < bayleaf_graph::MAX_TYPE_DEPTH {
        let Some(base) = scripts.iter().find(|s| s.name.eq_ignore_ascii_case(&at)).and_then(ScriptType::base) else { break };
        if base.eq_ignore_ascii_case(name) || out.iter().any(|b| b.eq_ignore_ascii_case(base)) {
            break;
        }
        out.push(base.to_owned());
        at = base.to_owned();
    }
    out
}

/// A script's whole type, its bases as `scripts` declare them.
pub fn script_type(scripts: &[ScriptType], name: &str) -> Option<ComponentType> {
    ComponentType::script(name, &bases_of(scripts, name))
}

/// A script's properties as nodes keep them (`speed`, `count:whole`), when it can be read.
fn fields_of(script: &ScriptType) -> Vec<String> {
    script.description.as_ref().map(|d| crate::graph_drop::component_fields(&d.properties)).unwrap_or_default()
}

/// The nodes a component of type `ty` goes into as its own, then those of each type it derives
/// from (a script's fields as `scripts` declare them).
pub fn nodes_of(scripts: &[ScriptType], ty: ComponentType) -> Vec<bayleaf_script::visual::TypeNode> {
    let line = std::iter::once(ty).chain(ty.bases().iter().filter_map(|id| ComponentType::parse(id)));
    let mut out = Vec::new();
    for (index, each) in line.enumerate() {
        // A base's own type, with its own bases, so its nodes take what derives from it.
        let each = match each.script_name() {
            Some(name) if index > 0 => script_type(scripts, name).unwrap_or(each),
            _ => each,
        };
        let fields = each.script_name().and_then(|name| scripts.iter().find(|s| s.name.eq_ignore_ascii_case(name))).map(fields_of).unwrap_or_default();
        out.extend(bayleaf_script::visual::type_nodes(each, &fields));
    }
    out
}

/// One type as `graph.types` lists it.
fn type_json(scripts: &[ScriptType], ty: ComponentType, module: Option<&str>) -> serde_json::Value {
    let bases: Vec<&str> = ty.bases().iter().map(|id| bayleaf_graph::type_label(id)).collect();
    let mut out = serde_json::json!({
        "id": ty.id(),
        "code": ty.code(),
        "label": ty.label(),
        "bases": bases,
        "valueType": bayleaf_graph::VariableType::Component(Some(ty)).code(),
        "nodes": nodes_of(scripts, ty).iter().map(bayleaf_script::visual::TypeNode::to_json).collect::<Vec<_>>(),
    });
    if let Some(module) = module {
        out["script"] = serde_json::json!(module);
    }
    out
}

/// `graph.types`: every component type values and pins may be of (each built-in component, then
/// each script of the project), or only the one named, with its bases and the nodes it goes into.
pub fn types(session: &Session, named: Option<&str>) -> Result<serde_json::Value, String> {
    let scripts = project_scripts(session);
    let wanted = |label: &str, id: &str| {
        named.is_none_or(|n| bayleaf_script::kind_key(n) == bayleaf_script::kind_key(label) || bayleaf_script::kind_key(n) == bayleaf_script::kind_key(id))
    };
    let mut out: Vec<serde_json::Value> = Vec::new();
    for builtin in bayleaf_script::visual::COMPONENTS.iter().filter(|c| wanted(c.label, c.ty.id())) {
        out.push(type_json(&scripts, builtin.ty, None));
    }
    for script in scripts.iter().filter(|s| wanted(&s.name, &s.name)) {
        if let Some(ty) = script_type(&scripts, &script.name) {
            out.push(type_json(&scripts, ty, Some(&script.module)));
        }
    }
    if let Some(name) = named
        && out.is_empty()
    {
        return Err(format!("{name} is not a component type of this project: a built-in component (Character) or a script"));
    }
    Ok(serde_json::json!({ "types": out }))
}

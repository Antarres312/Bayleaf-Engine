//! The commands that list a project's plugins, add and remove them, turn them on and off, choose
//! how they run and what they may reach, and build them.

use std::path::{Path, PathBuf};

use bayleaf_plugin_api::manifest::{Manifest, Reach, Suggested};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Entry, Mode, build};
use crate::confine::Access;
use crate::project_cmds::{PROJECT_VERSION, ProjectFile, project_file_in};
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session};

/// How plugins chosen to run built in come to run: the editor rebuilds itself with them, asked
/// first, and restarts in that build (`super::rebuild`).
pub const REBUILD_NOTE: &str = "Plugins chosen to run built in run once the editor is rebuilt with them and restarted in that build; the editor asks before it does either (project.plugins.editorStatus, project.plugins.rebuild, project.plugins.restart).";

fn not_playing(session: &Session) -> Result<(), crate::Message> {
    if session.is_playing() {
        Err(crate::msg!("stop play mode first"))
    } else if session.project_dir().is_none() {
        Err(crate::msg!("open a project first; plugins are added to a project"))
    } else {
        Ok(())
    }
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "project.plugins",
            label: "Project Plugins",
            menu: "",
            shortcut: "",
            params: "none; returns {api, safeStart, plugins: [{id, name, version, description, author, path, on, mode (isolated or builtin), suggested, running, failure, needs, asks (what it asks to reach: projectFiles, writeProjectFiles, network, hosts, components), granted, trusted, built (its WebAssembly is built), builtIn (this program has it compiled in), components: [{key, label, menu, description, fields}], systems, commands, nodes: [{kind, domain, label}], importers: [{id, label, extensions, settings}]}], problems, editor: {available, note}, network: {available, note}}: the open project's plugins (docs/plugins.md), whether each runs and why not, and what the scene keeps of plugins that do not run",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::always,
            run: list,
        },
        CommandSpec {
            id: "project.plugin.add",
            label: "Add Plugin",
            menu: "",
            shortcut: "",
            params: "{path, on?: bool, mode?: isolated|builtin, grant?: {projectFiles?, writeProjectFiles?, network?, hosts?, components?}, trust?: bool}: adds the plugin whose folder (with plugin.json and its crate) is path to the project, off unless on is given; the other params are project.plugin.set's",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: not_playing,
            run: add,
        },
        CommandSpec {
            id: "project.plugin.remove",
            label: "Remove Plugin",
            menu: "",
            shortcut: "",
            params: "{id}: takes the plugin off the project's list; what scenes hold of its components is kept as written and reported",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: not_playing,
            run: remove,
        },
        CommandSpec {
            id: "project.plugin.set",
            label: "Change Plugin",
            menu: "",
            shortcut: "",
            params: "{id, on?: bool, mode?: isolated|builtin, grant?: {projectFiles?: bool, writeProjectFiles?: bool, network?: bool, hosts?: [host], components?: [key]}, trust?: bool}: turns the plugin on or off for the project, chooses how it runs in the editor (isolated: WebAssembly in a sandbox; builtin: compiled into the editor, with every right the editor has, which needs trust: true and licences on the list games may ship), and grants what it asks to reach (never more than its manifest asks). network lets its commands and importers make HTTP requests through the engine, only to the hosts listed (api.example.com, api.example.com:8443 or *.example.com; only those its manifest names, when it names any), the same isolated and built in. Returns the plugin as project.plugins lists it",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: not_playing,
            run: set,
        },
        CommandSpec {
            id: "project.plugin.build",
            label: "Build Plugin",
            menu: "",
            shortcut: "",
            params: "{id}: builds the plugin to WebAssembly (needs Rust and its wasm32-unknown-unknown target) into the project's .build/plugins, then loads it again. Takes a while the first time",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: not_playing,
            run: build_one,
        },
        CommandSpec {
            id: "project.plugins.buildEditor",
            label: "Build Editor with Plugins",
            menu: "",
            shortcut: "",
            params: "{folder?, build?: bool}: writes the Cargo workspace of an editor with the project's built-in plugins compiled in, kept per set of plugins (in folder, else ~/.bayleaf/editors/<set>), and with build: true builds it (many minutes the first time). Returns {folder, program, set, plugins, built, note}. project.plugins.rebuild does the same with progress and cancelling, and project.plugins.restart restarts the editor in the build",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: not_playing,
            run: build_editor,
        },
    ]
}

/// The project file, where commands may write it.
fn project_file(session: &Session) -> Result<PathBuf, CommandError> {
    let dir = session.project_dir().ok_or_else(|| CommandError::Said(crate::msg!("open a project first")))?;
    let file = project_file_in(dir).ok_or_else(|| CommandError::Said(crate::msg!("the project file is gone")))?;
    session.allowed(&file, Access::Write)
}

/// Writes the project's list of plugins and reads them again.
fn write_entries(session: &mut Session, change: impl FnOnce(&mut Vec<Entry>) -> Result<(), CommandError>) -> Result<(), CommandError> {
    let path = project_file(session)?;
    let mut project = ProjectFile::read(&path)?;
    change(&mut project.plugins)?;
    project.version = PROJECT_VERSION;
    project.write(&path)?;
    super::load(session);
    Ok(())
}

/// One plugin as `project.plugins` lists it.
fn described(session: &Session, plugin: &super::Loaded) -> Value {
    let project = session.project_dir().map(Path::to_path_buf).unwrap_or_default();
    let manifest = plugin.manifest.as_ref().ok();
    let components: Vec<Value> = manifest
        .map(|m| {
            m.components
                .iter()
                .map(|c| json!({"key": m.key(&c.name), "label": c.label, "menu": c.menu, "description": c.description, "fields": c.fields}))
                .collect()
        })
        .unwrap_or_default();
    json!({
        "id": plugin.entry.id,
        "name": plugin.name(),
        "version": manifest.map(|m| m.version.clone()),
        "description": manifest.map(|m| m.description.clone()),
        "author": manifest.map(|m| m.author.clone()),
        "path": plugin.entry.path,
        "on": plugin.entry.on,
        "mode": plugin.entry.mode,
        "suggested": manifest.map(|m| match m.editor { Suggested::Wasm => "isolated", Suggested::Builtin => "builtin" }),
        "running": plugin.running(),
        "failure": plugin.failure().map(str::to_owned).or_else(|| plugin.manifest.as_ref().err().cloned()),
        "needs": manifest.map(|m| m.needs.clone()).unwrap_or_default(),
        "asks": manifest.map(|m| m.reach.clone()),
        "granted": plugin.entry.granted,
        "trusted": plugin.entry.trusted,
        "built": super::wasm_path(&project, &plugin.entry.id).is_file(),
        "builtIn": super::builtin::find(&plugin.entry.id).is_some(),
        "module": plugin.module,
        "components": components,
        "systems": plugin.parts.systems,
        "commands": plugin.parts.commands.iter().map(|c| json!({"id": c.id, "label": c.label, "params": c.params, "changes": c.changes})).collect::<Vec<_>>(),
        "nodes": manifest.map(|m| m.nodes.iter().map(|n| json!({"kind": n.kind(&m.id), "domain": n.domain, "label": n.label})).collect::<Vec<_>>()).unwrap_or_default(),
        "importers": manifest
            .map(|m| m.importers.iter().map(|i| json!({"id": format!("{}.{}", m.id, i.name), "label": i.label, "extensions": i.extensions, "settings": i.settings})).collect::<Vec<_>>())
            .unwrap_or_default(),
        "licence": session.plugins.licences.get(&plugin.entry.id),
    })
}

fn list(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let _: serde_json::Map<String, Value> = crate::parse(params)?;
    super::follow(session);
    let plugins: Vec<Value> = session.plugins.list().iter().map(|p| described(session, p)).collect();
    Ok(json!({
        "api": bayleaf_plugin_api::API_VERSION,
        "safeStart": super::builtin::safe_start(),
        "plugins": plugins,
        "problems": super::problems(session).iter().map(ToString::to_string).collect::<Vec<_>>(),
        "editor": {"available": true, "note": REBUILD_NOTE},
        "network": match super::net::available() {
            Ok(()) => json!({"available": true, "note": "a plugin granted the network makes HTTP requests from its commands and importers, only to the hosts listed for it"}),
            Err(why) => json!({"available": false, "note": why}),
        },
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Grant {
    #[serde(default)]
    project_files: Option<bool>,
    #[serde(default)]
    write_project_files: Option<bool>,
    #[serde(default)]
    network: Option<bool>,
    #[serde(default)]
    hosts: Option<Vec<String>>,
    #[serde(default)]
    components: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetParams {
    id: String,
    #[serde(default)]
    on: Option<bool>,
    #[serde(default)]
    mode: Option<Mode>,
    #[serde(default)]
    grant: Option<Grant>,
    #[serde(default)]
    trust: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddParams {
    path: String,
    #[serde(default)]
    on: Option<bool>,
    #[serde(default)]
    mode: Option<Mode>,
    #[serde(default)]
    grant: Option<Grant>,
    #[serde(default)]
    trust: Option<bool>,
}

/// How a project file spells the folder `folder`: from the project folder when inside it.
fn spelled(project: &Path, folder: &Path) -> String {
    let canonical = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    match canonical(folder).strip_prefix(canonical(project)) {
        Ok(inside) => inside.to_string_lossy().replace('\\', "/"),
        Err(_) => folder.to_string_lossy().replace('\\', "/"),
    }
}

fn add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: AddParams = crate::parse(params)?;
    let project = session.project_dir().map(Path::to_path_buf).ok_or_else(|| CommandError::Said(crate::msg!("open a project first")))?;
    if p.path.is_empty() || p.path.len() > 4096 || p.path.chars().any(char::is_control) {
        return Err(CommandError::BadParams("path names the plugin's folder".to_owned()));
    }
    let folder = session.allowed(&super::folder(&project, &p.path), Access::Read)?;
    let manifest = super::read_manifest(session, &folder).map_err(|e| CommandError::Failed(format!("{} is not a plugin this engine takes: {e}", p.path)))?;
    if !folder.join("Cargo.toml").is_file() {
        return Err(CommandError::Failed(format!("{} holds no Cargo.toml: a plugin's folder holds its crate beside plugin.json", p.path)));
    }
    if session.plugins.get(&manifest.id).is_some() {
        return Err(CommandError::Failed(format!("the project already has the plugin {}", manifest.id)));
    }
    let entry = Entry { id: manifest.id.clone(), path: spelled(&project, &folder), on: false, mode: Mode::Isolated, granted: Reach::default(), trusted: false };
    write_entries(session, |list| {
        list.push(entry);
        Ok(())
    })?;
    if p.on.is_some() || p.mode.is_some() || p.grant.is_some() || p.trust.is_some() {
        let set_params = SetParams { id: manifest.id.clone(), on: p.on, mode: p.mode, grant: p.grant, trust: p.trust };
        if let Err(error) = change(session, set_params) {
            return Err(CommandError::Failed(format!("the plugin {} was added, off: {error}", manifest.id)));
        }
    }
    let plugin = session.plugins.get(&manifest.id).ok_or_else(|| CommandError::Failed("the plugin was not added".to_owned()))?;
    Ok(described(session, plugin))
}

fn remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct P {
        id: String,
    }
    let p: P = crate::parse(params)?;
    super::follow(session);
    match session.plugins.get(&p.id) {
        None => return Err(CommandError::Failed(format!("the project has no plugin {:?}", p.id))),
        Some(plugin) => shipped_refused(plugin)?,
    }
    write_entries(session, |list| {
        list.retain(|e| e.id != p.id);
        Ok(())
    })?;
    Ok(json!({"removed": p.id, "problems": super::problems(session).iter().map(ToString::to_string).collect::<Vec<_>>()}))
}

fn set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SetParams = crate::parse(params)?;
    let id = p.id.clone();
    change(session, p)?;
    let plugin = session.plugins.get(&id).ok_or_else(|| CommandError::Failed(format!("the project has no plugin {id:?}")))?;
    Ok(described(session, plugin))
}

/// Checks a change of a plugin's entry and writes it.
fn change(session: &mut Session, p: SetParams) -> Result<(), CommandError> {
    super::follow(session);
    let plugin = session.plugins.get(&p.id).ok_or_else(|| CommandError::Failed(format!("the project has no plugin {:?}", p.id)))?;
    shipped_refused(plugin)?;
    let manifest: Manifest = plugin.manifest.clone().map_err(|e| CommandError::Failed(format!("the plugin {} does not read: {e}", p.id)))?;
    let folder = plugin.folder.clone();
    let mut entry = plugin.entry.clone();
    if let Some(on) = p.on {
        entry.on = on;
    }
    if let Some(mode) = p.mode {
        entry.mode = mode;
    }
    if let Some(trust) = p.trust {
        entry.trusted = trust;
    }
    if let Some(grant) = p.grant {
        if let Some(files) = grant.project_files {
            entry.granted.project_files = files;
        }
        if let Some(write) = grant.write_project_files {
            entry.granted.write_project_files = write;
        }
        if let Some(network) = grant.network {
            entry.granted.network = network;
        }
        if let Some(hosts) = grant.hosts {
            bayleaf_plugin_api::net::check_hosts(&hosts).map_err(|e| CommandError::BadParams(format!("the hosts of {}: {e}", p.id)))?;
            let mut hosts: Vec<String> = hosts.iter().map(|h| h.to_ascii_lowercase()).collect();
            hosts.dedup();
            entry.granted.hosts = hosts;
        }
        if let Some(components) = grant.components {
            entry.granted.components = components;
        }
    }
    if !entry.granted.within(&manifest.reach) {
        return Err(CommandError::BadParams(format!(
            "the plugin {} asks to reach only {}; it cannot be granted more",
            p.id,
            serde_json::to_string(&manifest.reach).unwrap_or_default()
        )));
    }
    if entry.on
        && let Some(off) = manifest.needs.iter().find(|m| !crate::modules::is_on(session, m))
    {
        return Err(CommandError::Failed(format!(
            "the plugin {} needs the {} module, which this project has turned off; turn it on first (Project Settings > Modules)",
            p.id,
            crate::modules::names(&[off.as_str()])
        )));
    }
    if entry.mode == Mode::Builtin && entry.on {
        if let Some(why) = super::rebuild::builtin_unavailable(session, &p.id) {
            return Err(CommandError::Failed(format!("the plugin {} cannot run built in here: {why}; it can run isolated", p.id)));
        }
        if !entry.trusted {
            return Err(CommandError::Failed(format!(
                "built in, the plugin {} runs with every right the editor has (your files, the network, other programs): give trust: true to accept that, or run it isolated",
                p.id
            )));
        }
        let licence = build::licences(&session.allowed(&folder, Access::Read)?).map_err(CommandError::Failed)?;
        let passes = licence.passes();
        let refused = licence.refused.join(", ");
        session.plugins.licences.insert(p.id.clone(), licence);
        if !passes {
            return Err(CommandError::Failed(format!(
                "the plugin {} cannot be built in: these licences are not on the list games may ship ({refused}); it can still run isolated",
                p.id
            )));
        }
    }
    write_entries(session, |list| {
        if let Some(listed) = list.iter_mut().find(|e| e.id == entry.id) {
            *listed = entry;
        }
        Ok(())
    })
}

/// Refuses to change a module the engine ships as a plugin as a project's plugin.
fn shipped_refused(plugin: &super::Loaded) -> Result<(), CommandError> {
    match plugin.module.as_deref().and_then(crate::modules::module) {
        Some(module) => Err(CommandError::Failed(format!(
            "{} is the engine's {} module, built in: turn it on or off with the project's modules (project.modules.set, Project Settings > Modules)",
            plugin.entry.id, module.name
        ))),
        None => Ok(()),
    }
}

fn build_one(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct P {
        id: String,
    }
    let p: P = crate::parse(params)?;
    super::follow(session);
    let plugin = session.plugins.get(&p.id).ok_or_else(|| CommandError::Failed(format!("the project has no plugin {:?}", p.id)))?;
    shipped_refused(plugin)?;
    plugin.manifest.as_ref().map_err(|e| CommandError::Failed(format!("the plugin {} does not read: {e}", p.id)))?;
    let project = session.project_dir().map(Path::to_path_buf).ok_or_else(|| CommandError::Said(crate::msg!("open a project first")))?;
    let folder = session.allowed(&plugin.folder, Access::Read)?;
    let out = session.allowed(&super::wasm_path(&project, &p.id), Access::Write)?;
    let target = session.allowed(&super::folder(&project, super::BUILD_FOLDER).join("target"), Access::Write)?;
    if !crate::native_export::cargo_found() {
        return Err(CommandError::Failed("building a plugin needs Rust (cargo), which does not run here".to_owned()));
    }
    build::build_wasm(&folder, &target, &out).map_err(CommandError::Failed)?;
    super::load(session);
    let plugin = session.plugins.get(&p.id).ok_or_else(|| CommandError::Failed("the plugin is gone".to_owned()))?;
    Ok(described(session, plugin))
}

/// The plugins of the project that are on and run built in, as sources to build into a program.
pub(crate) fn builtin_sources(session: &Session, all_on: bool) -> Vec<build::Source> {
    session
        .plugins
        .list()
        .iter()
        .filter(|p| p.entry.on && p.listed() && (all_on || p.entry.mode == Mode::Builtin))
        .filter_map(|p| Some(build::Source { id: p.entry.id.clone(), folder: p.folder.clone(), version: p.manifest.as_ref().ok()?.version.clone() }))
        .collect()
}

fn build_editor(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct P {
        #[serde(default)]
        folder: Option<PathBuf>,
        #[serde(default)]
        build: bool,
    }
    let p: P = crate::parse(params)?;
    super::follow(session);
    let sources = builtin_sources(session, false);
    if sources.is_empty() {
        return Err(CommandError::Failed("no plugin of the project is on and built in: choose built in for one first (project.plugin.set)".to_owned()));
    }
    for source in &sources {
        session.allowed(&source.folder, Access::Read)?;
    }
    let set = build::set_name(&sources);
    let folder = match p.folder {
        Some(folder) => folder,
        None => build::editors_dir().ok_or_else(|| CommandError::Failed("there is no home folder to keep editors in: give folder".to_owned()))?.join(&set),
    };
    let folder = session.allowed(&folder, Access::Write)?;
    let engine = crate::native_export::engine_source().ok_or_else(|| CommandError::Said(crate::msg!("the engine's source is not found")))?;
    let program = build::prepare_editor(&engine, &sources, &folder).map_err(CommandError::Failed)?;
    let built_before = program.is_file();
    if p.build {
        if !crate::native_export::cargo_found() {
            return Err(CommandError::Failed("building the editor needs Rust (cargo), which does not run here".to_owned()));
        }
        build::build_editor(&folder).map_err(CommandError::Failed)?;
    }
    Ok(json!({
        "folder": folder,
        "program": program,
        "set": set,
        "plugins": sources.iter().map(|s| s.id.clone()).collect::<Vec<_>>(),
        "built": program.is_file(),
        "keptFromBefore": built_before && !p.build,
        "note": REBUILD_NOTE,
    }))
}

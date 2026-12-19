//! Third-party plugins (`docs/plugins.md`): crates written against `bayleaf-plugin-api` that add
//! components, systems that run each frame of play, and commands. A project lists the plugins it
//! uses in its file (`plugins`), each with where its folder is, whether it is on, how it runs in the
//! editor, and what the person granted it.
//!
//! - *Isolated*: the plugin's WebAssembly (`project.plugin.build` makes it, in the project's
//!   `.build/plugins`) runs in a sandbox ([`wasm`]) and reloads when it changes.
//! - *Built in*: the plugin is compiled into this program ([`builtin`]); its systems reach the
//!   ECS world directly. An editor with a set of plugins built in is built and kept per set
//!   (`project.plugins.buildEditor`, [`build`]); an exported game always has its plugins built in.
//!
//! Its components are described by their fields in its manifest, so the Inspector, undo and scene
//! files work without its code; a component of a plugin that is off, failed or missing is kept as
//! written and reported, as a module's is. Its commands are commands like the engine's: listed,
//! run and undone the same way, so the command line and agents reach them with nothing more.

pub mod build;
pub mod builtin;
mod cmds;
pub mod editor_parts;
pub mod geometry;
pub mod held;
pub mod importers;
pub(crate) mod net;
pub mod nodes;
pub mod notice;
pub mod rebuild;
pub(crate) mod wasm;
pub mod web;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use bayleaf_core::StableId;
use bayleaf_ecs::{Entity, World};
use bayleaf_plugin_api::manifest::{ComponentDesc, Manifest, Reach};
use bayleaf_plugin_api::{Ctx, Host, guest};
use bayleaf_scene::registry::{ComponentRegistry, intern, is_plugin_key};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{CommandError, CommandSpec, Level, Mutates, Prompt, Session};

pub use cmds::REBUILD_NOTE;
pub(crate) use cmds::builtin_sources;

/// The plugin commands: the project's plugins, their editor parts, and the editor rebuilding
/// itself with them.
pub(crate) fn commands() -> Vec<CommandSpec> {
    let mut all = cmds::commands();
    all.extend(editor_parts::commands());
    all.extend(rebuild::commands());
    all.push(CommandSpec {
        id: "plugin.geometry",
        label: "List Plugin Geometry",
        menu: "",
        shortcut: "",
        params: "{id?}; returns {objects: [{object, name, plugin, component, mesh: {vertices, triangles, min, max, material, color}, collider: {kind: heights|triangles, ...}, problem}]}: the meshes the views draw and the colliders physics uses that plugins made for the scene's objects (or object id's) from their components and files (docs/plugins.md, Geometry), made again first where a component changed; problem says why one was not made",
        prompt: Prompt::None,
        mutates: Mutates::No,
        enabled: crate::always,
        run: geometry::list,
    });
    all
}

/// Where a project's plugins' WebAssembly is built, inside the project folder.
pub const BUILD_FOLDER: &str = ".build/plugins";
/// How often, at most, the plugins' files are looked at for changes, in seconds.
const CHECK_INTERVAL: f64 = 1.0;

/// How a project runs a plugin in the editor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    /// As WebAssembly, in a sandbox.
    #[default]
    Isolated,
    /// Compiled into the editor, with every right the program has.
    Builtin,
}

impl Mode {
    pub fn id(self) -> &'static str {
        match self {
            Mode::Isolated => "isolated",
            Mode::Builtin => "builtin",
        }
    }
}

/// One plugin a project uses, as its file lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entry {
    /// Its id (`example.spinner`), as its manifest says.
    pub id: String,
    /// Its folder (with `plugin.json` and the crate): from the project folder with `/` between
    /// folders, or a full path.
    pub path: String,
    /// Whether the project uses it.
    #[serde(default)]
    pub on: bool,
    /// How it runs in the editor.
    #[serde(default)]
    pub mode: Mode,
    /// What the person granted it of what its manifest asks to reach.
    #[serde(default, skip_serializing_if = "Reach::is_empty")]
    pub granted: Reach,
    /// The person accepted that it runs built in, without limits.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trusted: bool,
}

/// What a plugin's code says it adds, as the engine reads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parts {
    pub systems: Vec<String>,
    pub commands: Vec<CommandPart>,
    /// Its node kinds' names, each with how it compiles (`Compile::to_json`).
    pub nodes: Vec<(String, Value)>,
    pub importers: Vec<String>,
    /// The names of its components it makes geometry for (`Plugin::geometry`).
    pub geometry: Vec<String>,
}

/// One of a plugin's commands.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandPart {
    /// Its id: the plugin's id, a dot, and its name.
    pub id: String,
    pub name: String,
    pub label: String,
    pub params: String,
    pub changes: bool,
}

/// Whether a plugin runs, and how.
pub(crate) enum Run {
    /// The project has it off.
    Off,
    Isolated(Box<wasm::Instance>),
    Builtin(&'static builtin::Builtin),
    /// Why it does not run.
    Failed(String),
}

/// One plugin of the open project.
pub struct Loaded {
    pub entry: Entry,
    /// Its folder.
    pub folder: PathBuf,
    /// Its manifest, or why it does not read.
    pub manifest: Result<Manifest, String>,
    pub(crate) run: Run,
    pub parts: Parts,
    /// For a plugin the engine ships as one of its modules ([`builtin::Shipped`]), that module's
    /// id: the project's `modules` turn it on, not its list of plugins.
    pub module: Option<String>,
}

impl Loaded {
    /// Whether it runs now.
    pub fn running(&self) -> bool {
        matches!(self.run, Run::Isolated(_) | Run::Builtin(_))
    }

    /// Why it does not run, if it is on and does not.
    pub fn failure(&self) -> Option<&str> {
        match &self.run {
            Run::Failed(why) => Some(why),
            _ => None,
        }
    }

    /// Its name, from its manifest, else its id.
    pub fn name(&self) -> &str {
        self.manifest.as_ref().map_or(&self.entry.id, |m| &m.name)
    }

    /// The component it adds with the key `key`.
    pub fn component(&self, key: &str) -> Option<&ComponentDesc> {
        self.manifest.as_ref().ok()?.component(key)
    }

    /// Its components' keys.
    pub fn keys(&self) -> Vec<String> {
        self.manifest.as_ref().map(|m| m.components.iter().map(|c| m.key(&c.name)).collect()).unwrap_or_default()
    }

    /// Whether the project lists it among its plugins (not a module the engine ships as a plugin).
    pub fn listed(&self) -> bool {
        self.module.is_none()
    }

    /// Whether the component `key` would be one of its: under its id, or a key it claims.
    fn owns_key(&self, key: &str) -> bool {
        key.strip_prefix(self.entry.id.as_str()).is_some_and(|rest| rest.starts_with('.'))
            || self.manifest.as_ref().is_ok_and(|m| m.claims.components.iter().any(|c| c == key))
    }

    /// Whether the command id `id` would be one of its: under its id, or a prefix it claims.
    fn owns_command(&self, id: &str) -> bool {
        match &self.manifest {
            Ok(manifest) => manifest.owns_command_id(id),
            Err(_) => id.strip_prefix(self.entry.id.as_str()).is_some_and(|rest| rest.starts_with('.')),
        }
    }

    /// Why it is off, said for people: its module or itself turned off in the project.
    fn off_reason(&self) -> String {
        match self.module.as_deref().and_then(crate::modules::module) {
            Some(module) => format!("which needs the {} module, turned off in this project", module.name),
            None => "which this project has turned off".to_owned(),
        }
    }
}

/// The open project's plugins.
#[derive(Default)]
pub struct Plugins {
    /// The project folder they were read for; `None` before they were read.
    read_for: Option<Option<PathBuf>>,
    pub(crate) loaded: Vec<Loaded>,
    /// When the plugins' files were last looked at, in seconds of the clock.
    checked: Option<bayleaf_core::time::Instant>,
    /// The plugin command a spec stands for while it runs.
    current: Option<String>,
    /// The licence checks made when plugins were turned on, by plugin id.
    pub(crate) licences: std::collections::BTreeMap<String, build::Licence>,
    /// What a plugin's Scene view tool drew with its last event.
    pub(crate) tool_drawing: Option<editor_parts::ToolDrawing>,
    /// The editor building itself with the project's built-in plugins.
    pub(crate) rebuild: rebuild::Rebuild,
    /// The meshes and colliders plugins made for the scene's objects.
    pub(crate) geometry: geometry::Kept,
    /// The files the running command's plugin calls wrote, each by its full path as it was before
    /// (`None`: there was none), for the command's undo step.
    pub(crate) written: Vec<(PathBuf, Option<Vec<u8>>)>,
    /// The files plugins keep until the scene is saved ([`held`]).
    pub(crate) unsaved: held::Shared,
    /// The files the running command's plugin calls kept until saving, as they were before.
    pub(crate) unsaved_before: Vec<held::Before>,
    /// Whether the plugin command about to be called may keep files (it changes the scene).
    may_keep: bool,
}

impl Plugins {
    /// The plugins of the open project.
    pub fn list(&self) -> &[Loaded] {
        &self.loaded
    }

    /// The plugin `id`.
    pub fn get(&self, id: &str) -> Option<&Loaded> {
        self.loaded.iter().find(|p| p.entry.id == id)
    }

    /// The plugin that adds the component `key`: by its id, the key's start, or a key it claims.
    pub fn of_component(&self, key: &str) -> Option<&Loaded> {
        self.loaded.iter().find(|p| p.owns_key(key))
    }

    /// The meshes and colliders the plugins made for the scene's objects.
    pub fn geometry(&self) -> &geometry::Kept {
        &self.geometry
    }
}

/// The folder of a plugin listed with `path` in the project at `project`.
pub fn folder(project: &Path, path: &str) -> PathBuf {
    let given = Path::new(path);
    if given.is_absolute() { given.to_path_buf() } else { path.split('/').filter(|p| !p.is_empty()).fold(project.to_path_buf(), |at, part| at.join(part)) }
}

/// Where the plugin `id`'s WebAssembly is built in the project at `project`.
pub fn wasm_path(project: &Path, id: &str) -> PathBuf {
    folder(project, BUILD_FOLDER).join(format!("{id}.wasm"))
}

/// Checks that what a plugin's code says it is (`Plugin::describe`) matches its manifest.
pub fn matches(manifest: &Manifest, described: &Value) -> Result<(), String> {
    let api = described["api"].as_str().unwrap_or_default();
    if !manifest.takes_api(api) {
        return Err(format!("it was built with bayleaf-plugin-api {api}, but its manifest says it works with {}", manifest.api.join(", ")));
    }
    // Built with a version at most this engine's (in the same series), it uses nothing this engine lacks.
    if !bayleaf_plugin_api::manifest::takes(api, bayleaf_plugin_api::API_VERSION) {
        return Err(format!("it was built with bayleaf-plugin-api {api}; this engine has {}", bayleaf_plugin_api::API_VERSION));
    }
    if described["id"].as_str() != Some(manifest.id.as_str()) {
        return Err(format!("its code says it is {}, its manifest {}", described["id"], manifest.id));
    }
    let names = |value: &Value| -> Vec<String> {
        let mut out: Vec<String> =
            value.as_array().into_iter().flatten().filter_map(|v| v.as_str().or_else(|| v["name"].as_str())).map(str::to_owned).collect();
        out.sort();
        out
    };
    let mut listed: Vec<String> = manifest.components.iter().map(|c| c.name.clone()).collect();
    listed.sort();
    if names(&described["components"]) != listed {
        return Err(format!("its code adds the components {:?}, its manifest describes {:?}", names(&described["components"]), listed));
    }
    for name in names(&described["systems"]) {
        if !bayleaf_scene::registry::is_id_part(&name) {
            return Err(format!("{name:?} is not a name for a system (a lowercase letter, then letters and digits)"));
        }
    }
    for name in names(&described["commands"]) {
        if !manifest.takes_command_name(&name) {
            return Err(format!(
                "{name:?} is not a name for a command (a lowercase letter, then letters and digits; or a prefix the plugin claims, a dot and such a name)"
            ));
        }
    }
    let mut importers: Vec<String> = manifest.importers.iter().map(|i| i.name.clone()).collect();
    importers.sort();
    if names(&described["importers"]) != importers {
        return Err(format!("its code imports with {:?}, its manifest describes the importers {:?}", names(&described["importers"]), importers));
    }
    let geometry = names(&described["geometry"]);
    for (i, name) in geometry.iter().enumerate() {
        if !manifest.components.iter().any(|c| c.name == *name) {
            return Err(format!("its code makes geometry for a component {name:?} its manifest does not describe"));
        }
        if geometry[..i].contains(name) {
            return Err(format!("its code makes geometry for {name:?} twice"));
        }
    }
    nodes::matches(manifest, described)?;
    editor_parts::check_commands(manifest, described)
}

/// The parts the code described as `described` adds.
fn parts(manifest: &Manifest, described: &Value) -> Parts {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    Parts {
        systems: described["systems"].as_array().into_iter().flatten().map(text).collect(),
        commands: described["commands"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| CommandPart {
                id: manifest.command_id(&text(&c["name"])),
                name: text(&c["name"]),
                label: text(&c["label"]),
                params: text(&c["params"]),
                changes: c["changes"].as_bool().unwrap_or(true),
            })
            .collect(),
        nodes: described["nodes"].as_array().into_iter().flatten().map(|n| (text(&n["name"]), n["compile"].clone())).collect(),
        importers: described["importers"].as_array().into_iter().flatten().map(text).collect(),
        geometry: described["geometry"].as_array().into_iter().flatten().map(text).collect(),
    }
}

/// The project's list of plugins, as its file says; empty outside a project.
pub(crate) fn entries(project: Option<&Path>) -> Vec<Entry> {
    project
        .and_then(crate::project_cmds::project_file_in)
        .and_then(|file| crate::project_cmds::ProjectFile::read(&file).ok())
        .map(|p| p.plugins)
        .unwrap_or_default()
}

/// Whether this program makes the HTTP requests of plugins granted the network, and why not.
pub fn network_available() -> Result<(), &'static str> {
    net::available()
}

/// What an isolated plugin of `session`'s project may reach of the files.
fn files(session: &Session, entry: &Entry) -> wasm::Files {
    wasm::Files {
        granted: entry.granted.project_files,
        write: entry.granted.write_project_files,
        project: session.project_dir().map(Path::to_path_buf),
        confinement: session.confinement.clone(),
        source: None,
        // Open only for a call that may wait for an answer (`call`).
        net: net::Net { granted: entry.granted.network, hosts: entry.granted.hosts.clone(), closed: Some(net::CLOSED_IN_FRAMES) },
        kept: None,
        held: session.plugins.unsaved.clone(),
    }
}

/// Reads one plugin: its manifest, and its code as the project asks it to run.
fn load_one(session: &Session, entry: Entry) -> Loaded {
    let project = session.project_dir().map(Path::to_path_buf).unwrap_or_default();
    let folder = folder(&project, &entry.path);
    // A game's player has its plugins built in, not their folders: it reads what was built in.
    let manifest = read_manifest(session, &folder).or_else(|e| match builtin::find(&entry.id) {
        Some(found) if entry.mode == Mode::Builtin => Ok(found.manifest.clone()),
        _ => Err(e),
    });
    let manifest = manifest
        .and_then(|m| if m.id == entry.id { Ok(m) } else { Err(format!("its manifest says it is {}, but the project lists it as {}", m.id, entry.id)) });
    let mut loaded = Loaded { entry, folder, manifest, run: Run::Off, parts: Parts::default(), module: None };
    let manifest = match &loaded.manifest {
        Ok(manifest) => manifest.clone(),
        Err(why) => {
            if loaded.entry.on {
                loaded.run = Run::Failed(why.clone());
            }
            return loaded;
        }
    };
    if !loaded.entry.on {
        return loaded;
    }
    if let Some(off) = manifest.needs.iter().find(|m| !crate::modules::is_on(session, m)) {
        loaded.run = Run::Failed(format!("it needs the {} module, which this project has turned off", crate::modules::names(&[off.as_str()])));
        return loaded;
    }
    loaded.run = match loaded.entry.mode {
        Mode::Builtin if builtin::safe_start() => {
            Run::Failed("the editor started safely, without its built-in plugins; run it isolated or turn it off, then start the editor as usual".to_owned())
        }
        // A project file from elsewhere may ask for built in: it runs so only once trusted here.
        Mode::Builtin if !loaded.entry.trusted => {
            Run::Failed("built in, it runs without limits, and it was not trusted: trust it (Trust and Build In) or run it isolated".to_owned())
        }
        Mode::Builtin => match builtin::find(&manifest.id) {
            Some(found) if found.manifest.version == manifest.version => {
                loaded.parts = parts(&manifest, &found.plugin.describe());
                Run::Builtin(found)
            }
            Some(found) => Run::Failed(format!(
                "this editor has version {} built in, the plugin's folder holds {}: rebuild the editor (Project Settings > Modules > Plugins) or run it isolated",
                found.manifest.version, manifest.version
            )),
            None => Run::Failed(
                "it is not built into this editor: until the editor is rebuilt with it and restarted (Project Settings > Modules > Plugins), it does not run; or run it isolated"
                    .to_owned(),
            ),
        },
        Mode::Isolated => {
            let path = wasm_path(&project, &manifest.id);
            // Through the game's files: a web game's player reads it from the game's pack.
            if !bayleaf_core::files::is_file(&path) {
                Run::Failed("it is not built yet: build it (Build in Project Settings > Modules, or project.plugin.build)".to_owned())
            } else {
                let checked = session
                    .allowed(&path, crate::confine::Access::Read)
                    .map_err(|e| e.to_string())
                    .and_then(|path| wasm::Instance::load(&path, files(session, &loaded.entry)))
                    .and_then(|instance| matches(&manifest, &instance.description).map(|()| instance));
                match checked {
                    Ok(instance) => {
                        loaded.parts = parts(&manifest, &instance.description);
                        Run::Isolated(Box::new(instance))
                    }
                    Err(why) => Run::Failed(format!("its WebAssembly does not load: {why}")),
                }
            }
        }
    };
    loaded
}

/// Reads and checks the manifest in a plugin's folder.
pub(crate) fn read_manifest(session: &Session, folder: &Path) -> Result<Manifest, String> {
    let path = session.allowed(&folder.join("plugin.json"), crate::confine::Access::Read).map_err(|e| e.to_string())?;
    let text = bayleaf_core::files::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let manifest = Manifest::parse(&text)?;
    if !manifest.claims.is_empty() {
        return Err(format!(
            "it claims keys or command ids outside its id ({}), which only a plugin the engine ships as one of its modules may; a project's plugin never may, isolated or built in",
            serde_json::to_string(&manifest.claims).unwrap_or_default()
        ));
    }
    if !manifest.takes_api(bayleaf_plugin_api::API_VERSION) {
        return Err(format!("it is for bayleaf-plugin-api {}; this engine has {}", manifest.api.join(", "), bayleaf_plugin_api::API_VERSION));
    }
    if let Some(unknown) = manifest.needs.iter().find(|m| crate::modules::module(m).is_none()) {
        return Err(format!("it needs a module {unknown:?} this engine does not know"));
    }
    for key in &manifest.reach.components {
        if !is_plugin_key(key) && crate::modules::of_component(key).is_none() && ComponentRegistry::builtin().find(key).is_none() {
            return Err(format!("it asks to reach a component {key:?} this engine does not know"));
        }
    }
    Ok(manifest)
}

/// A plugin the engine ships as its module `module`, built into this program: on when the project
/// has the module on, with what its manifest asks to reach, as the engine's own modules have.
fn load_shipped(session: &Session, found: &'static builtin::Builtin, module: &str) -> Loaded {
    let manifest = found.manifest.clone();
    let entry = Entry {
        id: manifest.id.clone(),
        path: String::new(),
        on: crate::modules::is_on(session, module),
        mode: Mode::Builtin,
        granted: manifest.reach.clone(),
        trusted: true,
    };
    let mut loaded =
        Loaded { entry, folder: PathBuf::new(), manifest: Ok(manifest.clone()), run: Run::Off, parts: Parts::default(), module: Some(module.to_owned()) };
    if !loaded.entry.on {
        return loaded;
    }
    loaded.run = match manifest.needs.iter().find(|m| !crate::modules::is_on(session, m)) {
        Some(off) => Run::Failed(format!("it needs the {} module, which this project has turned off", crate::modules::names(&[off.as_str()]))),
        None => {
            loaded.parts = parts(&manifest, &found.plugin.describe());
            Run::Builtin(found)
        }
    };
    loaded
}

/// Reads the open project's plugins again, as its file says now, with the plugins the engine ships
/// as modules that are built into this program.
pub(crate) fn load(session: &mut Session) {
    let project = session.project_dir().map(Path::to_path_buf);
    let entries = entries(project.as_deref());
    let mut loaded: Vec<Loaded> = entries.into_iter().map(|entry| load_one(session, entry)).collect();
    for found in builtin::registered() {
        // Its claims were checked against what the engine allows it when it was registered.
        let module = found.manifest.claims.module.clone();
        if module.is_empty() {
            continue;
        }
        if loaded.iter().any(|p| p.entry.id == found.manifest.id) {
            continue;
        }
        loaded.push(load_shipped(session, found, &module));
    }
    session.plugins.loaded = loaded;
    session.plugins.read_for = Some(project);
    session.plugins.checked = Some(bayleaf_core::time::Instant::now());
    session.plugins.geometry.clear();
    nodes::register(session);
}

/// Reads the plugins when the project changed since they were read.
pub(crate) fn follow(session: &mut Session) {
    let project = session.project_dir().map(Path::to_path_buf);
    if session.plugins.read_for.as_ref() != Some(&project) {
        load(session);
    }
}

/// Loads again each isolated plugin whose WebAssembly changed (at most once a second), saying so.
pub fn reload_changed(session: &mut Session) {
    follow(session);
    if session.plugins.checked.is_some_and(|at| at.elapsed().as_secs_f64() < CHECK_INTERVAL) {
        return;
    }
    session.plugins.checked = Some(bayleaf_core::time::Instant::now());
    let project = session.project_dir().map(Path::to_path_buf).unwrap_or_default();
    let mut changed = Vec::new();
    for (i, plugin) in session.plugins.loaded.iter().enumerate() {
        if !plugin.entry.on || plugin.entry.mode != Mode::Isolated || !plugin.listed() {
            continue;
        }
        let path = wasm_path(&project, &plugin.entry.id);
        let now = bayleaf_core::files::modified(&path);
        let before = match &plugin.run {
            Run::Isolated(instance) => instance.modified,
            _ => None,
        };
        if now.is_some() && now != before {
            changed.push(i);
        }
    }
    let any = !changed.is_empty();
    for i in changed {
        let entry = session.plugins.loaded[i].entry.clone();
        let reloaded = load_one(session, entry);
        let said = match reloaded.failure() {
            None => crate::msg!("Reloaded the plugin {name}.", name = reloaded.name()),
            Some(why) => crate::msg!("The plugin {name} changed but does not run: {why}", name = reloaded.name(), why = why),
        };
        let level = if reloaded.failure().is_some() { Level::Error } else { Level::Info };
        session.plugins.geometry.forget(&reloaded.entry.id);
        session.plugins.loaded[i] = reloaded;
        session.say(level, said);
    }
    if any {
        nodes::register(session);
    }
}

/// Whether `key` is a plugin's component: a plugin key (`author.plugin.name`) or one a plugin the
/// engine ships claims ([`builtin::Shipped`]).
pub fn is_plugin_component(session: &Session, key: &str) -> bool {
    is_plugin_key(key) || session.plugins.of_component(key).is_some()
}

/// The value the plugin component `key` holds as `value` would be: checked against the plugin's
/// description and filled in. `None` for the engine's own components, which check themselves.
pub(crate) fn checked(session: &Session, key: &str, value: &Value) -> Result<Option<Value>, CommandError> {
    if !is_plugin_component(session, key) {
        return Ok(None);
    }
    let desc = describing(session, key)?;
    desc.check(value).map(Some).map_err(|e| CommandError::BadParams(format!("{key}: {e}")))
}

/// Adds the plugin component `key` to the object `id` with `value` (its defaults when null),
/// checked against its description: as its own type when the plugin is built into this program,
/// else as the values its description gives.
pub(crate) fn add_component(session: &mut Session, id: StableId, key: &str, value: &Value) -> Result<(), CommandError> {
    let desc = describing(session, key)?;
    let empty = json!({});
    let value = desc.check(if value.is_null() { &empty } else { value }).map_err(|e| CommandError::BadParams(format!("{key}: {e}")))?;
    if session.scene.has_component(id, key) {
        return Err(CommandError::Failed(format!("the object already has {key}")));
    }
    if session.scene.registry().find(key).is_some() {
        session.scene.add_component(id, key)?;
        session.scene.set_component(id, key, value)?;
    } else {
        session.scene.add_plugin_component(id, key, value)?;
    }
    Ok(())
}

/// The description of the plugin component `key`, refused when the project's plugin that adds it
/// is missing or off.
pub(crate) fn describing<'s>(session: &'s Session, key: &str) -> Result<&'s ComponentDesc, CommandError> {
    let plugin = session.plugins.of_component(key).ok_or_else(|| CommandError::Failed(format!("no plugin of this project adds the component {key}")))?;
    if let Some(module) = plugin.module.as_deref().and_then(crate::modules::module).filter(|_| !plugin.entry.on) {
        return Err(CommandError::Failed(crate::modules::off_message(&format!("The component {key}"), module)));
    }
    if !plugin.entry.on {
        return Err(CommandError::Said(crate::msg!(
            "The component {key} needs the plugin {plugin}, which this project has turned off; turn it on in Project Settings > Modules",
            key = key,
            plugin = plugin.name()
        )));
    }
    plugin.component(key).ok_or_else(|| CommandError::Failed(format!("the plugin {} adds no component {key}", plugin.name())))
}

/// Why the plugin component `key` cannot be used now, if it cannot: its plugin is missing, off or
/// does not run.
pub fn component_off(session: &Session, key: &str) -> Option<String> {
    if !is_plugin_component(session, key) {
        return None;
    }
    match session.plugins.of_component(key) {
        None => Some(format!("No plugin of this project adds {key}; it is kept as written.")),
        Some(plugin) if !plugin.entry.on && plugin.module.is_some() => Some(format!(
            "It is a component of the plugin {}, {}; kept as written, it does nothing until the module is on again (Project Settings > Modules).",
            plugin.name(),
            plugin.off_reason()
        )),
        Some(plugin) if !plugin.entry.on => Some(format!(
            "It needs the plugin {}, which this project has turned off; kept as written, it does nothing until it is on again (Project Settings > Modules).",
            plugin.name()
        )),
        Some(plugin) => plugin.failure().map(|why| format!("The plugin {} does not run: {why}", plugin.name())),
    }
}

/// A plugin component's label and its fields' choices, for the editor.
pub fn label(session: &Session, key: &str) -> Option<String> {
    session.plugins.of_component(key).and_then(|p| p.component(key)).map(|c| c.label.clone())
}

/// What the open scene keeps of plugins that are missing, off or do not run, one line each.
pub fn problems(session: &Session) -> Vec<crate::Message> {
    let scene = session.scene();
    let mut counts: std::collections::BTreeMap<String, (usize, Vec<String>)> = std::collections::BTreeMap::new();
    for (_, id) in scene.world().query::<StableId>() {
        let mut seen: Vec<String> = Vec::new();
        for (key, _) in scene.component_kinds(*id).into_iter().filter(|(k, _)| is_plugin_component(session, k)) {
            let owner = match session.plugins.of_component(key) {
                Some(plugin) => plugin.entry.id.clone(),
                None => key.rsplit_once('.').map_or(key, |(head, _)| head).to_owned(),
            };
            if component_off(session, key).is_none() || seen.contains(&owner) {
                continue;
            }
            seen.push(owner.clone());
            let entry = counts.entry(owner).or_default();
            entry.0 += 1;
            if !entry.1.iter().any(|k| k == key) {
                entry.1.push(key.to_owned());
            }
        }
    }
    counts
        .into_iter()
        .map(|(owner, (count, keys))| {
            let why = match session.plugins.get(&owner) {
                None => "which this project does not have".to_owned(),
                Some(p) if !p.entry.on => p.off_reason(),
                Some(p) => format!("which does not run ({})", p.failure().unwrap_or_default()),
            };
            crate::msg!(count = count;
                "1 object uses {components} of the plugin {plugin}, {why}: kept as written, it does nothing until the plugin runs (Project Settings > Modules).",
                "{n} objects use {components} of the plugin {plugin}, {why}: kept as written, they do nothing until the plugin runs (Project Settings > Modules).",
                components = keys.join(", "),
                plugin = owner,
                why = why
            )
        })
        .collect()
}

/// What exporting the game finds of its plugins: for a desktop system each on is built into the
/// game's player, which native mode builds; for the web (`web`, what it needs) each runs as in the
/// editor (`web::findings`).
pub fn export_findings(session: &Session, web: Option<&web::WebNeed>, native: bool) -> Vec<(crate::export::Severity, String)> {
    use crate::export::Severity;
    let mut found = Vec::new();
    // Games' players carry the engine's modules compiled in, not those it ships as plugins (yet).
    for plugin in session.plugins.list().iter().filter(|p| p.entry.on && !p.listed()) {
        found.push((
            Severity::Error,
            format!(
                "The project uses the {} module, which this program runs as a plugin built into it; games cannot carry it yet: turn the module off to export.",
                plugin.module.as_deref().and_then(crate::modules::module).map_or(plugin.name(), |m| m.name)
            ),
        ));
    }
    let on: Vec<&Loaded> = session.plugins.list().iter().filter(|p| p.entry.on && p.listed()).collect();
    if on.is_empty() {
        return found;
    }
    let names: Vec<&str> = on.iter().map(|p| p.name()).collect();
    if let Some(need) = web {
        found.extend(web::findings(session, need));
    } else if !native {
        found.push((
            Severity::Error,
            format!(
                "The project uses the plugins {}, which are built into the game's own player: export in native mode (it needs the engine's source and Rust).",
                names.join(", ")
            ),
        ));
    } else {
        found.push((Severity::Note, format!("The plugins {} are built into the game's player; NOTICE.txt beside it lists their licences.", names.join(", "))));
    }
    for plugin in on.iter().filter(|p| p.entry.granted.network) {
        found.push((
            Severity::Note,
            format!(
                "The plugin {} is granted the network, which it reaches from its commands and importers in the editor; in the game its systems do not reach it (a frame would wait for it).",
                plugin.name()
            ),
        ));
    }
    for plugin in on {
        // A web game takes an isolated plugin's WebAssembly, not its crate.
        let crate_needed = web.is_none() || plugin.entry.mode == Mode::Builtin;
        if let Err(why) = &plugin.manifest {
            found.push((Severity::Error, format!("The plugin {} does not read: {why}", plugin.entry.id)));
        } else if crate_needed && !plugin.folder.join("Cargo.toml").is_file() {
            found.push((Severity::Error, format!("The plugin {}'s crate is not in {}.", plugin.name(), plugin.folder.display())));
        }
    }
    found
}

/// What a plugin built in reaches beyond its components: what the person granted, through the
/// engine's own component types and the project's files.
struct NativeHost<'a> {
    granted: &'a Reach,
    registry: &'a ComponentRegistry,
    files: &'a wasm::Files,
}

impl Host for NativeHost<'_> {
    fn read_file(&mut self, path: &str) -> Result<Vec<u8>, String> {
        self.files.read(path)
    }

    fn write_file(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.files.write(path, bytes)
    }

    fn keep_file(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.files.keep(path, bytes)
    }

    fn fetch(&mut self, request: &bayleaf_plugin_api::net::Request) -> Result<bayleaf_plugin_api::net::Response, String> {
        self.files.net.fetch(request)
    }

    fn other(&self, world: &World, entity: Entity, key: &str) -> Option<Value> {
        if !self.granted.components.iter().any(|k| k == key) {
            return None;
        }
        self.registry.find(key)?.read(world, entity)
    }

    fn set_other(&mut self, world: &mut World, entity: Entity, key: &str, value: Value) -> Result<(), String> {
        if !self.granted.components.iter().any(|k| k == key) {
            return Err(format!("the plugin was not granted the {key} component"));
        }
        self.registry.find(key).ok_or_else(|| format!("no component {key}"))?.write(world, entity, value)
    }
}

/// The objects of the scene a call of `plugin` sends: each with its transform, the plugin's
/// components and the other components it was granted; only those with one of the plugin's
/// components when `all` is false (a system), every object for a command.
fn sent(session: &Session, plugin: &Loaded, all: bool) -> Vec<Value> {
    let keys = plugin.keys();
    let mut ids: Vec<StableId> = session.scene().world().query::<StableId>().map(|(_, id)| *id).collect();
    ids.sort_unstable();
    ids.into_iter().filter_map(|id| sent_one(session, plugin, &keys, id, all)).collect()
}

/// Object `id` as a call of `plugin` sends it (see [`sent`]), whatever it has.
fn object_value(session: &Session, plugin: &Loaded, id: StableId) -> Option<Value> {
    sent_one(session, plugin, &plugin.keys(), id, true)
}

fn sent_one(session: &Session, plugin: &Loaded, keys: &[String], id: StableId, all: bool) -> Option<Value> {
    let scene = session.scene();
    let mut components = serde_json::Map::new();
    for key in keys.iter().chain(&plugin.entry.granted.components) {
        if let Ok(value) = scene.component(id, key) {
            // Its own as its description fills them in: a field (or a record's field) saved before
            // it was added goes with its default, so reading it is no change.
            let value = plugin.component(key).and_then(|d| d.check(&value).ok()).unwrap_or(value);
            components.insert(key.clone(), value);
        }
    }
    if !all && !keys.iter().any(|k| components.contains_key(k)) {
        return None;
    }
    if let Ok(transform) = scene.component(id, guest::TRANSFORM) {
        components.insert(guest::TRANSFORM.to_owned(), transform);
    }
    Some(json!({"id": id.to_hex(), "components": components}))
}

/// A new id from which the objects a call makes take theirs.
fn fresh_id() -> Result<StableId, String> {
    StableId::random().map_err(|e| e.to_string())
}

/// Applies what a call of the plugin at `index` changed to the scene, through its edits (so they
/// are recorded for undo outside play). Refuses a change to something the plugin may not reach or
/// a value that does not fit.
fn apply(session: &mut Session, index: usize, changes: &[Value]) -> Result<(), String> {
    for change in changes {
        let id = change["id"].as_str().and_then(|h| StableId::parse_hex(h).ok()).ok_or("a change names no object")?;
        let key = change["component"].as_str().ok_or("a change names no component")?;
        let value = &change["value"];
        let plugin = &session.plugins.loaded[index];
        let own = plugin.component(key).cloned();
        let granted = plugin.entry.granted.components.iter().any(|k| k == key);
        if key == guest::TRANSFORM {
            let transform: bayleaf_scene::components::Transform =
                serde_json::from_value(value.clone()).map_err(|e| format!("a transform it gave does not read: {e}"))?;
            session.scene.set(id, transform).map_err(|e| e.to_string())?;
        } else if let Some(desc) = own {
            if value.is_null() {
                session.scene.remove_component(id, key).map_err(|e| e.to_string())?;
            } else {
                let value = desc.check(value).map_err(|e| format!("{key}: {e}"))?;
                if session.scene.has_component(id, key) {
                    session.scene.set_component(id, key, value).map_err(|e| e.to_string())?;
                } else if session.scene.registry().find(key).is_some() {
                    session.scene.add_component(id, key).map_err(|e| e.to_string())?;
                    session.scene.set_component(id, key, value).map_err(|e| e.to_string())?;
                } else {
                    session.scene.add_plugin_component(id, key, value).map_err(|e| e.to_string())?;
                }
            }
        } else if granted && !value.is_null() && session.scene.has_component(id, key) {
            session.scene.set_component(id, key, value.clone()).map_err(|e| e.to_string())?;
        } else {
            return Err(format!("it changed {key}, which it may not reach"));
        }
    }
    Ok(())
}

/// Applies all a call of the plugin at `index` answered: what it changed, the objects it made and
/// took away, and whose geometry it asked to be made again.
fn apply_answer(session: &mut Session, index: usize, answer: &Value) -> Result<(), String> {
    let list = |key: &str| answer[key].as_array().map_or(&[][..], Vec::as_slice);
    apply(session, index, list("changes"))?;
    make_objects(session, index, list("made"))?;
    remove_objects(session, index, list("removed"))?;
    let rebuild: Vec<StableId> = list("rebuild").iter().filter_map(|v| v.as_str().and_then(|h| StableId::parse_hex(h).ok())).collect();
    if !rebuild.is_empty() {
        let id = session.plugins.loaded[index].entry.id.clone();
        session.plugins.geometry.stale(&id, &rebuild);
    }
    Ok(())
}

/// Longest name of an object a plugin makes.
const MAX_MADE_NAME: usize = 200;

/// Adds the objects a call of the plugin at `index` made to the scene, through its edits: each with
/// the id the engine gave the call, under a parent the scene has (or one made before it), with the
/// plugin's own components checked against their descriptions and others' only when granted.
fn make_objects(session: &mut Session, index: usize, made: &[Value]) -> Result<(), String> {
    if made.len() > bayleaf_plugin_api::MAX_MADE {
        return Err(format!("it made {} objects; a call makes at most {}", made.len(), bayleaf_plugin_api::MAX_MADE));
    }
    for value in made {
        let id = value["id"].as_str().and_then(|h| StableId::parse_hex(h).ok()).ok_or("an object it made has no id")?;
        let mut plain = value.clone();
        if let Value::Object(map) = &mut plain {
            map.remove("id");
        }
        let new: bayleaf_plugin_api::NewObject = serde_json::from_value(plain).map_err(|e| format!("an object it made does not read: {e}"))?;
        if session.scene.contains(id) {
            return Err(format!("it made an object with the id {id}, which the scene has already"));
        }
        if let Some(parent) = new.parent.filter(|p| !session.scene.contains(*p)) {
            return Err(format!("it made an object under {parent}, which the scene does not have"));
        }
        if new.name.chars().count() > MAX_MADE_NAME || new.name.chars().any(char::is_control) {
            return Err(format!("an object it made has a name of more than {MAX_MADE_NAME} characters or with control characters"));
        }
        if !new.transform.is_finite() {
            return Err("an object it made has a transform that is not finite".to_owned());
        }
        let plugin = &session.plugins.loaded[index];
        let own: Vec<(String, Value)> = new
            .components
            .iter()
            .map(|(name, value)| {
                let key = plugin.manifest.as_ref().map_or_else(|_| format!("{}.{name}", plugin.entry.id), |m| m.key(name));
                let desc = plugin.component(&key).ok_or_else(|| format!("it made an object with a component {name:?} it does not add"))?;
                desc.check(value).map(|v| (key.clone(), v)).map_err(|e| format!("{key}: {e}"))
            })
            .collect::<Result<_, String>>()?;
        if let Some(key) = new.others.keys().find(|k| !plugin.entry.granted.components.contains(*k)) {
            return Err(format!("it made an object with {key}, which it was not granted"));
        }
        let name = if new.name.trim().is_empty() { "Object" } else { new.name.as_str() };
        session.scene.create_object_as(id, new.parent, name).map_err(|e| e.to_string())?;
        session.scene.set(id, new.transform.clone()).map_err(|e| e.to_string())?;
        for (key, value) in own {
            if session.scene.registry().find(&key).is_some() {
                session.scene.add_component(id, &key).map_err(|e| e.to_string())?;
                session.scene.set_component(id, &key, value).map_err(|e| e.to_string())?;
            } else {
                session.scene.add_plugin_component(id, &key, value).map_err(|e| e.to_string())?;
            }
        }
        for (key, value) in &new.others {
            if is_plugin_component(session, key) {
                add_component(session, id, key, value).map_err(|e| e.to_string())?;
                continue;
            }
            if !session.scene.has_component(id, key) {
                session.scene.add_component(id, key).map_err(|e| e.to_string())?;
            }
            if !value.is_null() {
                session.scene.set_component(id, key, value.clone()).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

/// Takes away the objects a call of the plugin at `index` asked to (with their children): only
/// those with one of its components. One gone already (a child of one taken before) is passed by.
fn remove_objects(session: &mut Session, index: usize, removed: &[Value]) -> Result<(), String> {
    let keys = session.plugins.loaded[index].keys();
    for value in removed {
        let id = value.as_str().and_then(|h| StableId::parse_hex(h).ok()).ok_or("an object it took away has no id")?;
        if !session.scene.contains(id) {
            continue;
        }
        if !keys.iter().any(|k| session.scene.has_component(id, k)) {
            return Err(format!("it took away {id}, which has none of its components; a plugin takes away only its own objects"));
        }
        session.scene.delete_object(id).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Says a plugin's lines in the console, under its name.
fn tell(session: &mut Session, name: &str, answer: &Value) {
    for line in answer["log"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        session.log(Level::Info, format!("[{name}] {line}"));
    }
}

/// Stops the plugin at `index` for the rest of the session, saying why.
fn stop(session: &mut Session, index: usize, why: String) {
    let name = session.plugins.loaded[index].name().to_owned();
    session.say(Level::Error, crate::msg!("The plugin {name} stopped: {why}", name = name, why = why));
    session.plugins.loaded[index].run = Run::Failed(why);
    nodes::register(session);
}

/// Runs every running plugin's systems once, `dt` seconds after the last step of play.
pub(crate) fn step(session: &mut Session, dt: f32) {
    reload_changed(session);
    let time = session.play_time();
    for index in 0..session.plugins.loaded.len() {
        let systems = session.plugins.loaded[index].parts.systems.clone();
        for system in systems {
            match &session.plugins.loaded[index].run {
                Run::Builtin(found) => {
                    let Some(run) = found.plugin.systems().iter().find(|s| s.name == system).map(|s| s.run) else { continue };
                    let registry = session.scene.registry().clone();
                    let files = files(session, &session.plugins.loaded[index].entry);
                    let granted = session.plugins.loaded[index].entry.granted.clone();
                    let mut host = NativeHost { granted: &granted, registry: &registry, files: &files };
                    let mut ctx = Ctx::new(session.scene.world_mut(), &mut host, f64::from(dt), time);
                    if let Ok(fresh) = fresh_id() {
                        ctx = ctx.with_ids(fresh);
                    }
                    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&mut ctx)));
                    let done = ctx.finish();
                    session.scene.transforms_moved(done.moved.clone());
                    if done.changed {
                        session.scene.note_changed();
                    }
                    let name = session.plugins.loaded[index].name().to_owned();
                    let ids = |list: &[bayleaf_core::StableId]| list.iter().map(|o| json!(o.to_hex())).collect::<Vec<_>>();
                    let made: Vec<Value> = done
                        .made
                        .iter()
                        .map(|(id, new)| {
                            let mut value = serde_json::to_value(new).unwrap_or_else(|_| json!({}));
                            value["id"] = json!(id.to_hex());
                            value
                        })
                        .collect();
                    let answer = json!({"log": done.log, "made": made, "removed": ids(&done.removed), "rebuild": ids(&done.rebuild)});
                    tell(session, &name, &answer);
                    // As `call` does for the other calls.
                    for path in &done.written {
                        session.log(Level::Info, format!("[{name}] wrote {path}"));
                    }
                    if ran.is_err() {
                        stop(session, index, format!("its system {system} failed (it panicked)"));
                        break;
                    }
                    if let Err(why) = apply_answer(session, index, &answer) {
                        stop(session, index, format!("its system {system} failed: {why}"));
                        break;
                    }
                }
                Run::Isolated(_) => {
                    let input = json!({
                        "call": "system", "name": system, "delta": f64::from(dt), "time": time,
                        "fresh": fresh_id().ok().map(StableId::to_hex),
                        "granted": session.plugins.loaded[index].entry.granted.components,
                        "objects": sent(session, &session.plugins.loaded[index], false),
                    });
                    let Run::Isolated(instance) = &mut session.plugins.loaded[index].run else { continue };
                    let answer = instance.call(&input);
                    let name = session.plugins.loaded[index].name().to_owned();
                    let outcome = answer.and_then(|answer| {
                        tell(session, &name, &answer);
                        match guest::failure(&answer) {
                            Some(why) => Err(why),
                            None => apply_answer(session, index, &answer),
                        }
                    });
                    if let Err(why) = outcome {
                        stop(session, index, format!("its system {system} failed: {why}"));
                        break;
                    }
                }
                _ => break,
            }
        }
    }
    geometry::follow(session);
}

/// The command `name` of the open project's running plugin `plugin`, with the plugin's place.
pub(crate) fn command_named(session: &Session, plugin: &str, name: &str) -> Option<(usize, CommandPart)> {
    let id = session.plugins.get(plugin).and_then(|p| p.manifest.as_ref().ok()).map_or_else(|| format!("{plugin}.{name}"), |m| m.command_id(name));
    command_of(session, &id)
}

/// The plugin command `id` of the open project, with the plugin that adds it.
fn command_of(session: &Session, id: &str) -> Option<(usize, CommandPart)> {
    session.plugins.loaded.iter().enumerate().find_map(|(i, p)| p.parts.commands.iter().find(|c| c.id == id).filter(|_| p.running()).map(|c| (i, c.clone())))
}

/// The spec a plugin's command runs by, as the engine's commands do; refused when no running
/// plugin of the project has it.
pub(crate) fn spec(session: &mut Session, id: &str) -> Result<CommandSpec, CommandError> {
    let Some((_, command)) = command_of(session, id) else {
        if let Some(plugin) = session.plugins.loaded.iter().find(|p| p.owns_command(id)) {
            let module = plugin.module.as_deref().and_then(crate::modules::module);
            let reason = if let Some(module) = module.filter(|_| !plugin.entry.on) {
                crate::msg!("This command needs the {module} module, which this project has turned off; turn it on in Window > Modules", module = module.name)
            } else if plugin.entry.on {
                crate::msg!(
                    "This command's plugin {plugin} does not run: {why}",
                    plugin = plugin.name(),
                    why = plugin.failure().unwrap_or("it has no such command")
                )
            } else {
                crate::msg!(
                    "This command needs the plugin {plugin}, which this project has turned off; turn it on in Project Settings > Modules",
                    plugin = plugin.name()
                )
            };
            return Err(CommandError::Disabled { id: id.to_owned(), reason });
        }
        return Err(CommandError::Unknown(id.to_owned()));
    };
    session.plugins.current = Some(id.to_owned());
    Ok(command_spec(&command))
}

fn command_spec(command: &CommandPart) -> CommandSpec {
    CommandSpec {
        id: intern(&command.id),
        label: intern(&command.label),
        menu: "",
        shortcut: "",
        params: intern(&command.params),
        prompt: Prompt::None,
        mutates: if command.changes { Mutates::Scene } else { Mutates::No },
        enabled: crate::always,
        run: run_current,
    }
}

/// The commands of the open project's running plugins, as the engine lists its own.
pub(crate) fn command_infos(session: &Session) -> Vec<crate::CommandInfo> {
    session
        .plugins
        .loaded
        .iter()
        .filter(|p| p.running())
        .flat_map(|p| p.parts.commands.iter())
        .map(|c| {
            let spec = command_spec(c);
            crate::CommandInfo {
                id: spec.id,
                label: spec.label,
                menu: "",
                shortcut: "",
                params: spec.params,
                prompt: Prompt::None,
                enabled: true,
                disabled_reason: None,
                disabled_message: None,
            }
        })
        .collect()
}

/// Runs a call (`bayleaf_plugin_api::guest`) of the plugin at `index`, built in or isolated, with
/// the project's files as the person granted them (and the file `source` readable, for an
/// importer); answers what it gave back, or why it failed. Logs the files it wrote.
fn call(session: &mut Session, index: usize, input: &Value, source: Option<String>) -> Result<Value, String> {
    let plain = files(session, &session.plugins.loaded[index].entry);
    let mut files = wasm::Files { source, ..plain.clone() };
    // A command or an import may wait for the network; geometry, as a system, may not.
    if matches!(input["call"].as_str(), Some("command" | "import")) {
        files.net.closed = None;
    }
    // A command outside play keeps the files it writes as they were, for its undo step.
    let kept = (input["call"] == "command" && !session.is_playing()).then(wasm::Kept::default);
    files.kept.clone_from(&kept);
    // A command that changes the scene, outside play, may keep files until saving.
    let may_keep = std::mem::take(&mut session.plugins.may_keep) && kept.is_some();
    held::lock(&session.plugins.unsaved).before = may_keep.then(Vec::new);
    let answer = match &mut session.plugins.loaded[index].run {
        Run::Builtin(found) => {
            let plugin = &found.plugin;
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                guest::call_keeping(
                    plugin,
                    input,
                    &mut |path| files.read(path),
                    &mut |path, bytes| files.write(path, bytes),
                    &mut |path, bytes| files.keep(path, bytes),
                    &mut |request| files.net.fetch(request),
                )
            }))
            .map_err(|_| "it panicked".to_owned())
        }
        Run::Isolated(instance) => {
            instance.set_files(files);
            let answer = instance.call(input);
            // What an importer may read stays with that import.
            instance.set_files(plain);
            answer
        }
        _ => Err("it does not run".to_owned()),
    };
    // Also those of a failed call, which the command's failure puts back.
    let befores = held::lock(&session.plugins.unsaved).before.take().unwrap_or_default();
    for before in befores {
        if !session.plugins.unsaved_before.iter().any(|(p, ..)| *p == before.0) {
            session.plugins.unsaved_before.push(before);
        }
    }
    if let Some(kept) = kept {
        let kept = std::mem::take(&mut *kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        for (path, before) in kept {
            if !session.plugins.written.iter().any(|(p, _)| *p == path) {
                session.plugins.written.push((path, before));
            }
        }
    }
    let answer = answer?;
    let name = session.plugins.loaded[index].name().to_owned();
    for path in answer["written"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        session.log(Level::Info, format!("[{name}] wrote {path}"));
    }
    Ok(answer)
}

/// Runs the plugin command [`spec`] was asked for: on a copy of the objects, in both ways of
/// running, whose changes then go through the scene's edits.
fn run_current(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let id = session.plugins.current.take().ok_or_else(|| CommandError::Failed("no plugin command was asked for".to_owned()))?;
    let (index, command) = command_of(session, &id).ok_or_else(|| CommandError::Unknown(id.clone()))?;
    call_command(session, index, &command, params, command.changes)
}

/// Runs the command `command` of the plugin at `index` with `params`, on a copy of the objects in
/// both ways of running, and applies its changes through the scene's edits; a change is refused
/// unless `may_change`.
pub(crate) fn call_command(session: &mut Session, index: usize, command: &CommandPart, params: &Value, may_change: bool) -> Result<Value, CommandError> {
    let input = json!({
        "call": "command", "name": command.name, "params": if params.is_null() { json!({}) } else { params.clone() },
        "delta": 0.0, "time": session.play_time(), "fresh": fresh_id().ok().map(StableId::to_hex),
        "granted": session.plugins.loaded[index].entry.granted.components,
        "objects": sent(session, &session.plugins.loaded[index], true),
    });
    session.plugins.may_keep = may_change;
    let answer = call(session, index, &input, None);
    let name = session.plugins.loaded[index].name().to_owned();
    let answer = match answer {
        Ok(answer) => answer,
        Err(why) => {
            stop(session, index, format!("its command {} failed: {why}", command.name));
            return Err(CommandError::Failed(format!("{}: the plugin failed: {why}", command.label)));
        }
    };
    tell(session, &name, &answer);
    if let Some(why) = guest::failure(&answer) {
        return Err(CommandError::Failed(why));
    }
    if !may_change && ["changes", "made", "removed"].iter().any(|k| answer[*k].as_array().is_some_and(|c| !c.is_empty())) {
        let why = if command.changes {
            "it may change nothing here (a refresh, or a tool's pointer moving without a button down)"
        } else {
            "the plugin says it does not change it"
        };
        return Err(CommandError::Failed(format!("{} changed the scene, but {why}", command.label)));
    }
    apply_answer(session, index, &answer).map_err(|why| CommandError::Failed(format!("{}: {why}", command.label)))?;
    Ok(answer["result"].clone())
}

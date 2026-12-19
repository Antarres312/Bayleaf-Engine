//! L3: the API third-party plugins are written against (`docs/plugins.md`).
//!
//! A plugin is a Rust crate with a `plugin.json` ([`manifest`]) beside it. It describes itself with
//! a [`Plugin`]: its components (plain value types, described by their fields in the manifest), the
//! systems that run each frame of play, and its commands, and ends with [`export!`].
//!
//! The same code runs two ways. Built into a program (the editor or a game's player), a system gets
//! the engine's ECS world itself: [`Ctx::each`] and the rest reach components in place, with no
//! copies. Isolated, as WebAssembly in the editor, the engine sends the objects the plugin may reach
//! across the boundary ([`wire`]); the same calls work on a world of their own inside the sandbox,
//! and what changed goes back. Either way a plugin gives the same results.
//!
//! Commands always work on a copy of the objects they may reach, in both ways, and the engine
//! applies what changed through its own commands, so they undo like any edit.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod geometry;
pub mod guest;
pub mod importers;
pub mod manifest;
pub mod net;
pub mod nodes;
pub mod ui;
pub mod wire;

use std::collections::HashMap;

use bayleaf_ecs::{Entity, World};
use serde::Serialize;
use serde::de::DeserializeOwned;

pub use bayleaf_core::StableId as Object;
pub use bayleaf_scene::components::Transform;
pub use geometry::Geometry;
pub use importers::Import;
pub use nodes::Compile;
pub use serde_json::{self, Value, json};

/// This API's version, which a plugin's manifest names in `api` and the engine checks.
pub const API_VERSION: &str = env!("CARGO_PKG_VERSION");

/// A component a plugin adds: a plain value, written and read as its fields (serde).
pub trait Component: Serialize + DeserializeOwned + Default + Send + Sync + 'static {
    /// Its name within the plugin, as the manifest lists it; its key in scene files is the
    /// plugin's id, a dot, and this.
    const NAME: &'static str;
}

/// A system: runs once each frame of play, over the objects it looks at.
pub type SystemFn = fn(&mut Ctx<'_>);
/// A command: takes its params and answers a value, or why it failed.
pub type CommandFn = fn(&mut Ctx<'_>, &Value) -> Result<Value, String>;
/// An importer: reads the file brought in and writes what it makes of it as project files
/// ([`Ctx::write_file`]); answers a value, or why it failed.
pub type ImportFn = fn(&mut Ctx<'_>, &Import) -> Result<Value, String>;
/// Makes the geometry (a mesh to draw, a collider) of an object with one of the plugin's
/// components ([`Plugin::geometry`]); it may read files, and changes nothing.
pub type GeometryFn = fn(&mut Ctx<'_>, Object) -> Result<Geometry, String>;

/// One of a plugin's component types, erased.
#[derive(Clone, Copy)]
pub struct ComponentType {
    /// Its name within the plugin.
    pub name: &'static str,
    kind: fn(&'static str, &'static str, &'static str) -> bayleaf_scene::registry::ComponentKind,
    insert: fn(&mut World, Entity, Value) -> Result<(), String>,
    read: fn(&World, Entity) -> Option<Value>,
}

impl ComponentType {
    fn of<C: Component>() -> Self {
        Self {
            name: C::NAME,
            kind: bayleaf_scene::registry::ComponentKind::of_value::<C>,
            insert: |world, entity, value| {
                let parsed: C = serde_json::from_value(value).map_err(|e| e.to_string())?;
                world.insert(entity, parsed).map_err(|e| e.to_string())
            },
            read: |world, entity| world.get::<C>(entity).and_then(|c| serde_json::to_value(c).ok()),
        }
    }

    /// The scene's component type for it, under `key` with `label` and `menu`, for a program that
    /// builds the plugin in.
    pub fn scene_kind(&self, key: &'static str, label: &'static str, menu: &'static str) -> bayleaf_scene::registry::ComponentKind {
        (self.kind)(key, label, menu)
    }
}

/// One of a plugin's systems.
#[derive(Clone, Copy)]
pub struct System {
    pub name: &'static str,
    pub run: SystemFn,
}

/// One of a plugin's commands. Its id is the plugin's id, a dot, and its name.
#[derive(Clone, Copy)]
pub struct Command {
    pub name: &'static str,
    /// Its name in menus and lists (English).
    pub label: &'static str,
    /// What its params are, for people and agents.
    pub params: &'static str,
    /// Whether it changes the scene (an undo step).
    pub changes: bool,
    pub run: CommandFn,
}

/// One of a plugin's importers. Its id is the plugin's id, a dot, and its name.
#[derive(Clone, Copy)]
pub struct Importer {
    pub name: &'static str,
    pub run: ImportFn,
}

/// How a plugin makes the geometry of objects with one of its components.
#[derive(Clone, Copy)]
pub struct GeometryMaker {
    /// The component's name within the plugin.
    pub component: &'static str,
    pub run: GeometryFn,
}

/// What a plugin adds.
#[derive(Clone)]
pub struct Plugin {
    /// Its id, as its manifest says (`example.spinner`).
    pub id: &'static str,
    components: Vec<ComponentType>,
    systems: Vec<System>,
    commands: Vec<Command>,
    nodes: Vec<(&'static str, Compile)>,
    importers: Vec<Importer>,
    geometry: Vec<GeometryMaker>,
    /// Its components keyed by their names alone, as its manifest claims ([`manifest::Claims`]).
    claimed: Vec<String>,
}

impl Plugin {
    pub fn new(id: &'static str) -> Self {
        Self {
            id,
            components: Vec::new(),
            systems: Vec::new(),
            commands: Vec::new(),
            nodes: Vec::new(),
            importers: Vec::new(),
            geometry: Vec::new(),
            claimed: Vec::new(),
        }
    }

    /// The same plugin with the components `names` keyed by their names alone. The engine sets it
    /// from the manifest's claims for the plugins it ships, once it has checked them; a key the
    /// engine did not allow is refused when the plugin's changes come back.
    pub fn with_claimed_keys(mut self, names: &[String]) -> Self {
        self.claimed = names.to_vec();
        self
    }

    /// Adds the component type `C`.
    pub fn component<C: Component>(mut self) -> Self {
        self.components.push(ComponentType::of::<C>());
        self
    }

    /// Adds a system that runs each frame of play; systems run in the order added.
    pub fn system(mut self, name: &'static str, run: SystemFn) -> Self {
        self.systems.push(System { name, run });
        self
    }

    /// Adds a command. `changes` says whether it changes the scene.
    pub fn command(mut self, name: &'static str, label: &'static str, params: &'static str, changes: bool, run: CommandFn) -> Self {
        self.commands.push(Command { name, label, params, changes, run });
        self
    }

    /// Gives how the node kind `name` (described in the manifest's `nodes`) compiles.
    pub fn node(mut self, name: &'static str, compile: Compile) -> Self {
        self.nodes.push((name, compile));
        self
    }

    /// Adds the importer `name` (described in the manifest's `importers`).
    pub fn importer(mut self, name: &'static str, run: ImportFn) -> Self {
        self.importers.push(Importer { name, run });
        self
    }

    /// Gives objects with the component `C` a mesh to draw and a collider, made by `run` from the
    /// component and the files it names (see [`geometry`]). The engine asks again when the
    /// component's value changes, or when the plugin asks ([`Ctx::rebuild`]).
    pub fn geometry<C: Component>(mut self, run: GeometryFn) -> Self {
        self.geometry.push(GeometryMaker { component: C::NAME, run });
        self
    }

    /// How it makes geometry, by component.
    pub fn geometry_makers(&self) -> &[GeometryMaker] {
        &self.geometry
    }

    /// Its node kinds' names, each with how it compiles.
    pub fn nodes(&self) -> &[(&'static str, Compile)] {
        &self.nodes
    }

    pub fn importers(&self) -> &[Importer] {
        &self.importers
    }

    pub fn components(&self) -> &[ComponentType] {
        &self.components
    }

    pub fn systems(&self) -> &[System] {
        &self.systems
    }

    pub fn commands(&self) -> &[Command] {
        &self.commands
    }

    /// The key in scene files of its component `name`: its id, a dot and the name, or the name
    /// alone when claimed ([`Plugin::with_claimed_keys`]).
    pub fn key(&self, name: &str) -> String {
        if self.claimed.iter().any(|c| c == name) { name.to_owned() } else { format!("{}.{name}", self.id) }
    }

    /// The component type with the key `key`.
    pub fn component_type(&self, key: &str) -> Option<&ComponentType> {
        if self.claimed.iter().any(|c| c == key) {
            return self.components.iter().find(|c| c.name == key);
        }
        let name = key.strip_prefix(self.id)?.strip_prefix('.')?;
        self.components.iter().find(|c| c.name == name && !self.claimed.iter().any(|k| k == name))
    }

    /// What the plugin says of itself to the engine: the API it was built with, its id, its
    /// components', systems', commands' and importers' names, how its node kinds compile, and the
    /// components it makes geometry for.
    pub fn describe(&self) -> Value {
        json!({
            "api": API_VERSION,
            "id": self.id,
            "components": self.components.iter().map(|c| c.name).collect::<Vec<_>>(),
            "systems": self.systems.iter().map(|s| s.name).collect::<Vec<_>>(),
            "commands": self.commands.iter().map(|c| json!({"name": c.name, "label": c.label, "params": c.params, "changes": c.changes})).collect::<Vec<_>>(),
            "nodes": self.nodes.iter().map(|(name, compile)| json!({"name": name, "compile": compile.to_json()})).collect::<Vec<_>>(),
            "importers": self.importers.iter().map(|i| i.name).collect::<Vec<_>>(),
            "geometry": self.geometry.iter().map(|g| g.component).collect::<Vec<_>>(),
        })
    }
}

/// What the engine gives a plugin beyond the world: files and other modules' components, each
/// only as far as the person granted.
pub trait Host {
    /// The bytes of the project file at `path` (from the project folder, `/` between folders).
    fn read_file(&mut self, path: &str) -> Result<Vec<u8>, String>;
    /// The value of another module's component `key` on `entity`, when granted and there.
    fn other(&self, world: &World, entity: Entity, key: &str) -> Option<Value>;
    /// Writes another module's component `key` on `entity`, when granted.
    fn set_other(&mut self, world: &mut World, entity: Entity, key: &str, value: Value) -> Result<(), String>;
    /// Writes `bytes` as the project file at `path` (from the project folder, `/` between
    /// folders), making its folders, when the person granted writing the project's files.
    fn write_file(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        let _ = (path, bytes);
        Err("this program does not let plugins write files".to_owned())
    }
    /// Keeps `bytes` as the project file at `path` until the scene is saved ([`Ctx::keep_file`]).
    fn keep_file(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        let _ = (path, bytes);
        Err("this program does not keep plugins' files until the scene is saved".to_owned())
    }
    /// Makes the HTTP request `request` when the person granted the network and the project lists
    /// its host ([`net`]), and answers what came back.
    fn fetch(&mut self, request: &net::Request) -> Result<net::Response, String> {
        let _ = request;
        Err("this program does not let plugins reach the network".to_owned())
    }
}

/// What a system or command works with: the world (the engine's own when built in, a copy of
/// what it may reach when isolated), the time, and the engine's [`Host`].
pub struct Ctx<'w> {
    world: &'w mut World,
    host: &'w mut dyn Host,
    delta: f64,
    time: f64,
    entities: Option<HashMap<Object, Entity>>,
    moved: Vec<Object>,
    changed: bool,
    log: Vec<String>,
    written: Vec<String>,
    /// The id the next object made gets; none when this call cannot make objects.
    next_id: Option<u128>,
    made: Vec<(Object, NewObject)>,
    removed: Vec<Object>,
    rebuild: Vec<Object>,
}

/// Most objects one system or command may make.
pub const MAX_MADE: usize = 10_000;
/// Longest name of an object a plugin makes.
const MAX_NAME: usize = 200;

/// An object a plugin makes ([`Ctx::spawn`]): its name, parent, transform and components.
#[derive(Clone, Debug, Default, PartialEq, Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NewObject {
    pub name: String,
    /// The object it is a child of; none for the top of the scene.
    pub parent: Option<Object>,
    pub transform: Transform,
    /// The plugin's own components, by their names within the plugin.
    pub components: serde_json::Map<String, Value>,
    /// Other modules' components the person granted the plugin, by key (`mesh`).
    pub others: serde_json::Map<String, Value>,
}

impl NewObject {
    /// An object called `name`, at the top of the scene, where the origin is.
    pub fn named(name: impl Into<String>) -> Self {
        Self { name: name.into(), ..Self::default() }
    }

    /// The same object as a child of `parent`.
    pub fn under(mut self, parent: Object) -> Self {
        self.parent = Some(parent);
        self
    }

    /// The same object placed by `transform` (in its parent's space).
    pub fn at(mut self, transform: Transform) -> Self {
        self.transform = transform;
        self
    }

    /// The same object with the plugin's component `value`.
    pub fn with<C: Component>(mut self, value: C) -> Self {
        if let Ok(value) = serde_json::to_value(value) {
            self.components.insert(C::NAME.to_owned(), value);
        }
        self
    }

    /// The same object with another module's component `key`, which the person granted the
    /// plugin, at `value` (its fields; null for its defaults).
    pub fn with_other(mut self, key: &str, value: Value) -> Self {
        self.others.insert(key.to_owned(), value);
        self
    }
}

/// What a system or command did besides its own changes in place: the objects it moved, whether it
/// changed anything else, and what it said.
#[derive(Debug, Default, PartialEq)]
pub struct Done {
    pub moved: Vec<Object>,
    pub changed: bool,
    pub log: Vec<String>,
    /// The project files it wrote, from the project folder.
    pub written: Vec<String>,
    /// The objects it made, in order, each with its id.
    pub made: Vec<(Object, NewObject)>,
    /// The objects it asked to take away (with their children).
    pub removed: Vec<Object>,
    /// The objects whose geometry it asked to be made again.
    pub rebuild: Vec<Object>,
}

impl<'w> Ctx<'w> {
    /// A context over `world`, `delta` seconds after the last frame and `time` seconds into play.
    pub fn new(world: &'w mut World, host: &'w mut dyn Host, delta: f64, time: f64) -> Self {
        Self {
            world,
            host,
            delta,
            time,
            entities: None,
            moved: Vec::new(),
            changed: false,
            log: Vec::new(),
            written: Vec::new(),
            next_id: None,
            made: Vec::new(),
            removed: Vec::new(),
            rebuild: Vec::new(),
        }
    }

    /// The same context, giving the objects it makes the ids from `first` on (the engine's).
    pub fn with_ids(mut self, first: Object) -> Self {
        self.next_id = Some(first.as_u128());
        self
    }

    /// What it did, once the system or command is done.
    pub fn finish(self) -> Done {
        let mut moved = self.moved;
        moved.sort_unstable();
        moved.dedup();
        let mut written = self.written;
        written.dedup();
        let mut rebuild = self.rebuild;
        rebuild.sort_unstable();
        rebuild.dedup();
        Done { moved, changed: self.changed, log: self.log, written, made: self.made, removed: self.removed, rebuild }
    }

    /// Seconds since the last frame (0 in a command).
    pub fn delta(&self) -> f64 {
        self.delta
    }

    /// Seconds since play started.
    pub fn time(&self) -> f64 {
        self.time
    }

    /// Says `text` in the console, under the plugin's name.
    pub fn log(&mut self, text: impl Into<String>) {
        self.log.push(text.into());
    }

    fn entity(&mut self, object: Object) -> Option<Entity> {
        let world = &*self.world;
        self.entities.get_or_insert_with(|| world.query::<Object>().map(|(entity, id)| (*id, entity)).collect()).get(&object).copied()
    }

    /// Calls `f` with every object that has a `C`, and the component, changed in place.
    pub fn each<C: Component>(&mut self, mut f: impl FnMut(Object, &mut C)) {
        self.changed = true;
        self.world.each_pair_mut::<C, Object>(|_, component, object| f(*object, component));
    }

    /// Calls `f` with every object that has a `C`, the component and the object's transform, both
    /// changed in place.
    pub fn each_moving<C: Component>(&mut self, mut f: impl FnMut(Object, &mut C, &mut Transform)) {
        self.changed = true;
        let moved = &mut self.moved;
        self.world.each_triple_mut::<C, Transform, Object>(|_, component, transform, object| {
            let before = transform.clone();
            f(*object, component, transform);
            if *transform != before {
                moved.push(*object);
            }
        });
    }

    /// The objects that have a `C`.
    pub fn objects<C: Component>(&self) -> Vec<Object> {
        let mut out: Vec<Object> = self.world.query::<C>().filter_map(|(entity, _)| self.world.get::<Object>(entity).copied()).collect();
        out.sort_unstable();
        out
    }

    /// The `C` of `object`, if it has one.
    pub fn get<C: Component>(&mut self, object: Object) -> Option<&C> {
        let entity = self.entity(object)?;
        self.world.get::<C>(entity)
    }

    /// The `C` of `object`, to change in place.
    pub fn get_mut<C: Component>(&mut self, object: Object) -> Option<&mut C> {
        let entity = self.entity(object)?;
        self.changed = true;
        self.world.get_mut::<C>(entity)
    }

    /// Gives `object` the component `value` (or replaces the one it has). False when the object is
    /// not there.
    pub fn add<C: Component>(&mut self, object: Object, value: C) -> bool {
        let Some(entity) = self.entity(object) else { return false };
        self.changed = true;
        self.world.insert(entity, value).is_ok()
    }

    /// Takes the `C` away from `object`, if it has one.
    pub fn remove<C: Component>(&mut self, object: Object) -> Option<C> {
        let entity = self.entity(object)?;
        self.changed = true;
        self.world.remove::<C>(entity).ok().flatten()
    }

    /// The transform of `object`.
    pub fn transform(&mut self, object: Object) -> Option<Transform> {
        let entity = self.entity(object)?;
        self.world.get::<Transform>(entity).cloned()
    }

    /// Sets the transform of `object`. False when it is not there or the transform is not finite.
    pub fn set_transform(&mut self, object: Object, transform: Transform) -> bool {
        let Some(entity) = self.entity(object) else { return false };
        if !transform.is_finite() {
            return false;
        }
        match self.world.get_mut::<Transform>(entity) {
            Some(slot) => *slot = transform,
            None => return false,
        }
        self.moved.push(object);
        true
    }

    /// Another module's component `key` on `object` (`rigidBody`), when the person granted it.
    pub fn other(&mut self, object: Object, key: &str) -> Option<Value> {
        let entity = self.entity(object)?;
        self.host.other(self.world, entity, key)
    }

    /// Writes another module's component `key` on `object`, when the person granted it.
    pub fn set_other(&mut self, object: Object, key: &str, value: Value) -> Result<(), String> {
        let entity = self.entity(object).ok_or_else(|| format!("no object {object}"))?;
        self.changed = true;
        self.host.set_other(self.world, entity, key, value)
    }

    /// The bytes of a project file (from the project folder, `/` between folders), when the
    /// person granted the plugin the project's files.
    pub fn read_file(&mut self, path: &str) -> Result<Vec<u8>, String> {
        self.host.read_file(path)
    }

    /// Writes `bytes` as a project file (from the project folder, `/` between folders), making the
    /// folders it is in, when the person granted the plugin writing the project's files. In a
    /// command that changes the scene, undo puts the file back as it was (or takes away one the
    /// command made), with the command's other edits.
    pub fn write_file(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.host.write_file(path, bytes)?;
        self.written.push(path.to_owned());
        Ok(())
    }

    /// Keeps `bytes` as a project file (from the project folder, `/` between folders) in memory
    /// until the scene is saved, when the person granted the plugin writing the project's files:
    /// the plugin's reads (and its geometry's) see them at once, saving the scene, or the prefab
    /// open on its own, writes them, and opening another scene without saving, or going back from
    /// the prefab without saving, drops them. Only a command that changes the scene keeps files,
    /// outside play mode; undo puts each back as it was, and a stroke's later calls (one undo step)
    /// add only the files they keep for the first time. A file kept this way is not also written
    /// with [`Ctx::write_file`] until it is saved.
    pub fn keep_file(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.host.keep_file(path, bytes)
    }

    /// Makes the HTTP request `request` through the engine and waits for its answer, when the
    /// person granted the plugin the network and the project lists the request's host for it
    /// ([`net`]); a refused request says why. Commands and importers reach the network; systems
    /// and geometry do not, as a frame would wait for it. Each request is noted in the plugin's
    /// log, by its method and address without the query.
    pub fn fetch(&mut self, request: &net::Request) -> Result<net::Response, String> {
        let outcome = request.check().and_then(|_| self.host.fetch(request));
        match &outcome {
            Ok(answer) => self.log.push(format!("{} answered {}", request.logged(), answer.status)),
            Err(why) => self.log.push(format!("{} was refused: {why}", request.logged())),
        }
        outcome
    }

    /// Makes an object: `new`'s name, parent, transform and components (the plugin's own, and
    /// others' it was granted). Answers its id at once; the object joins the scene when the system
    /// or command is done, so the calls above do not see it before then. Inside a command that
    /// changes the scene it is part of the command's one undo step.
    pub fn spawn(&mut self, new: NewObject) -> Result<Object, String> {
        let next = self.next_id.ok_or("this call cannot make objects")?;
        if self.made.len() >= MAX_MADE {
            return Err(format!("a system or command makes at most {MAX_MADE} objects"));
        }
        if new.name.chars().count() > MAX_NAME || new.name.chars().any(char::is_control) {
            return Err(format!("an object's name has at most {MAX_NAME} characters, without control characters"));
        }
        if !new.transform.is_finite() {
            return Err("an object's transform takes finite numbers".to_owned());
        }
        let id = Object::from_u128(next);
        self.next_id = Some(next.wrapping_add(1));
        self.made.push((id, new));
        self.changed = true;
        Ok(id)
    }

    /// Takes `object` away, with its children, when the system or command is done. A plugin takes
    /// away only objects with one of its own components; the engine refuses others.
    pub fn despawn(&mut self, object: Object) {
        if !self.removed.contains(&object) {
            self.removed.push(object);
            self.changed = true;
        }
    }

    /// Asks the engine to make `object`'s geometry again ([`Plugin::geometry`]), when the data it
    /// is made from changed outside its component (a file the plugin wrote).
    pub fn rebuild(&mut self, object: Object) {
        self.rebuild.push(object);
    }

    /// The world itself, for what the calls above do not cover. Built in it is the engine's own;
    /// isolated it holds only the objects the plugin may reach.
    pub fn world(&mut self) -> &mut World {
        self.changed = true;
        self.world
    }
}

/// Makes the crate a plugin: for a program that builds it in, `bayleaf_plugin()` gives the plugin
/// and its manifest; built for WebAssembly, the functions the engine calls across the sandbox.
/// `$plugin` is a function that makes the [`Plugin`]; the manifest is `plugin.json` beside the
/// crate's `Cargo.toml`. A program for WebAssembly that builds plugins in (a game's web player with
/// its plugins) turns on this crate's `builtin` feature, so they are built in there too.
#[macro_export]
macro_rules! export {
    ($plugin:path) => {
        $crate::__export_as! { $plugin }
    };
}

/// [`export!`] for a program that builds the plugin in.
#[cfg(any(not(target_arch = "wasm32"), feature = "builtin"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __export_as {
    ($plugin:path) => {
        /// This plugin and its manifest, for a program that builds it in.
        pub fn bayleaf_plugin() -> ($crate::Plugin, &'static str) {
            ($plugin(), include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/plugin.json")))
        }
    };
}

/// [`export!`] for a plugin built to WebAssembly on its own, to run isolated.
#[cfg(all(target_arch = "wasm32", not(feature = "builtin")))]
#[doc(hidden)]
#[macro_export]
macro_rules! __export_as {
    ($plugin:path) => {
        #[link(wasm_import_module = "bayleaf_plugin")]
        unsafe extern "C" {
            #[link_name = "read_file"]
            fn bayleaf_plugin_host_read_file(path: i32, len: i32) -> i64;
            #[link_name = "take_file"]
            fn bayleaf_plugin_host_take_file(into: i32);
            #[link_name = "write_file"]
            fn bayleaf_plugin_host_write_file(path: i32, len: i32, bytes: i32, count: i32) -> i64;
            #[link_name = "keep_file"]
            fn bayleaf_plugin_host_keep_file(path: i32, len: i32, bytes: i32, count: i32) -> i64;
            #[link_name = "fetch"]
            fn bayleaf_plugin_host_fetch(head: i32, len: i32, body: i32, count: i32) -> i64;
        }

        /// Makes an HTTP request through the engine, which checks what the person granted and the
        /// hosts the project lists.
        fn bayleaf_plugin_fetch(request: &$crate::net::Request) -> Result<$crate::net::Response, String> {
            let head = $crate::net::head(request);
            // SAFETY: the engine reads `len` bytes at `head` and `count` at `body` in this
            // module's memory, which the vector and the request's body hold, and answers how long
            // the answer (or the reason it failed) is.
            let answer = unsafe { bayleaf_plugin_host_fetch(head.as_ptr() as i32, head.len() as i32, request.body.as_ptr() as i32, request.body.len() as i32) };
            let mut bytes = vec![0u8; answer.unsigned_abs().min(u64::from(u32::MAX)) as usize];
            // SAFETY: the engine writes the answer's bytes, as many as it said, at `into`, which
            // this vector holds.
            unsafe { bayleaf_plugin_host_take_file(bytes.as_mut_ptr() as i32) };
            if answer >= 0 { $crate::net::unpack(&bytes) } else { Err(String::from_utf8_lossy(&bytes).into_owned()) }
        }

        /// Reads a project file through the engine, which checks what the person granted.
        fn bayleaf_plugin_read_file(path: &str) -> Result<Vec<u8>, String> {
            // SAFETY: the engine reads `len` bytes at `path` in this module's memory, which the
            // string holds, and answers a length.
            let answer = unsafe { bayleaf_plugin_host_read_file(path.as_ptr() as i32, path.len() as i32) };
            let mut bytes = vec![0u8; answer.unsigned_abs().min(u64::from(u32::MAX)) as usize];
            // SAFETY: the engine writes the answer's bytes, as many as it said, at `into`, which
            // this vector holds.
            unsafe { bayleaf_plugin_host_take_file(bytes.as_mut_ptr() as i32) };
            if answer >= 0 { Ok(bytes) } else { Err(String::from_utf8_lossy(&bytes).into_owned()) }
        }

        /// Writes a project file through the engine, which checks what the person granted.
        fn bayleaf_plugin_write_file(path: &str, bytes: &[u8]) -> Result<(), String> {
            // SAFETY: the engine reads `len` bytes at `path` and `count` at `bytes` in this
            // module's memory, which the string and the slice hold, and answers 0 or how long the
            // reason it failed is.
            let answer = unsafe { bayleaf_plugin_host_write_file(path.as_ptr() as i32, path.len() as i32, bytes.as_ptr() as i32, bytes.len() as i32) };
            if answer == 0 {
                return Ok(());
            }
            let mut why = vec![0u8; answer.unsigned_abs().min(u64::from(u32::MAX)) as usize];
            // SAFETY: the engine writes the reason's bytes, as many as it said, at `into`, which
            // this vector holds.
            unsafe { bayleaf_plugin_host_take_file(why.as_mut_ptr() as i32) };
            Err(String::from_utf8_lossy(&why).into_owned())
        }

        /// Keeps a project file until the scene is saved, through the engine, which checks what
        /// the person granted.
        fn bayleaf_plugin_keep_file(path: &str, bytes: &[u8]) -> Result<(), String> {
            // SAFETY: as for write_file: the engine reads `len` bytes at `path` and `count` at
            // `bytes` in this module's memory, which the string and the slice hold, and answers 0
            // or how long the reason it failed is.
            let answer = unsafe { bayleaf_plugin_host_keep_file(path.as_ptr() as i32, path.len() as i32, bytes.as_ptr() as i32, bytes.len() as i32) };
            if answer == 0 {
                return Ok(());
            }
            let mut why = vec![0u8; answer.unsigned_abs().min(u64::from(u32::MAX)) as usize];
            // SAFETY: the engine writes the reason's bytes, as many as it said, at `into`, which
            // this vector holds.
            unsafe { bayleaf_plugin_host_take_file(why.as_mut_ptr() as i32) };
            Err(String::from_utf8_lossy(&why).into_owned())
        }

        fn bayleaf_plugin_instance() -> &'static $crate::Plugin {
            static PLUGIN: ::std::sync::OnceLock<$crate::Plugin> = ::std::sync::OnceLock::new();
            PLUGIN.get_or_init($plugin)
        }

        /// Room for `len` bytes the engine writes before a call.
        #[unsafe(no_mangle)]
        pub extern "C" fn bayleaf_plugin_buffer(len: i32) -> i32 {
            $crate::guest::buffer(len)
        }

        /// What the plugin is, in the wire form: where it is and how long, packed.
        #[unsafe(no_mangle)]
        pub extern "C" fn bayleaf_plugin_describe() -> i64 {
            $crate::guest::describe(bayleaf_plugin_instance())
        }

        /// Runs the call the engine wrote in the buffer (`len` bytes) and answers where the
        /// answer is and how long, packed.
        #[unsafe(no_mangle)]
        pub extern "C" fn bayleaf_plugin_call(len: i32) -> i64 {
            $crate::guest::call_buffer_io(
                bayleaf_plugin_instance(),
                len,
                $crate::guest::Io {
                    read: bayleaf_plugin_read_file,
                    write: bayleaf_plugin_write_file,
                    keep: bayleaf_plugin_keep_file,
                    fetch: bayleaf_plugin_fetch,
                },
            )
        }
    };
}

#[cfg(test)]
mod tests;

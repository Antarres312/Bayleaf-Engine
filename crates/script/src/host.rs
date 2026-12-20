//! The script host, written once and compiled for each runtime: the module that includes this
//! file names its WebAssembly runtime `rt` (wasmi or wasmtime, whose interfaces match) and gives
//! the few things that differ: making the engine, instantiating, errors, traps and store limits.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use bayleaf_core::StableId;
use bayleaf_core::math::{DVec3, Vec3};
use bayleaf_scene::Scene;
use bayleaf_scene::components::{DeclaredProperty, PropertyShape, PropertyType, PropertyValue, ScriptRef, Scripts};

use super::rt::{self, Caller, Engine, Linker, Module, Store, TypedFunc};
use super::{Error, LinkError, error, instantiate, limits, out_of_fuel, trap_message};
#[cfg(not(target_arch = "wasm32"))]
use super::{from_val, to_val};
use crate::drawing::{Drawn, LineStyle, Shape};
use crate::{
    ABI_VERSION, DeclaredEvent, Description, EVERY_OBJECT, EventArg, FUEL_PER_CALL, GameState, Input, LogLine, MAX_COLLECTION_ITEMS, MAX_DECLARED_EVENTS,
    MAX_DESCRIPTION_BYTES, MAX_EVENT_ARGS, MAX_EVENT_TEXT, MAX_FUEL_PER_CALL, MAX_LOG_BYTES, MAX_LOG_LINES, MAX_MESSAGE_NAME, MAX_MESSAGES_PER_CALL,
    MAX_OBJECT_REFS, MAX_REQUESTS_PER_CALL, MAX_STORED_COLLECTIONS, MAX_SUBSCRIPTIONS, MIN_FUEL_PER_CALL, MapKey, Message, Ordered, Properties, PropertyWrite,
    Request, Scope, ScriptError, ScriptFault, ScriptValues, SharedData, SharedState, Stored, Subscription, Velocities, WorldView, actions,
    component_field_numbers, field_choices, field_numbers, kind_key, lock, menu_path, merged_position, module_bytes_with, read_position, read_transform,
    readable_component, script_keys, transform_from, visual,
};
use crate::{FRAME_CHANGED, FRAME_CURRENT, FRAME_ENTRY, FRAME_HANDLE_SHIFT, FRAME_PROPERTIES, FRAME_RUNNING, StepFrame};
use bayleaf_script_sdk::native::NativeObject;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(not(target_arch = "wasm32"))]
use bayleaf_script_sdk::native::{Bridge, Value};
use step::{Done, PARALLEL_AVAILABLE, Plan, Run, run_plan};

/// What one instance's host functions see, with this runtime's store limits.
type HostState = crate::HostState<rt::StoreLimits>;

/// Calls the optional `bayleaf_describe` export and parses the declared properties.
/// The export returns `(ptr << 32) | len` of UTF-8 JSON: `{"properties": [["speed", 90.0], ["label",
/// "Hi", "text"], ...]}`: each property a name, a default and its type (`number` when left out).
fn describe_instance(store: &mut Store<HostState>, instance: &rt::Instance, name: &str) -> Result<Description, ScriptError> {
    let Ok(describe) = instance.get_typed_func::<(), i64>(&mut *store, "bayleaf_describe") else {
        return Ok(Description::default());
    };
    let invalid = |message: String| ScriptError::Invalid(name.to_owned(), format!("bayleaf_describe: {message}"));
    let fuel = store.data().fuel;
    store.set_fuel(fuel).map_err(|e| invalid(e.to_string()))?;
    let packed = describe.call(&mut *store, ()).map_err(|e| ScriptError::Trapped { module: name.to_owned(), message: trap_message(&e) })? as u64;
    let (ptr, len) = ((packed >> 32) as u32, packed as u32);
    if len > MAX_DESCRIPTION_BYTES {
        return Err(invalid(format!("description of {len} bytes is longer than {MAX_DESCRIPTION_BYTES}")));
    }
    let memory = instance.get_export(&mut *store, "memory").and_then(rt::Extern::into_memory).ok_or_else(|| invalid("no memory export".to_owned()))?;
    let mut bytes = vec![0; len as usize];
    memory.read(&*store, ptr as usize, &mut bytes).map_err(|_| invalid("description is outside the script's memory".to_owned()))?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| invalid(e.to_string()))?;
    let out = described_properties(value.get("properties"), "property").map_err(invalid)?;
    // Lists and maps a visual script's variables start with.
    let kept = described_properties(value.get("variables"), "variable").map_err(invalid)?;
    let menu = match value.get("menu").and_then(serde_json::Value::as_str) {
        Some(text) => Some(menu_path(text).map_err(invalid)?),
        None => None,
    };
    let inspector = match value.get("inspector") {
        Some(layout) => bayleaf_scene::inspector::parse(layout, &out).map_err(|e| invalid(format!("inspector: {e}")))?,
        None => Vec::new(),
    };
    let events = described_events(value.get("events")).map_err(invalid)?;
    let flag = |key: &str| match value.get(key) {
        None => Ok(false),
        Some(serde_json::Value::Bool(on)) => Ok(*on),
        Some(other) => Err(invalid(format!("{key} must be true or false, not {other}"))),
    };
    let alone = flag("alone")?;
    let (draw, draw_selected) = (flag("draw")?, flag("drawSelected")?);
    let base = match value.get("base") {
        None => None,
        Some(serde_json::Value::String(base)) if base.trim().is_empty() => None,
        Some(serde_json::Value::String(base)) => Some(crate::declared_base(base).map_err(invalid)?),
        Some(other) => return Err(invalid(format!("base must be a script's name, not {other}"))),
    };
    let functions = described_functions(value.get("functions")).map_err(invalid)?;
    Ok(Description { properties: out, menu, inspector, events, kept, alone, draw, draw_selected, base, functions })
}

/// The functions a description lists: each `{"name", "inputs", "outputs", "invoke", "tree"}`, the
/// inputs and outputs `name:type` (none when left out), `invoke` true and `tree` false when left
/// out.
fn described_functions(value: Option<&serde_json::Value>) -> Result<Vec<crate::DeclaredFunction>, String> {
    let Some(list) = value else { return Ok(Vec::new()) };
    let list = list.as_array().ok_or("functions must be a list")?;
    if list.len() > crate::MAX_DECLARED_FUNCTIONS {
        return Err(format!("at most {} functions", crate::MAX_DECLARED_FUNCTIONS));
    }
    let mut out: Vec<crate::DeclaredFunction> = Vec::new();
    for entry in list {
        let name = entry.get("name").and_then(serde_json::Value::as_str).unwrap_or_default();
        let fits = !name.is_empty() && name.len() <= 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !fits || out.iter().any(|f| f.name == name) {
            return Err(format!("function {name:?} needs a name of 1 to 64 letters, digits or _, once"));
        }
        let pins = |key: &str| -> Result<Vec<String>, String> {
            let listed: Vec<String> = match entry.get(key) {
                None => Vec::new(),
                Some(serde_json::Value::Array(items)) => items
                    .iter()
                    .map(|p| p.as_str().map(str::to_owned).ok_or(()))
                    .collect::<Result<_, ()>>()
                    .map_err(|()| format!("function {name}: {key} are name:type"))?,
                Some(_) => return Err(format!("function {name}: {key} must be a list")),
            };
            let typed = |p: &String| p.split_once(':').is_some_and(|(n, t)| !n.is_empty() && bayleaf_graph::VariableType::from_shaped_code(t).is_some());
            if listed.len() > bayleaf_graph::MAX_PARAMS || !listed.iter().all(typed) {
                return Err(format!("function {name}: at most {} {key}, each name:type", bayleaf_graph::MAX_PARAMS));
            }
            Ok(listed)
        };
        let flag = |key: &str, default: bool| match entry.get(key) {
            None => Ok(default),
            Some(serde_json::Value::Bool(on)) => Ok(*on),
            Some(other) => Err(format!("function {name}: {key} must be true or false, not {other}")),
        };
        out.push(crate::DeclaredFunction {
            name: name.to_owned(),
            inputs: pins("inputs")?,
            outputs: pins("outputs")?,
            invoke: flag("invoke", true)?,
            tree: flag("tree", false)?,
        });
    }
    Ok(out)
}

/// Properties (or variables) a description lists: each `[name, default]` or `[name, default, type]`,
/// the type a code (`number` when left out), or a shape and a code (`list:number`, `map:text`) with
/// a list or map default.
fn described_properties(value: Option<&serde_json::Value>, what: &str) -> Result<Vec<DeclaredProperty>, String> {
    let mut out: Vec<DeclaredProperty> = Vec::new();
    for entry in value.and_then(serde_json::Value::as_array).map_or(&[][..], Vec::as_slice) {
        let parts = entry.as_array().filter(|p| (2..=3).contains(&p.len()));
        let Some(parts) = parts else {
            return Err(format!("each {what} must be [name, default] or [name, default, type], got {entry}"));
        };
        let key = parts[0].as_str().unwrap_or_default();
        if key.is_empty() || key.len() > 64 || key.contains(':') {
            return Err(format!("{what} {key:?} needs a name of 1 to 64 bytes without ':'"));
        }
        let code = match parts.get(2) {
            None => "number",
            Some(code) => code.as_str().ok_or_else(|| format!("{what} {key:?} has an unknown type {code}"))?,
        };
        let Some((ty, shape)) = PropertyShape::parse(code) else {
            return Err(format!("{what} {key:?} has an unknown type {}", parts.get(2).map_or_else(String::new, ToString::to_string)));
        };
        let Some(default) = PropertyValue::from_described(&parts[1], ty, shape) else {
            return Err(format!("{what} {key:?}: the default {} is not a {}", parts[1], ty.label()));
        };
        if out.iter().any(|p| p.name == key) {
            return Err(format!("{what} {key:?} is declared twice"));
        }
        out.push(DeclaredProperty { name: key.to_owned(), ty, shape, default });
    }
    Ok(out)
}

/// The events a description lists: `[{"name": "Damaged", "params": ["amount:number"]}]`.
fn described_events(value: Option<&serde_json::Value>) -> Result<Vec<DeclaredEvent>, String> {
    let Some(list) = value else { return Ok(Vec::new()) };
    let list = list.as_array().ok_or("events must be a list")?;
    if list.len() > MAX_DECLARED_EVENTS {
        return Err(format!("at most {MAX_DECLARED_EVENTS} events"));
    }
    let mut events: Vec<DeclaredEvent> = Vec::new();
    for entry in list {
        let name = entry.get("name").and_then(serde_json::Value::as_str).unwrap_or_default();
        if name.is_empty() || name.len() > MAX_MESSAGE_NAME || events.iter().any(|e| e.name == name) {
            return Err(format!("event {name:?} needs a name of 1 to {MAX_MESSAGE_NAME} bytes, once"));
        }
        let params: Vec<String> =
            entry.get("params").and_then(serde_json::Value::as_array).into_iter().flatten().filter_map(|p| p.as_str().map(str::to_owned)).collect();
        if params.len() > MAX_EVENT_ARGS
            || params.iter().any(|p| p.split_once(':').is_none_or(|(n, t)| n.is_empty() || bayleaf_graph::VariableType::from_shaped_code(t).is_none()))
        {
            return Err(format!("event {name}: at most {MAX_EVENT_ARGS} values, each name:type"));
        }
        events.push(DeclaredEvent { name: name.to_owned(), params });
    }
    Ok(events)
}

/// A store, shared by every object a module that runs many objects runs.
type Shared = Arc<std::sync::Mutex<Store<HostState>>>;

/// How a script's object gets its calls: a module of its own, or a slot of a module that runs every
/// object of its file in one instance (it exports `bayleaf_update_all`; see `docs/script-abi.md`).
#[derive(Clone)]
enum Calls {
    Own {
        update: Option<TypedFunc<f32, ()>>,
        /// `bayleaf_message(value)`, if the module takes messages.
        on_message: Option<TypedFunc<f32, ()>>,
    },
    Batch {
        /// `bayleaf_update_all(dt)`: every object of the module in one call.
        update_all: TypedFunc<f32, ()>,
        /// `bayleaf_message_slot(slot, value)`, if the module takes messages.
        on_message: Option<TypedFunc<(i32, f32), ()>>,
        /// `bayleaf_detach(slot)`: the object is gone from the module.
        detach: TypedFunc<i32, ()>,
    },
}

/// An init or a start still to run: the module's own, or a slot's of a module that runs many.
#[derive(Clone)]
enum Phase {
    Own(TypedFunc<(), ()>),
    Slot(TypedFunc<i32, ()>),
}

struct Instance {
    object: StableId,
    /// Position in the object's `scripts` list.
    index: usize,
    script_name: String,
    path: PathBuf,
    module_name: String,
    modified: Option<SystemTime>,
    /// The store it runs in: its own, or the one every object of a batched module shares.
    store: Shared,
    /// Its object's slot in the store (0 in a store of its own).
    slot: usize,
    /// The module's instance, to read its frame when an update of all fails.
    module: rt::Instance,
    calls: Calls,
    /// Stopped after an error; it no longer runs.
    stopped: bool,
    /// `bayleaf_init`, until it has run. Scripts loaded together all init once all of them are
    /// loaded, then all start, so each one sees the others (their properties, as components).
    pending_init: Option<Phase>,
    /// `bayleaf_start`, until it has run (after every script loaded with it has run its init).
    pending_start: Option<Phase>,
    /// Its object's place in the view of the scene with this structure (`u64::MAX`: not found yet).
    view_index: usize,
    view_structure: u64,
    /// Its script asks to run alone (`"alone": true` in its description): when a step's updates run
    /// on several threads, the step waits for every update before it and runs it by itself, as with
    /// one thread.
    alone: bool,
    /// `bayleaf_draw` and `bayleaf_draw_selected` (or their forms for a slot), when its description
    /// says it draws (see [`crate::drawing`]).
    draw: Option<Phase>,
    draw_selected: Option<Phase>,
    /// `bayleaf_call` (or `bayleaf_call_slot`), when the module answers calls of its functions.
    call: Option<CallEntry>,
    /// The functions its description lets others call.
    functions: Arc<[crate::DeclaredFunction]>,
}

/// How the host runs a function of a script another script calls (`call_function`): the module's
/// own `bayleaf_call(function)`, or `bayleaf_call_slot(slot, function)` of a module that runs many.
#[derive(Clone)]
enum CallEntry {
    Own(TypedFunc<i32, i32>),
    Slot(TypedFunc<(i32, i32), i32>),
}

/// A script `call_function` can run a function of now: where it runs, and what it declares.
struct Callee {
    store: std::sync::Weak<std::sync::Mutex<Store<HostState>>>,
    slot: usize,
    call: Option<CallEntry>,
    script_name: String,
    functions: Arc<[crate::DeclaredFunction]>,
}

/// Every running script by its object and its place there, for `call_function`; made again when
/// scripts come, go or stop (the host's `version`).
#[derive(Default)]
struct Callees(HashMap<(StableId, usize), Callee>);

impl Instance {
    /// The store it runs in, its object selected for the host functions.
    fn store(&self) -> std::sync::MutexGuard<'_, Store<HostState>> {
        let mut store = self.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        store.data_mut().select(self.slot);
        store
    }

    fn batched(&self) -> bool {
        matches!(self.calls, Calls::Batch { .. })
    }

    /// Takes its object out of a batched module (it goes, or loads again): the module drops what
    /// it kept for it, and the slot no longer runs.
    fn release(&self) {
        let Calls::Batch { detach, .. } = &self.calls else { return };
        let mut store = self.store();
        store.data_mut().running = false;
        let fuel = store.data().fuel;
        let _ = store.set_fuel(fuel);
        let _ = detach.call(&mut *store, self.slot as i32);
    }
}

/// A copy of a runtime handle: `Copy` in one runtime, `Clone` in the other, so the same code serves both.
fn handle_copy<T: Clone>(value: &T) -> T {
    value.clone()
}

/// How many stores a module that runs many objects is split across when a step's updates run in
/// stages: each object goes to the one its id picks, the same for every module, so modules on the
/// same objects line up and the stores of one module run at once. Fixed, so a game behaves the same
/// on any machine.
const SHARDS: u128 = 8;

/// The store an object of a module that runs many objects goes to when steps run in stages.
fn shard_of(object: StableId) -> usize {
    (object.as_u128() % SHARDS) as usize
}

/// A key for module bytes (within one run of the program).
fn bytes_key(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

/// All script instances of one play session.
pub struct ScriptHost {
    /// What scripts see of the scene that changes only with its structure, kept from the last step.
    layout: Option<Arc<crate::Layout>>,
    /// The tile sets of the scene's Tile Maps and the models of Mesh and Convex Colliders, so
    /// rays meet solid tiles and model shapes.
    shape_files: Arc<crate::ShapeFiles>,
    /// The project's layer names, by number.
    layer_names: Arc<[String]>,
    /// The scene's lighting, by the names in `LIGHTING_FIELDS`.
    lighting: Arc<serde_json::Value>,
    /// The gravity physics uses; zeros when no physics world runs.
    gravity: [f32; 3],
    /// The script each loaded script derives from, by their search keys (its description's `base`).
    bases: Arc<HashMap<String, String>>,
    engine: Engine,
    linker: Linker<HostState>,
    /// Modules by their bytes, so a script on many objects is compiled once.
    modules: HashMap<Vec<u8>, Module>,
    /// Scripts built into the game, by the module path they stand for (native mode).
    natives: Vec<(PathBuf, crate::NativeScript)>,
    /// How long each script's update took since they were last taken, by script name.
    /// Each script's time, by name, since the profiler last asked; kept only while it records.
    timings: Vec<(String, std::time::Duration)>,
    /// Whether to time scripts (the profiler records).
    timing: bool,
    instances: Vec<Instance>,
    faults: Vec<ScriptFault>,
    logs: Vec<LogLine>,
    requests: Vec<Request>,
    /// Messages sent and not yet delivered.
    messages: Vec<Message>,
    /// Which scripts hear which components' events.
    subscriptions: Vec<Subscription>,
    velocities: Arc<Velocities>,
    grounded: Arc<HashSet<StableId>>,
    cutscenes: Arc<HashSet<StableId>>,
    carried: Arc<Velocities>,
    navigation: Arc<crate::NavigationView>,
    splines: Arc<crate::SplineView>,
    animation: Arc<crate::AnimationView>,
    behaviour: Arc<crate::BehaviourView>,
    interface: Arc<crate::InterfaceValues>,
    input_maps: actions::SharedInput,
    state: SharedState,
    /// The project's data files, read when play started.
    data: SharedData,
    /// The game's text and its language, set before scripts load.
    text: crate::SharedText,
    /// The sound groups' volumes, set before scripts load.
    volumes: crate::SharedVolumes,
    /// The game's save slots, as scripts list them.
    slots: crate::SharedSlots,
    /// The game's content packs, as scripts read them.
    packs: crate::SharedPacks,
    /// A loaded script reads or sets component fields, so each step takes their values along.
    reads_fields: bool,
    /// Script properties set during the step, applied when it ends.
    property_writes: Vec<PropertyWrite>,
    /// The objects as scripts see them, kept from step to step; `view_mark` is where the scene's log
    /// of transform writes stood when it last caught up.
    view: Arc<WorldView>,
    view_mark: u64,
    /// Makes every view anew, as when the scene's log of changes does not reach back: what scripts
    /// see is the same either way, which tests check.
    fresh_views: bool,
    /// How many times the host read an object from the scene for the view (its transform, and its
    /// fields when scripts read them): what a step costs besides the scripts' own calls.
    objects_read: u64,
    /// The transforms scripts set during a step, until it ends.
    poses: Poses,
    /// Which places (an object and a script's place on it) have an instance, so a load looks through
    /// the instances for one to replace only when there is one.
    placed: bayleaf_core::hash::IdSet<(StableId, usize)>,
    /// The modules that run many objects, by their bytes' key and file, for more objects to join.
    /// With the shard each is (see [`SHARDS`]).
    shared: HashMap<u64, Vec<(PathBuf, usize, SharedModule)>>,
    /// Counts instances coming, going and stopping, so the step's grouping is made again only then.
    version: u64,
    groups: Groups,
    /// Whether a step's updates run in stages, on several threads where the build can (see
    /// [`ScriptHost::set_parallel`]).
    parallel: bool,
    /// Instructions each call of a script loaded from now may run ([`ScriptHost::set_fuel_per_call`]).
    fuel: u64,
    /// Scripts' drawings are kept ([`ScriptHost::set_drawing`]); off, drawing calls keep nothing.
    drawing: bool,
    /// Set by a store when one of its objects drew, so the host looks through the stores only then.
    drew: Arc<AtomicBool>,
    /// What the last step's calls drew, until the next step.
    step_drawn: Vec<Drawn>,
    /// The scripts (an object and the script's place) already said to draw past the limit.
    draw_told: HashSet<(StableId, usize)>,
    /// Scripts that drew past the limit and were not said to yet: the object and the script's name.
    draw_notices: Vec<(StableId, String)>,
    /// The instances with drawing events, as of `version`.
    drawers: (u64, Vec<usize>),
    /// Visual scripts loaded from now get trace points ([`ScriptHost::set_debugging`]).
    debugging: bool,
    /// The module files watched, with what of each ([`ScriptHost::set_debug`]).
    debug: Vec<(PathBuf, crate::DebugWatch)>,
    /// The running scripts `call_function` can call, as of `version` (see [`Callees`]).
    callees: (u64, Arc<dyn std::any::Any + Send + Sync>),
    /// Objects with scripts that were off in the world (switched off, or under an object switched
    /// off) when the host last looked: their scripts wait, and get [`crate::ACTIVATED_MESSAGE`]
    /// when they come on.
    off: HashSet<StableId>,
}

impl ScriptHost {
    /// A host whose scripts run on `engine` (see the runtime's `engine`).
    pub(crate) fn from_engine(engine: Engine) -> Self {
        let linker = make_linker(&engine);
        Self {
            engine,
            linker,
            layout: None,
            shape_files: Arc::default(),
            layer_names: Arc::from(default_layer_names()),
            lighting: Arc::default(),
            gravity: [0.0; 3],
            bases: Arc::default(),
            modules: HashMap::new(),
            natives: Vec::new(),
            timings: Vec::new(),
            timing: false,
            instances: Vec::new(),
            faults: Vec::new(),
            logs: Vec::new(),
            requests: Vec::new(),
            messages: Vec::new(),
            subscriptions: Vec::new(),
            off: HashSet::new(),
            velocities: Arc::new(Velocities::new()),
            grounded: Arc::new(HashSet::new()),
            cutscenes: Arc::new(HashSet::new()),
            carried: Arc::new(Velocities::new()),
            navigation: Arc::default(),
            splines: Arc::default(),
            animation: Arc::new(crate::AnimationView::default()),
            behaviour: Arc::new(crate::BehaviourView::default()),
            interface: Arc::new(crate::InterfaceValues::new()),
            input_maps: actions::SharedInput::default(),
            state: SharedState::default(),
            data: SharedData::default(),
            text: crate::SharedText::default(),
            volumes: crate::SharedVolumes::default(),
            slots: crate::SharedSlots::default(),
            packs: crate::SharedPacks::default(),
            reads_fields: false,
            property_writes: Vec::new(),
            view: Arc::default(),
            view_mark: 0,
            fresh_views: false,
            objects_read: 0,
            poses: Poses::default(),
            placed: Default::default(),
            shared: HashMap::new(),
            version: 0,
            groups: Groups::default(),
            parallel: false,
            fuel: FUEL_PER_CALL,
            drawing: false,
            drew: Arc::new(AtomicBool::new(false)),
            step_drawn: Vec::new(),
            draw_told: HashSet::new(),
            draw_notices: Vec::new(),
            drawers: (u64::MAX, Vec::new()),
            debugging: false,
            debug: Vec::new(),
            callees: (u64::MAX, Arc::new(Callees::default())),
        }
    }

    /// The running scripts `call_function` can call, listed again when scripts came, went or stopped.
    fn callees(&mut self) -> Arc<dyn std::any::Any + Send + Sync> {
        if self.callees.0 != self.version {
            let mut list = Callees::default();
            for entry in self.instances.iter().filter(|i| !i.stopped) {
                let callee = Callee {
                    store: Arc::downgrade(&entry.store),
                    slot: entry.slot,
                    call: entry.call.clone(),
                    script_name: entry.script_name.clone(),
                    functions: Arc::clone(&entry.functions),
                };
                list.0.insert((entry.object, entry.index), callee);
            }
            self.callees = (self.version, Arc::new(list));
        }
        Arc::clone(&self.callees.1)
    }

    /// Whether visual scripts loaded from now get trace points, which [`ScriptHost::set_debug`]
    /// turns on for the files it watches (see `visual::compile_traced`). Off unless set: the
    /// editor's play mode sets it, exported games and the player do not.
    pub fn set_debugging(&mut self, on: bool) {
        self.debugging = on;
    }

    /// Watches these module files (as their scripts were loaded) and no others: each module of one
    /// with trace points tells its store what it does, kept for [`ScriptHost::take_debug`].
    pub fn set_debug(&mut self, watches: Vec<(PathBuf, crate::DebugWatch)>) {
        self.debug = watches;
        for place in 0..self.instances.len() {
            self.apply_debug(place);
        }
    }

    /// Turns the trace points of instance `place` on or off as [`ScriptHost::set_debug`] last said.
    fn apply_debug(&self, place: usize) {
        let Some(entry) = self.instances.get(place) else { return };
        let watch = self.debug.iter().find(|(path, _)| *path == entry.path).map(|(_, watch)| watch.clone());
        let mut store = entry.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(global) = entry.module.get_global(&mut *store, "bayleaf_debug") {
            let _ = global.set(&mut *store, rt::Val::I32(i32::from(watch.is_some())));
        }
        let state = store.data_mut();
        match (watch, state.debug.as_deref_mut()) {
            (Some(watch), Some(record)) => record.watch = watch,
            (Some(watch), None) => state.debug = Some(Box::new(crate::DebugRecord::new(entry.path.clone(), watch))),
            (None, _) => state.debug = None,
        }
    }

    /// What the watched files' scripts did since this was last asked, each store's in the order
    /// it happened.
    pub fn take_debug(&mut self) -> Vec<crate::DebugEvent> {
        let mut out = Vec::new();
        if self.debug.is_empty() {
            return out;
        }
        for entry in self.instances.iter().filter(|i| self.debug.iter().any(|(path, _)| *path == i.path)) {
            let mut store = entry.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(record) = store.data_mut().debug.as_deref_mut() {
                out.append(&mut record.events);
                record.hit.clear();
            }
        }
        out
    }

    /// The objects whose scripts load the module file `path` and still run, in load order.
    pub fn objects_running(&self, path: &Path) -> Vec<StableId> {
        let mut objects: Vec<StableId> = Vec::new();
        for entry in self.instances.iter().filter(|i| !i.stopped && i.path == path) {
            if !objects.contains(&entry.object) {
                objects.push(entry.object);
            }
        }
        objects
    }

    /// Whether the module file `path` was loaded with trace points (a visual script loaded while
    /// [`ScriptHost::set_debugging`] was on).
    pub fn traced(&self, path: &Path) -> bool {
        self.instances.iter().filter(|i| i.path == path).any(|entry| {
            let mut store = entry.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            entry.module.get_global(&mut *store, "bayleaf_debug").is_some()
        })
    }

    /// Runs the modules at these paths (relative to the game, `scripts/mover.wasm`) as the native
    /// scripts built into the game instead.
    pub(crate) fn set_natives(&mut self, natives: Vec<(PathBuf, crate::NativeScript)>) {
        self.natives = natives;
    }

    /// Loads every script of every object. Module paths are relative to `base_dir`. Problems are
    /// recorded as faults; the other scripts still load.
    pub fn load_scene(&mut self, scene: &mut Scene, base_dir: &Path, time: f64, input: &Arc<Input>) {
        let objects: Vec<StableId> = scene.world_matrices().into_iter().map(|(id, _)| id).collect();
        let mut ready = HashMap::new();
        for object in objects {
            let scripts = scene.get::<Scripts>(object).cloned().unwrap_or_default();
            for (index, script) in scripts.0.iter().enumerate() {
                let path = base_dir.join(&script.module);
                if let Err(error) = self.instantiate_file(object, index, &path, script, scene, time, input, &mut ready) {
                    self.faults.push(ScriptFault { object, script: script.display_name(), error });
                }
            }
        }
        // Every script of the scene is loaded before any starts.
        for (object, index, error) in self.run_starts(scene, time, input) {
            let script = scene.get::<Scripts>(object).and_then(|s| s.0.get(index).map(ScriptRef::display_name)).unwrap_or_default();
            self.faults.push(ScriptFault { object, script, error });
        }
    }

    /// Loads several module files (the scripts of a placed prefab), then runs their inits and
    /// starts together, as `load_scene` does. Returns the scripts that could not load or start.
    pub fn load_files(
        &mut self,
        scripts: &[(StableId, usize, PathBuf, ScriptRef)],
        scene: &mut Scene,
        time: f64,
        input: &Arc<Input>,
    ) -> Vec<(StableId, usize, ScriptError)> {
        let mut failed = Vec::new();
        let mut ready = HashMap::new();
        for (object, index, path, script) in scripts {
            if let Err(error) = self.instantiate_file(*object, *index, path, script, scene, time, input, &mut ready) {
                failed.push((*object, *index, error));
            }
        }
        failed.extend(self.run_starts(scene, time, input));
        failed
    }

    /// Loads one module file as script `index` of `object` and runs its `bayleaf_start`.
    #[allow(clippy::too_many_arguments)]
    pub fn load_file(
        &mut self,
        object: StableId,
        index: usize,
        path: &Path,
        script: &ScriptRef,
        scene: &mut Scene,
        time: f64,
        input: &Arc<Input>,
    ) -> Result<(), ScriptError> {
        let bytes = module_bytes_with(path, self.debugging)?;
        let modified = bayleaf_core::files::modified(path);
        self.load_bytes(object, index, path, modified, &bytes, script, scene, time, input)
    }

    /// Loads one module file without running its `bayleaf_start` (see `run_starts`). `ready` keeps
    /// each file as made ready, so many objects with the same script read and compile it once.
    #[allow(clippy::too_many_arguments)]
    fn instantiate_file(
        &mut self,
        object: StableId,
        index: usize,
        path: &Path,
        script: &ScriptRef,
        scene: &Scene,
        time: f64,
        input: &Arc<Input>,
        ready: &mut HashMap<PathBuf, Ready>,
    ) -> Result<(), ScriptError> {
        if !ready.contains_key(path) {
            let bytes = module_bytes_with(path, self.debugging)?;
            let made = self.prepare(path, bayleaf_core::files::modified(path), &bytes)?;
            ready.insert(path.to_path_buf(), made);
        }
        let Some(made) = ready.get(path) else { return Ok(()) };
        self.instantiate_ready(object, index, path, made, script, scene, time, input)
    }

    /// The properties a module declares, with their defaults, in declaration order. Runs no script
    /// code but `bayleaf_describe`; a module without it declares nothing.
    pub fn describe(&self, name: &str, bytes: &[u8]) -> Result<Vec<DeclaredProperty>, ScriptError> {
        self.describe_all(name, bytes).map(|d| d.properties)
    }

    /// What a module says about itself: its properties and where Add Component lists it.
    pub fn describe_all(&self, name: &str, bytes: &[u8]) -> Result<Description, ScriptError> {
        let module = Module::new(&self.engine, bytes).map_err(|e| ScriptError::Invalid(name.to_owned(), e.to_string()))?;
        let mut store = Store::new(&self.engine, HostState::new(StableId::from_u128(0), [0.0; 9], BTreeMap::new(), 0.0, &Arc::new(Input::default()), limits()));
        store.limiter(|state| &mut state.limits);
        store.data_mut().fuel = self.fuel;
        store.set_fuel(self.fuel).map_err(|e| ScriptError::Trapped { module: name.to_owned(), message: trap_message(&e) })?;
        let instance =
            instantiate(&self.linker, &mut store, &module).map_err(|e| ScriptError::Trapped { module: name.to_owned(), message: trap_message(&e) })?;
        describe_instance(&mut store, &instance, name)
    }

    /// Loads a module from memory and runs its `bayleaf_start`; `path` names it in messages and for
    /// hot reload.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn load_bytes(
        &mut self,
        object: StableId,
        index: usize,
        path: &Path,
        modified: Option<SystemTime>,
        bytes: &[u8],
        script: &ScriptRef,
        scene: &mut Scene,
        time: f64,
        input: &Arc<Input>,
    ) -> Result<(), ScriptError> {
        self.instantiate(object, index, path, modified, bytes, script, scene, time, input)?;
        let mut result = Ok(());
        for (o, i, error) in self.run_starts(scene, time, input) {
            if (o, i) == (object, index) {
                result = Err(error);
            } else {
                let script = self.instances.iter().find(|e| e.object == o && e.index == i).map(|e| e.script_name.clone()).unwrap_or_default();
                self.faults.push(ScriptFault { object: o, script, error });
            }
        }
        result
    }

    /// Loads a module from memory without running its `bayleaf_start`.
    #[allow(clippy::too_many_arguments)]
    fn instantiate(
        &mut self,
        object: StableId,
        index: usize,
        path: &Path,
        modified: Option<SystemTime>,
        bytes: &[u8],
        script: &ScriptRef,
        scene: &Scene,
        time: f64,
        input: &Arc<Input>,
    ) -> Result<(), ScriptError> {
        let ready = self.prepare(path, modified, bytes)?;
        self.instantiate_ready(object, index, path, &ready, script, scene, time, input)
    }

    /// Makes a module ready to load on objects: compiled (once for the same bytes), with what the
    /// host asks of it each time it loads. Loading a scene does this once per file, not per object.
    fn prepare(&mut self, path: &Path, modified: Option<SystemTime>, bytes: &[u8]) -> Result<Ready, ScriptError> {
        let module_name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        // A script built into the game runs natively behind the trampoline module.
        let native = crate::native::find(&self.natives, path);
        let bytes = match native {
            Some(_) => crate::native::trampoline().map_err(|e| ScriptError::Invalid(module_name.clone(), e))?,
            None => bytes,
        };
        let module = match self.modules.get(bytes) {
            Some(module) => module.clone(),
            None => {
                let module = Module::new(&self.engine, bytes).map_err(|e| ScriptError::Invalid(module_name.clone(), e.to_string()))?;
                self.modules.insert(bytes.to_vec(), module.clone());
                module
            }
        };
        self.reads_fields |= module.imports().any(|i| matches!(i.name(), "component_get" | "component_set"));
        // A module that runs many objects in one instance: every object of the same file shares it.
        let batched = native.is_none() && module.exports().any(|e| e.name() == "bayleaf_update_all");
        // A module that calls other scripts' functions runs alone when a step runs on several threads,
        // so the scripts it calls are not running at the same time. A native script says so itself.
        let calls_others = native.is_none() && module.imports().any(|i| i.module() == "bayleaf" && i.name() == "call_function");
        Ok(Ready { module_name, native, module, key: bytes_key(bytes), batched, calls_others, modified })
    }

    /// Loads a module made ready as script `index` of `object`, without running its `bayleaf_start`.
    #[allow(clippy::too_many_arguments)]
    fn instantiate_ready(
        &mut self,
        object: StableId,
        index: usize,
        path: &Path,
        ready: &Ready,
        script: &ScriptRef,
        scene: &Scene,
        time: f64,
        input: &Arc<Input>,
    ) -> Result<(), ScriptError> {
        let Ready { module_name, native, module, key, batched, calls_others, modified } = ready.clone();
        // Replace an earlier instance in the same place (hot reload).
        if self.placed.contains(&(object, index)) {
            for gone in self.instances.iter().filter(|i| i.object == object && i.index == index) {
                gone.release();
            }
            self.instances.retain(|i| !(i.object == object && i.index == index));
        }
        self.version += 1;
        // With steps in stages, the module's objects are split by their ids across stores of their
        // own, unless the script runs alone. A module that calls other scripts' functions gives each
        // object a store of its own, so its objects can call each other's functions.
        let files = if batched && !calls_others { self.shared.get(&key) } else { None };
        let alone = files.and_then(|files| files.iter().find(|(file, _, _)| file == path)).map(|(_, _, module)| module.description.alone);
        let shard = if self.parallel && alone != Some(true) { shard_of(object) } else { 0 };
        let shared = files.and_then(|files| files.iter().find(|(file, s, _)| file == path && *s == shard)).map(|(_, _, module)| module);
        let (store, slot, instance, description) = match shared {
            Some(other) => {
                let store = Arc::clone(&other.store);
                let slot = {
                    let mut locked = store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let own =
                        crate::Own { object, index, transform: read_transform(scene, object), position: read_position(scene, object), ..Default::default() };
                    locked.data_mut().add_slot(own)
                };
                (store, slot, handle_copy(&other.module), Arc::clone(&other.description))
            }
            None => {
                let (store, instance, mut description) = self.new_store(object, index, &module, &module_name, native, scene, time, input)?;
                description.alone |= calls_others;
                let (store, description) = (Arc::new(std::sync::Mutex::new(store)), Arc::new(description));
                if batched && !calls_others {
                    let module = SharedModule { store: Arc::clone(&store), module: handle_copy(&instance), description: Arc::clone(&description) };
                    let shard = if description.alone { 0 } else { shard };
                    self.shared.entry(key).or_default().push((path.to_path_buf(), shard, module));
                }
                (store, 0, instance, description)
            }
        };
        let mut locked = store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        locked.data_mut().store_key = Arc::as_ptr(&store) as usize;
        locked.data_mut().select(slot);
        // Declared defaults, overridden by the values saved in the scene that fit the declared type.
        // A saved value the script does not declare is still there to read, typed by its shape.
        // A list or map (a property, or a visual script's variable) is kept apart: it fills that
        // list or map the first time the script uses it.
        let (single, shaped): (Vec<_>, Vec<_>) = description.properties.iter().cloned().partition(|p| p.shape == PropertyShape::Single);
        let mut properties: Properties = single.into_iter().map(|p| (p.name, (p.ty, p.default))).collect();
        let mut seeds: HashMap<String, DeclaredProperty> = shaped.into_iter().chain(description.kept.iter().cloned()).map(|p| (p.name.clone(), p)).collect();
        for (name, value) in &script.properties {
            if let Some(seed) = seeds.get_mut(name) {
                if seed.accepts(value) {
                    seed.default = value.clone();
                }
                continue;
            }
            match properties.get_mut(name) {
                Some((ty, slot)) if value.fits(*ty) => *slot = value.clone(),
                Some(_) => {}
                None => {
                    properties.insert(name.clone(), (value.shape_type(), value.clone()));
                }
            }
        }
        locked.data_mut().properties = properties;
        locked.data_mut().seeds = seeds;
        let trapped = |module: &str, e: Error| ScriptError::Trapped { module: module.to_owned(), message: trap_message(&e) };
        let (calls, init, start, call) = if batched {
            let func = |locked: &mut Store<HostState>, name: &str| {
                instance
                    .get_typed_func::<i32, ()>(&mut *locked, name)
                    .map_err(|_| ScriptError::Invalid(module_name.clone(), format!("it runs many objects but has no {name} export")))
            };
            let attach = func(&mut locked, "bayleaf_attach")?;
            let detach = func(&mut locked, "bayleaf_detach")?;
            let update_all = instance
                .get_typed_func::<f32, ()>(&mut *locked, "bayleaf_update_all")
                .map_err(|_| ScriptError::Invalid(module_name.clone(), "its bayleaf_update_all is not (f32)".to_owned()))?;
            let on_message = instance.get_typed_func::<(i32, f32), ()>(&mut *locked, "bayleaf_message_slot").ok();
            let init = instance.get_typed_func::<i32, ()>(&mut *locked, "bayleaf_init_slot").ok().map(Phase::Slot);
            let start = instance.get_typed_func::<i32, ()>(&mut *locked, "bayleaf_start_slot").ok().map(Phase::Slot);
            let fuel = locked.data().fuel;
            locked.set_fuel(fuel).map_err(|e| trapped(&module_name, e))?;
            attach.call(&mut *locked, slot as i32).map_err(|e| trapped(&module_name, e))?;
            let call = instance.get_typed_func::<(i32, i32), i32>(&mut *locked, "bayleaf_call_slot").ok().map(CallEntry::Slot);
            (Calls::Batch { update_all, on_message, detach }, init, start, call)
        } else {
            let update = instance.get_typed_func::<f32, ()>(&mut *locked, "bayleaf_update").ok();
            let on_message = instance.get_typed_func::<f32, ()>(&mut *locked, "bayleaf_message").ok();
            let init = instance.get_typed_func::<(), ()>(&mut *locked, "bayleaf_init").ok().map(Phase::Own);
            let start = instance.get_typed_func::<(), ()>(&mut *locked, "bayleaf_start").ok().map(Phase::Own);
            let call = instance.get_typed_func::<i32, i32>(&mut *locked, "bayleaf_call").ok().map(CallEntry::Own);
            (Calls::Own { update, on_message }, init, start, call)
        };
        // The drawing events, only when the script says it draws: no call at all for the others.
        let drawing_call = |locked: &mut Store<HostState>, on: bool, name: &str| -> Option<Phase> {
            if !on {
                None
            } else if batched {
                instance.get_typed_func::<i32, ()>(&mut *locked, &format!("{name}_slot")).ok().map(Phase::Slot)
            } else {
                instance.get_typed_func::<(), ()>(&mut *locked, name).ok().map(Phase::Own)
            }
        };
        let draw = drawing_call(&mut locked, description.draw, "bayleaf_draw");
        let draw_selected = drawing_call(&mut locked, description.draw_selected, "bayleaf_draw_selected");
        drop(locked);
        let script_name = script.display_name();
        if let Some(base) = &description.base {
            Arc::make_mut(&mut self.bases).insert(crate::kind_key(&script_name), crate::kind_key(base));
        }
        self.instances.push(Instance {
            call,
            functions: description.functions.clone().into(),
            object,
            index,
            script_name,
            path: path.to_path_buf(),
            module_name,
            modified,
            store,
            slot,
            module: instance,
            calls,
            stopped: false,
            pending_init: init,
            pending_start: start,
            view_index: 0,
            view_structure: u64::MAX,
            alone: description.alone,
            draw,
            draw_selected,
        });
        self.placed.insert((object, index));
        self.version += 1;
        if !self.debug.is_empty() {
            self.apply_debug(self.instances.len() - 1);
        }
        Ok(())
    }

    /// A store of its own for a module's first object: the instance made, its ABI checked, what it
    /// declares.
    #[allow(clippy::too_many_arguments)]
    fn new_store(
        &self,
        object: StableId,
        index: usize,
        module: &Module,
        module_name: &str,
        native: Option<crate::NativeScript>,
        scene: &Scene,
        time: f64,
        input: &Arc<Input>,
    ) -> Result<(Store<HostState>, rt::Instance, Description), ScriptError> {
        let mut state = HostState::new(object, read_transform(scene, object), Properties::new(), time, input, limits());
        state.position = read_position(scene, object);
        state.index = index;
        state.state = Arc::clone(&self.state);
        state.input_maps = Arc::clone(&self.input_maps);
        state.data = Arc::clone(&self.data);
        state.text = Arc::clone(&self.text);
        state.volumes = Arc::clone(&self.volumes);
        state.slots = Arc::clone(&self.slots);
        state.packs = Arc::clone(&self.packs);
        state.fuel = self.fuel;
        state.draw.on = self.drawing;
        state.draw.drew = Arc::clone(&self.drew);
        // The world view comes before each call (init, start, every step), so a script just loaded
        // keeps none: loading stays linear in the scene, not objects times scripts.
        state.world = Arc::default();
        let mut store = Store::new(&self.engine, state);
        store.limiter(|state| &mut state.limits);
        let trapped = |e: Error| ScriptError::Trapped { module: module_name.to_owned(), message: trap_message(&e) };
        store.set_fuel(self.fuel).map_err(trapped)?;
        let instance = instantiate(&self.linker, &mut store, module).map_err(trapped)?;
        store.data_mut().native = native.map(|script| script.create());
        let abi = instance
            .get_typed_func::<(), i32>(&mut store, "bayleaf_abi")
            .map_err(|_| ScriptError::Invalid(module_name.to_owned(), "it has no bayleaf_abi export".to_owned()))?;
        let found = abi.call(&mut store, ()).map_err(trapped)?;
        if found != ABI_VERSION {
            return Err(ScriptError::AbiMismatch { module: module_name.to_owned(), found, expected: ABI_VERSION });
        }
        if instance.get_export(&mut store, "memory").and_then(rt::Extern::into_memory).is_none() {
            return Err(ScriptError::Invalid(module_name.to_owned(), "it exports no memory".to_owned()));
        }
        let description = describe_instance(&mut store, &instance, module_name)?;
        Ok((store, instance, description))
    }

    /// Runs `bayleaf_init` of every script loaded and not initialised yet, then `bayleaf_start` of
    /// every script not started yet, each phase in load order and seeing all loaded scripts as the
    /// phase began. Returns the scripts whose init or start failed (they are stopped).
    fn run_starts(&mut self, scene: &mut Scene, time: f64, input: &Arc<Input>) -> Vec<(StableId, usize, ScriptError)> {
        let mut failed = self.run_phase(scene, time, input, |entry| entry.pending_init.take());
        failed.extend(self.run_phase(scene, time, input, |entry| entry.pending_start.take()));
        failed
    }

    /// Runs the function `take` hands out for each running script.
    fn run_phase(
        &mut self,
        scene: &mut Scene,
        time: f64,
        input: &Arc<Input>,
        take: impl Fn(&mut Instance) -> Option<Phase>,
    ) -> Vec<(StableId, usize, ScriptError)> {
        let world = self.world_view(scene);
        let callees = self.callees();
        let mut failed = Vec::new();
        let mut logs = Vec::new();
        for entry in self.instances.iter_mut().filter(|e| !e.stopped) {
            // The scripts of an object that is off wait to init and start until it comes on.
            if !world.is_on(entry.object) {
                self.off.insert(entry.object);
                continue;
            }
            let Some(phase) = take(entry) else { continue };
            let mut store = entry.store();
            {
                let state = store.data_mut();
                state.callees = Some(Arc::clone(&callees));
                state.world = Arc::clone(&world);
                state.transform = read_transform(scene, entry.object);
                state.position = read_position(scene, entry.object);
                state.transform_changed = false;
                state.time = time;
                state.input = Arc::clone(input);
            }
            let result = call(&mut store, &entry.module_name, 1, |store| match &phase {
                Phase::Own(start) => start.call(store, ()),
                Phase::Slot(start) => start.call(store, entry.slot as i32),
            });
            drain_logs(&mut store, &entry.script_name, &mut logs);
            after_call(scene, &mut store, &mut self.requests, &mut self.messages, &mut self.property_writes);
            release_view(store.data_mut());
            if let Err(error) = result {
                store.data_mut().running = false;
                drop(store);
                entry.stopped = true;
                self.version += 1;
                failed.push((entry.object, entry.index, error));
            }
        }
        self.push_logs(logs);
        self.apply_property_writes();
        failed
    }

    /// Runs every running script's update and writes changed transforms back: `bayleaf_update(dt)`
    /// once per object for a module of its own, `bayleaf_update_all(dt)` once for all the objects of
    /// a module that runs many.
    pub fn update(&mut self, scene: &mut Scene, dt: f32, time: f64, input: &Arc<Input>) {
        // A step's drawings last until the next step.
        self.sweep_drawings(false);
        self.step_drawn.clear();
        self.follow_switches(scene, time, input);
        // Every script sees the objects as the step began; what scripts set during it goes to the
        // poses, which later scripts of the step read, and reaches the scene once per object.
        let world = self.world_view(scene);
        let Some(layout) = world.layout.clone() else { return };
        self.poses.fit(layout.ids.len());
        if !self.groups.fits(self.version, layout.structure) {
            self.regroup(&layout);
        }
        // Taken out while the scripts run; a script that stops changes `version`, and the next step
        // groups again.
        let groups = std::mem::take(&mut self.groups);
        let callees = self.callees();
        let shared = Shares {
            callees: &callees,
            world: &world,
            time,
            input,
            velocities: &self.velocities,
            grounded: &self.grounded,
            cutscenes: &self.cutscenes,
            carried: &self.carried,
            navigation: &self.navigation,
            splines: &self.splines,
            animation: &self.animation,
            behaviour: &self.behaviour,
            interface: &self.interface,
            input_maps: &self.input_maps,
            state: &self.state,
        };
        let run = Run { shares: &shared, world: &world, layout: &layout, instances: &self.instances, dt, timing: self.timing };
        let mut done = Done {
            poses: &mut self.poses,
            requests: &mut self.requests,
            messages: &mut self.messages,
            property_writes: &mut self.property_writes,
            timings: &mut self.timings,
            state: &self.state,
            input_maps: &self.input_maps,
            faults: Vec::new(),
            logs: Vec::new(),
            stopped: Vec::new(),
        };
        let parallel = self.parallel;
        // Modules of their own first, then modules that run many objects, each in load order.
        run_plan(&run, &mut done, &groups.own_plan, groups.own.len(), parallel, &|run, i, poses, local, defer, out| {
            run.own(groups.own[i], poses, local, defer, out);
        });
        run_plan(&run, &mut done, &groups.batch_plan, groups.batches.len(), parallel, &|run, i, poses, local, defer, out| {
            run.batch(&groups.batches[i], poses, local, defer, out);
        });
        let Done { faults, logs, stopped, .. } = done;
        if parallel {
            // Calls in stages kept the view, so as not to all change its count at once; the host
            // changes it in place next, which needs it back.
            for &place in &groups.own {
                release_view(self.instances[place].store().data_mut());
            }
            for batch in &groups.batches {
                release_view(batch.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner).data_mut());
            }
        }
        for &place in &stopped {
            self.instances[place].stopped = true;
        }
        if !stopped.is_empty() {
            self.version += 1;
        }
        self.groups = groups;
        drop(world);
        self.write_poses(scene);
        self.faults.extend(faults);
        self.push_logs(logs);
        self.apply_property_writes();
        self.deliver(scene, time, input);
        self.apply_property_writes();
    }

    /// Follows objects coming on and going off in the world since the host last looked: the scripts
    /// of one that came on run the init and start they waited for, then get
    /// [`crate::ACTIVATED_MESSAGE`]; those of one that went off get [`crate::DEACTIVATED_MESSAGE`]
    /// and then nothing until it comes on again.
    fn follow_switches(&mut self, scene: &mut Scene, time: f64, input: &Arc<Input>) {
        let world = self.world_view(scene);
        let mut objects: Vec<StableId> = self.instances.iter().filter(|i| !i.stopped).map(|i| i.object).collect();
        objects.sort_unstable();
        objects.dedup();
        let (mut came_on, mut went_off) = (Vec::new(), Vec::new());
        for object in objects {
            let on = world.is_on(object);
            if on && self.off.remove(&object) {
                came_on.push(object);
            } else if !on && self.off.insert(object) {
                went_off.push(object);
            }
        }
        drop(world);
        // What is gone stops being followed.
        self.off.retain(|object| scene.contains(*object));
        if came_on.is_empty() && went_off.is_empty() {
            return;
        }
        if !came_on.is_empty() {
            for (object, index, error) in self.run_starts(scene, time, input) {
                let script = scene.get::<Scripts>(object).and_then(|s| s.0.get(index).map(ScriptRef::display_name)).unwrap_or_default();
                self.faults.push(ScriptFault { object, script, error });
            }
        }
        let say = |object: StableId, name: &str, to_off: bool| Message {
            to: Some(object),
            name: name.to_owned(),
            value: 0.0,
            args: Arc::from([]),
            script: None,
            from: None,
            to_off,
        };
        // Messages waiting for after this step keep waiting; these go now, before the updates.
        let waiting = std::mem::take(&mut self.messages);
        self.messages.extend(went_off.into_iter().map(|o| say(o, crate::DEACTIVATED_MESSAGE, true)));
        self.messages.extend(came_on.into_iter().map(|o| say(o, crate::ACTIVATED_MESSAGE, false)));
        self.deliver(scene, time, input);
        let answers = std::mem::replace(&mut self.messages, waiting);
        self.messages.extend(answers);
    }

    /// How many instructions each call of the scripts loaded from now on may run before it is
    /// stopped, kept between [`MIN_FUEL_PER_CALL`] and [`MAX_FUEL_PER_CALL`]; [`FUEL_PER_CALL`]
    /// unless set. A module that runs many objects gets this much for each of them a step. The
    /// limit kept is the answer.
    pub fn set_fuel_per_call(&mut self, fuel: u64) -> u64 {
        self.fuel = fuel.clamp(MIN_FUEL_PER_CALL, MAX_FUEL_PER_CALL);
        self.fuel
    }

    /// Runs the step's updates in stages that may run on several threads (true), or in turn (false,
    /// the default). A game gives the same results either way it is built: without a thread pool
    /// (the `parallel` feature, never on WebAssembly) the stages run on this thread. The answer is
    /// whether they run on several.
    pub fn set_parallel(&mut self, on: bool) -> bool {
        self.parallel = on;
        on && PARALLEL_AVAILABLE
    }

    /// Sorts the running instances for the step: those with a module of their own, and for each
    /// module that runs many objects, its objects with their slots and places in the view. Kept
    /// until an instance comes, goes or stops, or the scene's structure changes. With them, how they
    /// run on several threads.
    fn regroup(&mut self, layout: &crate::Layout) {
        let mut groups = Groups { made: Some((self.version, layout.structure)), ..Groups::default() };
        for (place, entry) in self.instances.iter_mut().enumerate().filter(|(_, i)| !i.stopped) {
            // Where its object is in the view; an object that is gone stops its scripts.
            if entry.view_structure != layout.structure {
                let Some(index) = layout.index.get(&entry.object) else {
                    entry.stopped = true;
                    if entry.batched() {
                        entry.store().data_mut().running = false;
                    }
                    continue;
                };
                entry.view_index = *index;
                entry.view_structure = layout.structure;
            }
            // An object off in the world does not update.
            if !layout.on.get(entry.view_index).copied().unwrap_or(true) {
                continue;
            }
            match &entry.calls {
                Calls::Own { update: Some(_), .. } => groups.own.push(place),
                Calls::Own { update: None, .. } => {}
                Calls::Batch { update_all, .. } => {
                    let at = groups.batches.iter().position(|b| Arc::ptr_eq(&b.store, &entry.store)).unwrap_or_else(|| {
                        groups.batches.push(Batch {
                            store: Arc::clone(&entry.store),
                            update_all: handle_copy(update_all),
                            places: Vec::new(),
                            slots: Vec::new(),
                            views: Vec::new(),
                            place_of: Vec::new(),
                        });
                        groups.batches.len() - 1
                    });
                    let batch = &mut groups.batches[at];
                    batch.places.push(place);
                    batch.slots.push(entry.slot as u32);
                    batch.views.push(entry.view_index as u32);
                    if batch.place_of.len() <= entry.slot {
                        batch.place_of.resize(entry.slot + 1, u32::MAX);
                    }
                    batch.place_of[entry.slot] = place as u32;
                }
            }
        }
        let instances = &self.instances;
        groups.own_plan = Plan::of(groups.own.iter().map(|&place| (instances[place].alone, vec![instances[place].object])));
        groups.batch_plan = Plan::of(groups.batches.iter().map(|batch| {
            let alone = batch.places.iter().any(|&p| instances[p].alone);
            (alone, batch.places.iter().map(|&p| instances[p].object).collect())
        }));
        self.groups = groups;
    }

    /// The view of the objects for a call: the one kept from the last, with what changed since read
    /// again: the objects that moved, and when the scene's structure changed (any component but a
    /// transform changes it), the objects whose components changed, came or went, as the scene's
    /// log of changes says (with, when scripts read component fields, those objects' fields and
    /// every script's properties). A new one when the scene no longer remembers that far back or
    /// the kept view lacks the fields scripts now read. So a step reads the objects that changed,
    /// not every object, and sees what a new view would show.
    fn world_view(&mut self, scene: &Scene) -> Arc<WorldView> {
        let mut values = self.script_values();
        if !self.follow_changes(scene, &mut values) {
            self.objects_read += scene.object_count() as u64;
            if self.fresh_views {
                self.layout = None;
            }
            let mut view = WorldView::of(scene, values, &mut self.layout, &self.shape_files);
            view.layer_names = Arc::clone(&self.layer_names);
            view.lighting = Arc::clone(&self.lighting);
            view.gravity = self.gravity;
            self.view = Arc::new(view);
        }
        if !Arc::ptr_eq(&self.view.bases, &self.bases) {
            Arc::make_mut(&mut self.view).bases = Arc::clone(&self.bases);
        }
        self.view_mark = scene.transform_mark();
        Arc::clone(&self.view)
    }

    /// Brings the kept view up to date with what changed since it was made; false when it cannot,
    /// and a new one is made.
    fn follow_changes(&mut self, scene: &Scene, values: &mut Option<HashMap<StableId, Vec<ScriptValues>>>) -> bool {
        if self.fresh_views || (values.is_some() && !self.view.has_fields()) {
            return false;
        }
        let (Some(moved), Some(kept)) = (scene.transforms_written_since(self.view_mark), self.view.layout.as_ref()) else { return false };
        let same = kept.structure == scene.structure() && kept.ids.len() == scene.object_count();
        // The host keeps the view's layout, to bring it up to date by the objects the scene says changed.
        let followed = same || (scene.changed_since(kept.mark).is_some() && self.layout.as_ref().is_some_and(|l| Arc::ptr_eq(l, kept)));
        if !followed {
            return false;
        }
        if same && moved.is_empty() && values.is_none() && self.view.stale.is_empty() {
            return true;
        }
        let view = Arc::make_mut(&mut self.view);
        if !same {
            view.settle();
            // Let go of the view's layout, so the one kept is brought up to date in place.
            view.layout = None;
            let (layout, refreshed) = crate::Layout::current(scene, &mut self.layout, &self.shape_files);
            let read = match refreshed {
                Some(crate::Refreshed::Places(places)) => {
                    view.layout = Some(layout);
                    places
                }
                Some(crate::Refreshed::Order(from, read)) => {
                    view.reorder(layout, &from);
                    read
                }
                None => {
                    self.layout = None;
                    return false;
                }
            };
            for index in read {
                view.read(scene, index);
                self.objects_read += 1;
            }
        }
        if let Some(layout) = view.layout.clone() {
            for id in moved {
                if let Some(index) = layout.index.get(id) {
                    view.read(scene, *index);
                    self.objects_read += 1;
                }
            }
        }
        if let Some(values) = values.take() {
            view.scripts = values;
        }
        view.settle();
        true
    }

    /// Writes the transforms scripts set this step to the scene, each object once, and keeps them in
    /// the view for the next.
    fn write_poses(&mut self, scene: &mut Scene) {
        if self.poses.order.is_empty() {
            return;
        }
        // Anything else that moved since the view was made comes first, so it is not lost.
        drop(self.world_view(scene));
        let view = Arc::make_mut(&mut self.view);
        let Some(layout) = view.layout.clone() else { return };
        for index in std::mem::take(&mut self.poses.order) {
            let (values, position) = (self.poses.values[index], self.poses.positions[index]);
            self.poses.set[index] = false;
            // The host functions already refused non-finite numbers.
            if layout.objects.get(index).and_then(|o| o.key).is_some_and(|key| scene.set_transform(key, transform_from(&values, position))) {
                view.set(index, values, position);
                view.read_fields(scene, index);
            }
        }
        self.view_mark = scene.transform_mark();
    }

    /// Each script's properties, by object, when scripts read or set component fields.
    fn script_values(&self) -> Option<HashMap<StableId, Vec<ScriptValues>>> {
        if !self.reads_fields {
            return None;
        }
        let mut out: HashMap<StableId, Vec<ScriptValues>> = HashMap::new();
        for entry in self.instances.iter().filter(|i| !i.stopped) {
            let values = ScriptValues { keys: script_keys(&entry.script_name, &entry.path), properties: entry.store().data().properties.clone() };
            out.entry(entry.object).or_default().push(values);
        }
        Some(out)
    }

    /// Sets the script properties scripts asked for: on every script of the object with that name
    /// that declares the property.
    fn apply_property_writes(&mut self) {
        for write in std::mem::take(&mut self.property_writes) {
            let bases = Arc::clone(&self.bases);
            let answers = |i: &Instance| script_keys(&i.script_name, &i.path).iter().any(|k| crate::is_or_derives(&bases, k, &write.key));
            for entry in self.instances.iter_mut().filter(|i| i.object == write.object && answers(i)) {
                let mut store = entry.store();
                let state = store.data_mut();
                if let Some((ty, slot)) = state.properties.get_mut(&write.name)
                    && let Some(value) = PropertyValue::from_numbers(*ty, write.value)
                {
                    *slot = value;
                    state.mark_properties_changed();
                }
            }
        }
    }

    /// Delivers the messages sent so far, in the order sent. Messages sent while handling one wait
    /// for the next step, so two scripts answering each other cannot run forever.
    fn deliver(&mut self, scene: &mut Scene, time: f64, input: &Arc<Input>) {
        let messages = std::mem::take(&mut self.messages);
        if messages.is_empty() {
            return;
        }
        let world = self.world_view(scene);
        let callees = self.callees();
        let shared = Shares {
            callees: &callees,
            world: &world,
            time,
            input,
            velocities: &self.velocities,
            grounded: &self.grounded,
            cutscenes: &self.cutscenes,
            carried: &self.carried,
            navigation: &self.navigation,
            splines: &self.splines,
            animation: &self.animation,
            behaviour: &self.behaviour,
            interface: &self.interface,
            input_maps: &self.input_maps,
            state: &self.state,
        };
        let mut later = Vec::new();
        let mut faults = Vec::new();
        let mut logs = Vec::new();
        take_subscribing(&self.instances, &mut self.subscriptions);
        // A subscriber's copy of an event goes after the event, in this same delivery; copies have no
        // subscribers of their own, so nothing loops.
        let mut queue: std::collections::VecDeque<Message> = messages.into();
        while let Some(message) = queue.pop_front() {
            // Objects off in the world hear nothing but the message they get as they go off.
            let reaches = |i: &Instance| {
                !i.stopped
                    && message.to.is_none_or(|to| to == i.object)
                    && message.script.is_none_or(|s| s == i.index)
                    && (message.to_off || world.is_on(i.object))
            };
            if message.from.is_none() {
                for entry in self.instances.iter().filter(|i| reaches(i)) {
                    for sub in self.subscriptions.iter().filter(|s| s.publisher == (entry.object, entry.index) && s.event == message.name) {
                        queue.push_back(Message {
                            to: Some(sub.subscriber.0),
                            name: format!("{}/{}", entry.script_name, message.name),
                            value: message.value,
                            args: Arc::clone(&message.args),
                            script: Some(sub.subscriber.1),
                            from: Some(sub.publisher),
                            to_off: message.to_off,
                        });
                    }
                }
            }
            let mut stopped = Vec::new();
            for (place, entry) in self.instances.iter().enumerate().filter(|(_, i)| reaches(i)) {
                let on_message = match &entry.calls {
                    Calls::Own { on_message: Some(f), .. } => Phase2::Own(handle_copy(f)),
                    Calls::Batch { on_message: Some(f), .. } => Phase2::Slot(handle_copy(f)),
                    _ => continue,
                };
                if !scene.contains(entry.object) {
                    continue;
                }
                let mut store = entry.store();
                {
                    let state = store.data_mut();
                    shared.prepare(state, scene, entry.object);
                    state.message = Some(message.name.clone());
                    state.message_args = Arc::clone(&message.args);
                    state.message_from = message.from;
                }
                let result = call(&mut store, &entry.module_name, 1, |store| match &on_message {
                    Phase2::Own(f) => f.call(store, message.value),
                    Phase2::Slot(f) => f.call(store, (entry.slot as i32, message.value)),
                });
                {
                    let state = store.data_mut();
                    state.message = None;
                    state.message_args = Arc::from([]);
                    state.message_from = None;
                }
                take_subscribing_of(&mut store, &mut self.subscriptions);
                drain_logs(&mut store, &entry.script_name, &mut logs);
                release_view(store.data_mut());
                match result {
                    Ok(()) => after_call(scene, &mut store, &mut self.requests, &mut later, &mut self.property_writes),
                    Err(error) => {
                        store.data_mut().running = false;
                        stopped.push(place);
                        faults.push(ScriptFault { object: entry.object, script: entry.script_name.clone(), error });
                    }
                }
            }
            for place in stopped {
                self.instances[place].stopped = true;
                self.version += 1;
            }
        }
        self.messages = later;
        self.faults.extend(faults);
        self.push_logs(logs);
    }

    /// Reloads modules whose file changed since it was loaded. Returns the reloaded module names.
    pub fn reload_changed(&mut self, scene: &mut Scene, time: f64, input: &Arc<Input>) -> Vec<String> {
        // Each module file's time once, however many objects run it.
        let mut times: HashMap<&Path, Option<SystemTime>> = HashMap::new();
        for entry in &self.instances {
            times.entry(entry.path.as_path()).or_insert_with(|| bayleaf_core::files::modified(&entry.path));
        }
        let changed: Vec<(StableId, usize, PathBuf)> = self
            .instances
            .iter()
            .filter(|i| {
                let now = times.get(i.path.as_path()).copied().flatten();
                now.is_some() && now != i.modified
            })
            .map(|i| (i.object, i.index, i.path.clone()))
            .collect();
        let mut reloaded = Vec::new();
        for (object, index, path) in changed {
            let Some(script) = scene.get::<Scripts>(object).and_then(|s| s.0.get(index)).cloned() else { continue };
            match self.load_file(object, index, &path, &script, scene, time, input) {
                Ok(()) => reloaded.push(path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())),
                Err(error) => {
                    // Keep the old module's timestamp current so a broken file is reported once.
                    if let Some(entry) = self.instances.iter_mut().find(|i| i.object == object && i.index == index) {
                        entry.modified = bayleaf_core::files::modified(&path);
                    }
                    self.faults.push(ScriptFault { object, script: script.display_name(), error });
                }
            }
        }
        reloaded.sort();
        reloaded.dedup();
        reloaded
    }

    /// The physics bodies' velocities scripts read in the next calls.
    pub fn set_velocities(&mut self, velocities: Velocities) {
        self.velocities = Arc::new(velocities);
    }

    /// The characters' carried velocities (jumps, falls, pushes) scripts read in the next calls.
    pub fn set_character_velocities(&mut self, carried: Velocities) {
        self.carried = Arc::new(carried);
    }

    /// The agents' statuses and the paths scripts find, in the next calls.
    pub fn set_navigation(&mut self, navigation: crate::NavigationView) {
        self.navigation = Arc::new(navigation);
    }

    /// What scripts sample of the scene's Splines in the next step (`spline_sample`).
    pub fn set_splines(&mut self, splines: crate::SplineView) {
        self.splines = Arc::new(splines);
    }

    /// The game and player state scripts share (empty at the start of play).
    pub fn state(&self) -> GameState {
        lock(&self.state).clone()
    }

    /// Changes the shared state from outside the scripts (commands, game rules).
    pub fn with_state<T>(&self, change: impl FnOnce(&mut GameState) -> T) -> T {
        change(&mut lock(&self.state))
    }

    /// Whether to time each script's update (for the profiler, while it records). Off, scripts are
    /// not timed at all.
    pub fn set_timing(&mut self, on: bool) {
        self.timing = on;
    }

    /// How long the scripts of each name took in all since this was last asked (for the profiler),
    /// while timing is on.
    pub fn take_timings(&mut self) -> Vec<(String, std::time::Duration)> {
        std::mem::take(&mut self.timings)
    }

    /// Sends the scripts of `to` a message with the next ones delivered (after the next step, or
    /// with a message sent now), as a script's `send` does: for what the engine does after a step.
    pub fn queue(&mut self, to: StableId, name: &str, value: f32) {
        self.messages.push(Message { to: Some(to), name: name.to_owned(), value, args: Arc::from([]), script: None, from: None, to_off: false });
    }

    /// Sends the scripts of `to` a message now (a button of the Inspector, `play.message`).
    pub fn send(&mut self, scene: &mut Scene, to: StableId, name: &str, value: f32, time: f64, input: &Arc<Input>) {
        self.messages.push(Message { to: Some(to), name: name.to_owned(), value, args: Arc::from([]), script: None, from: None, to_off: false });
        self.deliver(scene, time, input);
    }

    /// Sends a message to every script now, as `notify` does for one object.
    pub fn broadcast(&mut self, scene: &mut Scene, name: &str, value: f32, time: f64, input: &Arc<Input>) {
        self.messages.push(Message { to: None, name: name.to_owned(), value, args: Arc::from([]), script: None, from: None, to_off: false });
        self.deliver(scene, time, input);
    }

    /// Triggers the event `name` on the scripts of each `(object, name)` now, bringing the object
    /// as its one value: what a clip's marked moments (a footstep) become.
    pub fn trigger_events(&mut self, scene: &mut Scene, events: &[(StableId, String)], time: f64, input: &Arc<Input>) {
        if events.is_empty() {
            return;
        }
        for (object, name) in events {
            let args: Arc<[EventArg]> = Arc::from([EventArg::Object(Some(*object))]);
            self.messages.push(Message { to: Some(*object), name: name.clone(), value: 0.0, args, script: None, from: None, to_off: false });
        }
        self.deliver(scene, time, input);
    }

    /// The input maps scripts read with `action` and switch with `input_map_set`: the project's and
    /// objects' own. The engine fills them when play starts and steps them each step.
    pub fn with_input<T>(&self, change: impl FnOnce(&mut actions::InputSet) -> T) -> T {
        change(&mut actions::lock(&self.input_maps))
    }

    /// The animated objects' states and joints, as scripts read them in the next calls.
    pub fn set_animation(&mut self, view: crate::AnimationView) {
        self.animation = Arc::new(view);
    }

    /// The behaviour trees' values, as scripts read them in the next calls.
    pub fn set_behaviour(&mut self, view: crate::BehaviourView) {
        self.behaviour = Arc::new(view);
    }

    /// The characters standing on something, as scripts see them in the next calls.
    pub fn set_grounded(&mut self, grounded: impl IntoIterator<Item = StableId>) {
        self.grounded = Arc::new(grounded.into_iter().collect());
    }

    /// The Cutscene Players whose cutscene plays, as scripts see them in the next calls.
    pub fn set_cutscenes(&mut self, playing: impl IntoIterator<Item = StableId>) {
        self.cutscenes = Arc::new(playing.into_iter().collect());
    }

    /// The project's data files as scripts read them (`data_*`), by path relative to the project
    /// folder. Scripts loaded after this see them; play sets them once, before any script loads.
    pub fn set_data(&mut self, data: HashMap<String, crate::DataValues>) {
        self.data = Arc::new(data);
    }

    /// The game's text and the language it starts in, as scripts read them (`text_get`,
    /// `language_*`). Scripts loaded after this share it; play sets it once, before any loads.
    pub fn set_game_text(&mut self, text: crate::SharedText) {
        self.text = text;
    }

    /// The game's text and the language it plays in now.
    pub fn game_text(&self) -> crate::SharedText {
        Arc::clone(&self.text)
    }

    /// The sound groups' volumes, as scripts read and set them (`sound_group_*`). Scripts loaded
    /// after this share it; play sets it once, before any loads.
    pub fn set_sound_volumes(&mut self, volumes: crate::SharedVolumes) {
        self.volumes = volumes;
    }

    /// The sound groups' volumes now.
    pub fn sound_volumes(&self) -> crate::SharedVolumes {
        Arc::clone(&self.volumes)
    }

    /// The game's save slots as scripts list them; the engine sets the list in it, and every
    /// script of the session sees it at once.
    pub fn save_slots(&self) -> crate::SharedSlots {
        Arc::clone(&self.slots)
    }

    /// The game's content packs as scripts read them; the engine sets them before each step.
    pub fn packs(&self) -> crate::SharedPacks {
        Arc::clone(&self.packs)
    }

    /// The properties of the running scripts of `object` that hold one value (not lists or maps),
    /// by each script's place on the object: its module file's name and the values now.
    pub fn script_properties(&self, object: StableId) -> Vec<(usize, String, BTreeMap<String, PropertyValue>)> {
        self.instances
            .iter()
            .filter(|i| i.object == object && !i.stopped)
            .map(|entry| {
                let store = entry.store();
                let values = store
                    .data()
                    .properties
                    .iter()
                    .filter(|(_, (_, value))| !matches!(value, PropertyValue::List { .. } | PropertyValue::Map { .. }))
                    .map(|(name, (_, value))| (name.clone(), value.clone()))
                    .collect();
                (entry.index, module_file(&entry.path), values)
            })
            .collect()
    }

    /// Sets properties of the running script at `index` on `object`, when its module file is
    /// `module`: each it declares with one value of that type. Returns how many were set.
    pub fn set_script_properties(&mut self, object: StableId, index: usize, module: &str, values: &BTreeMap<String, PropertyValue>) -> usize {
        let mut set = 0;
        for entry in self.instances.iter_mut().filter(|i| i.object == object && i.index == index && module_file(&i.path) == module_file(Path::new(module))) {
            let mut store = entry.store();
            let state = store.data_mut();
            for (name, value) in values {
                if let Some((ty, slot)) = state.properties.get_mut(name)
                    && !matches!(slot, PropertyValue::List { .. } | PropertyValue::Map { .. })
                    && value.fits(*ty)
                {
                    *slot = value.clone();
                    set += 1;
                }
            }
            state.mark_properties_changed();
        }
        set
    }

    /// The tile sets of the scene's Tile Maps, by the path each map gives: their solid tiles are
    /// what rays and swept balls meet of a Tile Map, as 2D physics meets them.
    pub fn set_tile_sets(&mut self, tile_sets: crate::TileSets) {
        Arc::make_mut(&mut self.shape_files).tile_sets = tile_sets;
        self.layout = None;
        self.view = Arc::default();
    }

    /// The shapes Mesh and Convex Colliders take from models, by `Collider::model_key`: what rays
    /// meet of them, as 3D physics meets them. A collider whose model is not here is a box.
    pub fn set_collider_models(&mut self, models: crate::ColliderModels) {
        Arc::make_mut(&mut self.shape_files).models = models;
        self.layout = None;
        self.view = Arc::default();
    }

    /// The project's layer names, by number (empty for a layer without one), which scripts find
    /// layers by.
    pub fn set_layer_names(&mut self, names: Vec<String>) {
        self.layer_names = Arc::from(names);
        self.layout = None;
        self.view = Arc::default();
    }

    /// The gravity physics uses, as scripts read it (`gravity`); zeros when no physics world runs.
    pub fn set_gravity(&mut self, gravity: [f32; 3]) {
        if self.gravity != gravity {
            self.gravity = gravity;
            Arc::make_mut(&mut self.view).gravity = gravity;
        }
    }

    /// The scene's lighting as scripts read it this step, by the names in `LIGHTING_FIELDS`.
    pub fn set_lighting(&mut self, lighting: serde_json::Value) {
        if *self.lighting != lighting {
            self.lighting = Arc::new(lighting);
            Arc::make_mut(&mut self.view).lighting = Arc::clone(&self.lighting);
        }
    }

    /// The interface elements as they show, as scripts read them in the next calls.
    pub fn set_interface_values(&mut self, values: crate::InterfaceValues) {
        self.interface = Arc::new(values);
    }

    /// Tells scripts about physics contacts: each `(object, name, other)` becomes a message called
    /// `name` to `object`'s scripts, its value the other object's handle, delivered now.
    pub fn notify(&mut self, scene: &mut Scene, contacts: &[(StableId, &str, StableId)], time: f64, input: &Arc<Input>) {
        if contacts.is_empty() {
            return;
        }
        let world = self.world_view(scene);
        for (object, name, other) in contacts {
            self.messages.push(Message {
                to: Some(*object),
                name: (*name).to_owned(),
                value: world.handle_of(*other) as f32,
                args: Arc::from([]),
                script: None,
                from: None,
                to_off: false,
            });
        }
        self.deliver(scene, time, input);
    }

    /// How many times the host read an object from the scene for what scripts see, since it was
    /// made: each step reads the objects that moved, and every object only when the scene's
    /// structure changed. What a step costs besides the scripts' own calls follows it.
    pub fn objects_read(&self) -> u64 {
        self.objects_read
    }

    /// Makes what scripts see anew for every call, as when the scene no longer says what changed,
    /// instead of bringing it up to date (`true`); for checking that both show the same.
    #[doc(hidden)]
    pub fn set_fresh_views(&mut self, on: bool) {
        self.fresh_views = on;
        self.view = Arc::default();
    }

    /// Spawns and destroys scripts asked for since the last call, in order.
    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    /// Number of loaded instances, running or stopped.
    pub fn len(&self) -> usize {
        self.instances.len()
    }

    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }

    pub fn running(&self) -> usize {
        self.instances.iter().filter(|i| !i.stopped).count()
    }

    /// Faults recorded since the last call.
    pub fn take_faults(&mut self) -> Vec<ScriptFault> {
        std::mem::take(&mut self.faults)
    }

    /// Log lines recorded since the last call.
    pub fn take_logs(&mut self) -> Vec<LogLine> {
        std::mem::take(&mut self.logs)
    }

    fn push_logs(&mut self, lines: Vec<LogLine>) {
        self.logs.extend(lines);
        if self.logs.len() > MAX_LOG_LINES {
            let excess = self.logs.len() - MAX_LOG_LINES;
            self.logs.drain(..excess);
        }
    }

    /// Keeps what scripts draw (the editor), or not (a game): off, drawing calls answer 0, keep
    /// nothing and the drawing events never run. Off unless set.
    pub fn set_drawing(&mut self, on: bool) {
        self.drawing = on;
        for entry in &self.instances {
            entry.store().data_mut().draw.on = on;
        }
        if !on {
            self.sweep_drawings(false);
            self.step_drawn.clear();
        }
    }

    /// Loads scripts only to draw (the editor outside play): each script's module as script `index`
    /// of its object, without running its init or start. Returns the scripts that could not load.
    pub fn load_drawing(&mut self, scripts: &[(StableId, usize, PathBuf, ScriptRef)], scene: &Scene) -> Vec<(StableId, usize, ScriptError)> {
        let mut failed = Vec::new();
        let mut ready = HashMap::new();
        let input = Arc::new(Input::default());
        for (object, index, path, script) in scripts {
            if let Err(error) = self.instantiate_file(*object, *index, path, script, scene, 0.0, &input, &mut ready) {
                failed.push((*object, *index, error));
            }
        }
        failed
    }

    /// Takes out every script, keeping the modules compiled (to load them again).
    pub fn unload(&mut self) {
        for entry in &self.instances {
            entry.release();
        }
        self.instances.clear();
        self.placed.clear();
        self.shared.clear();
        self.subscriptions.clear();
        self.step_drawn.clear();
        self.off.clear();
        self.version += 1;
    }

    /// What scripts drew for this frame: the last step's drawings, then what the drawing events
    /// draw now. Every script that draws runs `bayleaf_draw`, and those of `selected` objects
    /// `bayleaf_draw_selected` too. The events see the scene as it is and change nothing: their
    /// transforms, requests, messages, property writes and writes to the game's state are dropped.
    pub fn draw(&mut self, scene: &Scene, selected: &[StableId], time: f64, input: &Arc<Input>) -> Vec<Drawn> {
        if !self.drawing {
            return Vec::new();
        }
        let step = self.sweep_drawings(true);
        self.step_drawn.extend(step);
        let mut out = self.step_drawn.clone();
        if self.drawers.0 != self.version {
            let places = self.instances.iter().enumerate().filter(|(_, i)| i.draw.is_some() || i.draw_selected.is_some()).map(|(place, _)| place).collect();
            self.drawers = (self.version, places);
        }
        if self.drawers.1.is_empty() {
            return out;
        }
        let world = self.world_view(scene);
        let mut logs = Vec::new();
        let mut stopped = Vec::new();
        let mut faults = Vec::new();
        for &place in &self.drawers.1 {
            // An object off in the world draws nothing.
            let Some(entry) = self.instances.get(place).filter(|e| !e.stopped && world.is_on(e.object)) else { continue };
            let chosen = selected.contains(&entry.object);
            let calls: Vec<&Phase> = entry.draw.iter().chain(entry.draw_selected.iter().filter(|_| chosen)).collect();
            for phase in calls {
                let mut store = entry.store();
                let kept = {
                    let state = store.data_mut();
                    state.world = Arc::clone(&world);
                    state.transform = read_transform(scene, entry.object);
                    state.position = read_position(scene, entry.object);
                    state.transform_changed = false;
                    state.time = time;
                    state.input = Arc::clone(input);
                    state.draw.event = true;
                    state.defer = true;
                    (state.requests.len(), state.outbox.len(), state.property_writes.len(), state.writes.len(), state.subscribing.len(), state.deferred.len())
                };
                let result = call(&mut store, &entry.module_name, 1, |store| match phase {
                    Phase::Own(draw) => draw.call(store, ()),
                    Phase::Slot(draw) => draw.call(store, entry.slot as i32),
                });
                drain_logs(&mut store, &entry.script_name, &mut logs);
                let state = store.data_mut();
                // Nothing a drawing event asked for happens.
                state.requests.truncate(kept.0);
                state.outbox.truncate(kept.1);
                state.property_writes.truncate(kept.2);
                state.writes.truncate(kept.3);
                state.subscribing.truncate(kept.4);
                state.deferred.truncate(kept.5);
                state.transform_changed = false;
                state.draw.event = false;
                state.defer = false;
                release_view(state);
                if let Err(error) = result {
                    state.running = false;
                    stopped.push(place);
                    faults.push(ScriptFault { object: entry.object, script: entry.script_name.clone(), error });
                    break;
                }
            }
        }
        for place in stopped {
            if let Some(entry) = self.instances.get_mut(place) {
                entry.stopped = true;
            }
            self.version += 1;
        }
        self.faults.extend(faults);
        self.push_logs(logs);
        out.extend(self.sweep_drawings(true));
        out
    }

    /// Scripts that drew past the limit since the last call, once each: the object and the script.
    pub fn take_draw_notices(&mut self) -> Vec<(StableId, String)> {
        std::mem::take(&mut self.draw_notices)
    }

    /// The module file of each script loaded, and whether it draws (has a drawing event).
    pub fn modules_drawing(&self) -> Vec<(PathBuf, bool)> {
        self.instances.iter().map(|i| (i.path.clone(), i.draw.is_some() || i.draw_selected.is_some())).collect()
    }

    /// The name of the script at `index` of `object`, as the console says it.
    pub fn script_name(&self, object: StableId, index: usize) -> Option<&str> {
        self.instances.iter().find(|i| i.object == object && i.index == index).map(|i| i.script_name.as_str())
    }

    /// Takes what every store drew since the last sweep (keeping the shapes, or dropping them), and
    /// starts counting each script's shapes again. Looks through the stores only when one drew.
    fn sweep_drawings(&mut self, keep: bool) -> Vec<Drawn> {
        let mut shapes = Vec::new();
        if !self.drew.swap(false, Ordering::Relaxed) {
            return shapes;
        }
        let mut seen = HashSet::new();
        let mut over = Vec::new();
        for entry in &self.instances {
            if !seen.insert(Arc::as_ptr(&entry.store) as usize) {
                continue;
            }
            let mut store = entry.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let pad = &mut store.data_mut().draw;
            if keep {
                shapes.append(&mut pad.shapes);
            } else {
                pad.shapes.clear();
            }
            pad.recount();
            over.append(&mut pad.over);
        }
        for (object, index) in over {
            if self.draw_told.insert((object, index)) {
                let name = self.script_name(object, index).unwrap_or_default().to_owned();
                self.draw_notices.push((object, name));
            }
        }
        shapes
    }
}

/// What every call of one step shares: the world view, the time and input, and what physics and
/// the interface said.
struct Shares<'a> {
    /// The scripts `call_function` can call.
    callees: &'a Arc<dyn std::any::Any + Send + Sync>,
    world: &'a Arc<WorldView>,
    time: f64,
    input: &'a Arc<Input>,
    velocities: &'a Arc<Velocities>,
    grounded: &'a Arc<HashSet<StableId>>,
    cutscenes: &'a Arc<HashSet<StableId>>,
    carried: &'a Arc<Velocities>,
    navigation: &'a Arc<crate::NavigationView>,
    splines: &'a Arc<crate::SplineView>,
    animation: &'a Arc<crate::AnimationView>,
    behaviour: &'a Arc<crate::BehaviourView>,
    interface: &'a Arc<crate::InterfaceValues>,
    input_maps: &'a actions::SharedInput,
    state: &'a SharedState,
}

impl Shares<'_> {
    /// Readies the selected object's call: its transform as the scene has it, and what calls share.
    fn prepare(&self, state: &mut HostState, scene: &Scene, object: StableId) {
        Self::prepare_own(state, scene, object);
        self.prepare_shared(state);
    }

    /// The selected object's transform as the scene has it.
    fn prepare_own(state: &mut HostState, scene: &Scene, object: StableId) {
        let t = scene.get::<bayleaf_scene::components::Transform>(object).cloned().unwrap_or_default();
        state.transform = crate::abi_transform(&t);
        state.position = t.position;
        state.transform_changed = false;
    }

    /// What every object of a store shares in a call.
    fn prepare_shared(&self, state: &mut HostState) {
        state.time = self.time;
        share(&mut state.input, self.input);
        share(&mut state.world, self.world);
        share(&mut state.velocities, self.velocities);
        share(&mut state.grounded, self.grounded);
        share(&mut state.cutscenes, self.cutscenes);
        share(&mut state.carried, self.carried);
        share(&mut state.navigation, self.navigation);
        share(&mut state.splines, self.splines);
        share(&mut state.animation, self.animation);
        share(&mut state.behaviour, self.behaviour);
        share(&mut state.interface, self.interface);
        share(&mut state.input_maps, self.input_maps);
        share(&mut state.state, self.state);
        if !state.callees.as_ref().is_some_and(|c| Arc::ptr_eq(c, self.callees)) {
            state.callees = Some(Arc::clone(self.callees));
        }
    }
}

/// Points `slot` at `value`, changing the counts only when it points elsewhere: calls running at
/// once on several threads would otherwise all change the same counts.
fn share<T: ?Sized>(slot: &mut Arc<T>, value: &Arc<T>) {
    if !Arc::ptr_eq(slot, value) {
        *slot = Arc::clone(value);
    }
}

/// A message call: a module's own, or a slot's of a module that runs many objects.
enum Phase2 {
    Own(TypedFunc<f32, ()>),
    Slot(TypedFunc<(i32, f32), ()>),
}

/// The object a module that runs many objects was updating when its update stopped: the one its
/// frame marks (`FRAME_CURRENT`), else the one it selected last.
fn failing_object(store: &mut Store<HostState>, module: &rt::Instance, instances: &[Instance], places: &[usize]) -> StableId {
    let selected = store.data().object;
    let Some((at, count)) = store.data_mut().frame_at.take() else { return selected };
    let Some(memory) = module.get_export(&mut *store, "memory").and_then(rt::Extern::into_memory) else { return selected };
    let mut bytes = vec![0u8; count * FRAME_ENTRY];
    if usize::try_from(at).ok().and_then(|at| memory.read(&*store, at, &mut bytes).ok()).is_none() {
        return selected;
    }
    // The last marked: a module that gives its objects out together marks each as it goes.
    let marked =
        bytes.as_chunks::<FRAME_ENTRY>().0.iter().rposition(|entry| u32::from_le_bytes([entry[36], entry[37], entry[38], entry[39]]) & FRAME_CURRENT != 0);
    marked.and_then(|slot| places.iter().map(|p| &instances[*p]).find(|i| i.slot == slot)).map_or(selected, |i| i.object)
}

/// Whether every entry of a frame a module gave back that it marks changed holds finite numbers.
fn frame_finite(bytes: &[u8]) -> bool {
    bytes.as_chunks::<FRAME_ENTRY>().0.iter().all(|entry| {
        let flags = u32::from_le_bytes([entry[36], entry[37], entry[38], entry[39]]);
        flags & FRAME_CHANGED == 0 || entry[..36].as_chunks::<4>().0.iter().all(|v| f32::from_le_bytes(*v).is_finite())
    })
}

/// Adds a script's time to the profiler's, by its name.
fn add_timing(timings: &mut Vec<(String, std::time::Duration)>, name: &str, took: std::time::Duration) {
    match timings.iter_mut().find(|(n, _)| n == name) {
        Some((_, total)) => *total += took,
        None => timings.push((name.to_owned(), took)),
    }
}

/// An error of a module that runs many objects, saying how many others stopped with it.
fn with_others(error: ScriptError, others: usize) -> ScriptError {
    match error {
        ScriptError::Trapped { module, message } => {
            ScriptError::Trapped { module, message: format!("{message} (the {others} other objects running this script stopped with it)") }
        }
        other => other,
    }
}

/// The selected object's log lines, as lines of `script`.
fn drain_logs(store: &mut Store<HostState>, script: &str, out: &mut Vec<LogLine>) {
    let state = store.data_mut();
    // Lines of the scripts its calls called, with its own written before them.
    out.append(&mut state.nested_logs);
    if state.logs.is_empty() {
        return;
    }
    let object = state.object;
    out.extend(state.logs.drain(..).map(|text| LogLine { object, script: script.to_owned(), text }));
}

/// Subscriptions scripts asked for or cancelled since this was last asked; those of objects that
/// are gone go too.
fn take_subscribing(instances: &[Instance], subscriptions: &mut Vec<Subscription>) {
    for entry in instances {
        take_subscribing_of(&mut entry.store(), subscriptions);
    }
    let live: HashSet<(StableId, usize)> = instances.iter().filter(|i| !i.stopped).map(|i| (i.object, i.index)).collect();
    subscriptions.retain(|s| live.contains(&s.subscriber));
}

/// Runs one guest call with the fuel of `calls` calls (one, or one per object of a module that
/// runs many) and turns a trap into a [`ScriptError`].
fn call(store: &mut Store<HostState>, module_name: &str, calls: u64, run: impl FnOnce(&mut Store<HostState>) -> Result<(), Error>) -> Result<(), ScriptError> {
    let trapped = |message: String| ScriptError::Trapped { module: module_name.to_owned(), message };
    let per_call = store.data().fuel;
    store.set_fuel(per_call.saturating_mul(calls.max(1))).map_err(|e| trapped(e.to_string()))?;
    store.data_mut().fault = None;
    store.data_mut().calls_left = crate::MAX_CALLS_PER_CALL.saturating_mul(u32::try_from(calls.max(1)).unwrap_or(u32::MAX));
    match run(store) {
        Ok(()) => Ok(()),
        Err(error) => {
            let reason = store.data_mut().fault.take().unwrap_or_else(|| {
                if out_of_fuel(&error) { format!("ran longer than the limit of {per_call} instructions in one call") } else { trap_message(&error) }
            });
            Err(ScriptError::Trapped { module: module_name.to_owned(), message: reason })
        }
    }
}

/// Applies the subscriptions the selected object's script asked for or cancelled.
fn take_subscribing_of(store: &mut Store<HostState>, subscriptions: &mut Vec<Subscription>) {
    let state = store.data_mut();
    let subscriber = (state.object, state.index);
    for (add, publisher, event) in state.subscribing.drain(..) {
        let same = |s: &Subscription| s.publisher == publisher && s.event == event && s.subscriber == subscriber;
        if !add {
            subscriptions.retain(|s| !same(s));
        } else if !subscriptions.iter().any(same) && subscriptions.len() < MAX_SUBSCRIPTIONS {
            subscriptions.push(Subscription { publisher, event, subscriber });
        }
    }
}

/// A module ready to load on objects (see `ScriptHost::prepare`).
#[derive(Clone)]
struct Ready {
    module_name: String,
    native: Option<crate::NativeScript>,
    module: Module,
    /// Which bytes it is (`bytes_key`).
    key: u64,
    /// It runs every object of its file in one instance.
    batched: bool,
    /// It imports `call_function`: it runs alone (see `ScriptHost::prepare`).
    calls_others: bool,
    modified: Option<SystemTime>,
}

/// A module that runs many objects, as loaded: what another object of the same file joins.
struct SharedModule {
    store: Shared,
    module: rt::Instance,
    description: Arc<Description>,
}

/// A module that runs many objects, for the step: its running objects' instances (their places),
/// each with its slot and its object's place in the view, and the instance of each slot.
struct Batch {
    store: Shared,
    update_all: TypedFunc<f32, ()>,
    places: Vec<usize>,
    slots: Vec<u32>,
    views: Vec<u32>,
    /// By slot; `u32::MAX` where no instance runs.
    place_of: Vec<u32>,
}

/// The running instances sorted for a step (see `ScriptHost::regroup`).
#[derive(Default)]
struct Groups {
    /// The places of the instances with a module of their own and an update.
    own: Vec<usize>,
    batches: Vec<Batch>,
    /// How `own` and `batches` run on several threads.
    own_plan: Plan,
    batch_plan: Plan,
    /// The host's version and the scene's structure they were made for.
    made: Option<(u64, u64)>,
}

impl Groups {
    fn fits(&self, version: u64, structure: u64) -> bool {
        self.made == Some((version, structure))
    }
}

/// The transforms scripts set during a step, by their object's place in the view: what later
/// scripts of the step read, written to the scene once per object as it ends.
#[derive(Default)]
struct Poses {
    set: Vec<bool>,
    values: Vec<[f32; 9]>,
    positions: Vec<[f64; 3]>,
    /// The places set, in the order first set.
    order: Vec<usize>,
}

impl Poses {
    /// Room for `n` objects; what was set is forgotten when the number changes.
    fn fit(&mut self, n: usize) {
        if self.set.len() != n {
            *self = Self { set: vec![false; n], values: vec![[0.0; 9]; n], positions: vec![[0.0; 3]; n], order: Vec::new() };
        }
    }

    /// The transform of the object at `index`: as set this step, else as the step began.
    fn get(&self, view: &WorldView, index: usize) -> ([f32; 9], [f64; 3]) {
        if self.set.get(index).copied().unwrap_or(false) {
            (self.values[index], self.positions[index])
        } else {
            (view.transforms.get(index).copied().unwrap_or_default(), view.positions.get(index).copied().unwrap_or_default())
        }
    }

    fn put(&mut self, index: usize, values: [f32; 9], position: [f64; 3]) {
        let Some(set) = self.set.get_mut(index) else { return };
        if !*set {
            *set = true;
            self.order.push(index);
        }
        self.values[index] = values;
        self.positions[index] = position;
    }
}

/// Keeps a shape the selected object's script drew, its colour kept between 0 and 1.
fn drawn(state: &mut HostState, shape: Shape, color: [f32; 4], style: LineStyle) -> bool {
    let (slot, object, index) = (state.current, state.object, state.index);
    state.draw.add(slot, object, index, shape, (color.map(|c| c.clamp(0.0, 1.0)), style))
}

/// A view with nothing in it, which a store holds between calls so the host can change the kept one
/// in place.
static NO_VIEW: std::sync::LazyLock<Arc<WorldView>> = std::sync::LazyLock::new(Arc::default);

fn release_view(state: &mut HostState) {
    state.world = Arc::clone(&NO_VIEW);
}

/// Applies what a call changed for the selected object: its own transform, other objects'
/// transforms, and its requests.
fn after_call(scene: &mut Scene, store: &mut Store<HostState>, requests: &mut Vec<Request>, messages: &mut Vec<Message>, properties: &mut Vec<PropertyWrite>) {
    let state = store.data_mut();
    if state.transform_changed && scene.contains(state.object) {
        state.transform_changed = false;
        // `transform_set` already refused non-finite numbers.
        let _ = scene.set(state.object, transform_from(&state.transform, state.position));
    }
    after_shared(scene, store, requests, messages, properties);
}

/// Applies what a call changed apart from its objects' own transforms: other objects' transforms,
/// requests, messages and property writes.
fn after_shared(
    scene: &mut Scene,
    store: &mut Store<HostState>,
    requests: &mut Vec<Request>,
    messages: &mut Vec<Message>,
    properties: &mut Vec<PropertyWrite>,
) {
    let state = store.data_mut();
    for (object, v, position) in state.writes.drain(..) {
        if scene.contains(object) {
            let _ = scene.set(object, transform_from(&v, position));
        }
    }
    requests.append(&mut state.requests);
    messages.append(&mut state.outbox);
    properties.append(&mut state.property_writes);
}

/// Bytes each value takes in `event_send`'s list: a kind, then up to three words.
const EVENT_SLOT: usize = 16;

/// The values of an event as a script lists them for `event_send`: per value a kind (0 number,
/// 1 whole number, 2 true/false, 3 vector, 4 text at a pointer and length, 5 object handle, 0 for
/// none) and its words.
fn read_event_args(caller: &mut Caller<'_, HostState>, ptr: i32, count: i32) -> Result<Vec<EventArg>, String> {
    let count = usize::try_from(count).map_err(|_| "a negative number of values".to_owned())?;
    if count > MAX_EVENT_ARGS {
        return Err(format!("an event brings at most {MAX_EVENT_ARGS} values"));
    }
    let bytes = read_guest(caller, ptr, (count * EVENT_SLOT) as i32, MAX_EVENT_ARGS * EVENT_SLOT)?;
    let mut args = Vec::with_capacity(count);
    for slot in bytes.as_chunks::<EVENT_SLOT>().0 {
        let word = |i: usize| u32::from_le_bytes([slot[i * 4], slot[i * 4 + 1], slot[i * 4 + 2], slot[i * 4 + 3]]);
        let number = |i: usize| f32::from_bits(word(i));
        args.push(match word(0) {
            0 => EventArg::Number(number(1)),
            1 => EventArg::Whole(word(1) as i32),
            2 => EventArg::Flag(word(1) != 0),
            3 => EventArg::Vector([number(1), number(2), number(3)]),
            4 => EventArg::Text(read_text(caller, word(1) as i32, word(2) as i32, MAX_EVENT_TEXT)?),
            5 => EventArg::Object(caller.data().world.get(word(1) as i32).map(|(id, _)| id)),
            6 | 7 => {
                let name = read_text(caller, word(1) as i32, word(2) as i32, MAX_EVENT_TEXT)?;
                copied(caller, &name, word(0) == 6)?
            }
            kind => return Err(format!("{kind} is not a kind of event value")),
        });
        if let Some(EventArg::Number(v) | EventArg::Vector([v, ..])) = args.last()
            && !v.is_finite()
        {
            return Err("event values must be finite numbers".to_owned());
        }
    }
    Ok(args)
}

/// A copy of the list (`list`) or map named `name` this script keeps (as its property or variable
/// starts it, if it has not used it yet), for an event to bring; empty when it keeps none.
fn copied(caller: &Caller<'_, HostState>, name: &str, list: bool) -> Result<EventArg, String> {
    let state = caller.data();
    let kept = match state.collections.get(name) {
        Some(stored) => Some(stored.clone()),
        None => state.seeds.get(name).map(|seed| seeded(caller, seed)),
    };
    match (kept, list) {
        (Some(Stored::List(items)), true) => Ok(EventArg::List(items)),
        (Some(Stored::Map(entries)), false) => Ok(EventArg::Map(entries)),
        (None, true) => Ok(EventArg::List(Vec::new())),
        (None, false) => Ok(EventArg::Map(Default::default())),
        (Some(_), _) => Err(format!("{name} is a {}", if list { "map" } else { "list" })),
    }
}

/// The object a component handle's value names, and which of its scripts: `None` when the object is
/// gone or the component is none.
fn component_at(caller: &Caller<'_, HostState>, handle: i32, script: i32) -> Option<(StableId, usize)> {
    let (object, _) = caller.data().world.get(handle)?;
    let script = usize::try_from(script).ok()?.checked_sub(1)?;
    Some((object, script))
}

/// A script's components: finding one on an object, triggering an event on it, subscribing to its
/// events, and which component an event a subscriber hears happened on.
fn link_components(linker: &mut Linker<HostState>) -> Result<(), LinkError> {
    linker.func_wrap("bayleaf", "script_component", |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32| -> Result<i32, Error> {
        let name = read_text(&mut caller, ptr, len, MAX_MESSAGE_NAME).map_err(|m| fault(&mut caller, format!("script_component: {m}")))?;
        Ok(caller.data().world.script_on(handle, &name))
    })?;
    linker.func_wrap("bayleaf", "component_is", |mut caller: Caller<'_, HostState>, handle: i32, script: i32, ptr: i32, len: i32| -> Result<i32, Error> {
        let name = read_text(&mut caller, ptr, len, MAX_MESSAGE_NAME).map_err(|m| fault(&mut caller, format!("component_is: {m}")))?;
        Ok(i32::from(caller.data().world.script_is(handle, script, &name)))
    })?;
    linker.func_wrap("bayleaf", "component_count", |caller: Caller<'_, HostState>, handle: i32| -> i32 { caller.data().world.script_count(handle) })?;
    linker.func_wrap("bayleaf", "self_component", |caller: Caller<'_, HostState>| -> i32 { i32::try_from(caller.data().index + 1).unwrap_or(0) })?;
    linker.func_wrap(
        "bayleaf",
        "event_send_to",
        |mut caller: Caller<'_, HostState>, handle: i32, script: i32, ptr: i32, len: i32, args: i32, count: i32| -> Result<i32, Error> {
            let name = read_text(&mut caller, ptr, len, MAX_MESSAGE_NAME).map_err(|m| fault(&mut caller, format!("event_send_to: {m}")))?;
            if name.is_empty() {
                return Err(fault(&mut caller, "event_send_to: give the event's name".to_owned()));
            }
            let values = read_event_args(&mut caller, args, count).map_err(|m| fault(&mut caller, format!("event_send_to: {m}")))?;
            // A component that is none, or on an object that is gone, hears nothing.
            let Some((object, script)) = component_at(&caller, handle, script) else { return Ok(0) };
            let state = caller.data_mut();
            if state.outbox.len() >= MAX_MESSAGES_PER_CALL {
                return Ok(0);
            }
            state.outbox.push(Message { to: Some(object), name, value: 0.0, args: Arc::from(values), script: Some(script), from: None, to_off: false });
            Ok(1)
        },
    )?;
    for (export, add) in [("event_subscribe", true), ("event_unsubscribe", false)] {
        linker.func_wrap("bayleaf", export, move |mut caller: Caller<'_, HostState>, handle: i32, script: i32, ptr: i32, len: i32| -> Result<i32, Error> {
            let name = read_text(&mut caller, ptr, len, MAX_MESSAGE_NAME).map_err(|m| fault(&mut caller, format!("{export}: {m}")))?;
            let Some(publisher) = component_at(&caller, handle, script).filter(|_| !name.is_empty()) else { return Ok(0) };
            let state = caller.data_mut();
            if state.subscribing.len() >= MAX_REQUESTS_PER_CALL {
                return Ok(0);
            }
            state.subscribing.push((add, publisher, name));
            Ok(1)
        })?;
    }
    linker.func_wrap("bayleaf", "event_source", |caller: Caller<'_, HostState>| -> i32 {
        caller.data().message_from.map_or(0, |(object, _)| caller.data().world.handle_of(object))
    })?;
    linker.func_wrap("bayleaf", "event_source_component", |caller: Caller<'_, HostState>| -> i32 {
        caller.data().message_from.map_or(0, |(_, script)| i32::try_from(script + 1).unwrap_or(0))
    })?;
    Ok(())
}

/// What a caller asks `call_function` for in an output's place to get the value as the function
/// gives it; also the kind written where the function gave no value.
const AS_GIVEN: u32 = u32::MAX;

/// How the console names a script in a chain of calls: its object's name and its script's.
fn call_label(state: &HostState, callees: &Callees, object: StableId, index: usize) -> String {
    let world = &state.world;
    let name = world.get(world.handle_of(object)).map_or_else(|| "?".to_owned(), |(_, name)| name.to_string());
    let script = callees.0.get(&(object, index)).map_or("?", |c| c.script_name.as_str());
    format!("{name}/{script}")
}

/// Readies a store to answer a call from `from`'s script: what `from`'s call sees of the step, and
/// its object's transform as the step began.
fn share_from(to: &mut HostState, from: &HostState, object: StableId) {
    to.time = from.time;
    share(&mut to.input, &from.input);
    share(&mut to.world, &from.world);
    share(&mut to.velocities, &from.velocities);
    share(&mut to.grounded, &from.grounded);
    share(&mut to.cutscenes, &from.cutscenes);
    share(&mut to.carried, &from.carried);
    share(&mut to.navigation, &from.navigation);
    share(&mut to.splines, &from.splines);
    share(&mut to.animation, &from.animation);
    share(&mut to.behaviour, &from.behaviour);
    share(&mut to.interface, &from.interface);
    share(&mut to.input_maps, &from.input_maps);
    share(&mut to.state, &from.state);
    to.callees.clone_from(&from.callees);
    if let Some(index) = to.world.layout().and_then(|l| l.index.get(&object)).copied() {
        to.transform = to.world.transforms.get(index).copied().unwrap_or(to.transform);
        to.position = to.world.positions.get(index).copied().unwrap_or(to.position);
    }
    to.transform_changed = false;
}

/// The value a caller asked for in an output's place (`wanted`, a kind of `event_send`'s list, or
/// [`AS_GIVEN`]) from what the function gave there: converted as `event_number` and the like
/// convert, else the kind's zero. `None` where the caller takes it as given and nothing was given.
fn output_as(given: Option<&EventArg>, wanted: u32) -> Option<EventArg> {
    let number = |v: Option<&EventArg>| match v {
        Some(EventArg::Number(n)) => *n,
        Some(EventArg::Whole(n)) => *n as f32,
        Some(EventArg::Flag(b)) => f32::from(u8::from(*b)),
        _ => 0.0,
    };
    Some(match wanted {
        0 => EventArg::Number(number(given)),
        1 => EventArg::Whole(match given {
            Some(EventArg::Whole(n)) => *n,
            other => number(other) as i32,
        }),
        2 => EventArg::Flag(match given {
            Some(EventArg::Flag(b)) => *b,
            other => number(other) != 0.0,
        }),
        3 => EventArg::Vector(match given {
            Some(EventArg::Vector(v)) => *v,
            _ => [0.0; 3],
        }),
        4 => EventArg::Text(match given {
            Some(EventArg::Text(t)) => t.clone(),
            _ => String::new(),
        }),
        5 => EventArg::Object(match given {
            Some(EventArg::Object(o)) => *o,
            _ => None,
        }),
        _ => match given? {
            EventArg::List(_) | EventArg::Map(_) => return None,
            other => other.clone(),
        },
    })
}

/// One output as `call_function` writes it: a kind and its words, a text's length (its bytes come
/// from `call_text`), an object's handle in this step.
fn output_slot(world: &WorldView, value: Option<&EventArg>) -> [u8; EVENT_SLOT] {
    let words: [u32; 4] = match value {
        Some(EventArg::Number(v)) => [0, v.to_bits(), 0, 0],
        Some(EventArg::Whole(v)) => [1, *v as u32, 0, 0],
        Some(EventArg::Flag(b)) => [2, u32::from(*b), 0, 0],
        Some(EventArg::Vector([x, y, z])) => [3, x.to_bits(), y.to_bits(), z.to_bits()],
        Some(EventArg::Text(t)) => [4, u32::try_from(t.len()).unwrap_or(0), 0, 0],
        Some(EventArg::Object(o)) => [5, o.map_or(0, |id| world.handle_of(id)) as u32, 0, 0],
        Some(EventArg::List(_) | EventArg::Map(_)) | None => [AS_GIVEN, 0, 0, 0],
    };
    let mut out = [0u8; EVENT_SLOT];
    for (i, word) in words.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    out
}

/// Runs function `name` of the script of the component `handle`, `script` names, with `inputs`, at
/// once, nested in the caller's call: its answer (`CALL_*`) and the outputs it gave. A fault of the
/// call (too deep, re-entering a script that runs, past the budget, or the function's own) is a
/// fault of the caller too, named with the chain of calls.
fn run_call(caller: &mut Caller<'_, HostState>, handle: i32, script: i32, name: &str, inputs: Vec<EventArg>) -> Result<(i32, Vec<EventArg>), Error> {
    let nothing = |code: i32| Ok((code, Vec::new()));
    if caller.data().draw.event {
        return nothing(crate::CALL_NOT_HERE);
    }
    let Some((object, index)) = component_at(caller, handle, script) else { return nothing(crate::CALL_NO_COMPONENT) };
    let Some(callees) = caller.data().callees.clone().and_then(|c| c.downcast::<Callees>().ok()) else { return nothing(crate::CALL_NO_COMPONENT) };
    let Some(callee) = callees.0.get(&(object, index)) else { return nothing(crate::CALL_NO_COMPONENT) };
    let Some(function) = callee.functions.iter().position(|f| f.name == name && f.invoke) else { return nothing(crate::CALL_NO_FUNCTION) };
    let Some(entry) = callee.call.clone() else { return nothing(crate::CALL_NOT_CALLABLE) };
    let Some(target) = callee.store.upgrade() else { return nothing(crate::CALL_NO_COMPONENT) };
    // The calls running, this one's caller last, and the chain as the console says it.
    let (mut chain, own) = {
        let state = caller.data();
        let mut chain = state.chain.clone();
        chain.push(crate::CallLink { store: state.store_key, label: call_label(state, &callees, state.object, state.index) });
        let own = callees.0.get(&(state.object, state.index)).map_or_else(String::new, |c| c.script_name.clone());
        (chain, own)
    };
    let called = format!("{}.{name}", call_label(caller.data(), &callees, object, index));
    let named = |chain: &[crate::CallLink]| chain.iter().map(|l| l.label.as_str()).chain([called.as_str()]).collect::<Vec<_>>().join(" -> ");
    if caller.data().defer {
        let chain = named(&chain);
        return Err(fault(
            caller,
            format!("call_function: {chain}: a script that calls other scripts' functions runs alone when a step runs on several threads; declare it alone"),
        ));
    }
    if chain.len() > crate::MAX_CALL_DEPTH {
        let chain = named(&chain);
        return Err(fault(caller, format!("call_function: calls nest deeper than {}: {chain}", crate::MAX_CALL_DEPTH)));
    }
    let key = Arc::as_ptr(&target) as usize;
    if chain.iter().any(|l| l.store == key) {
        let chain = named(&chain);
        return Err(fault(caller, format!("call_function: {called} is already running, and a script's functions are not called while it runs: {chain}")));
    }
    if caller.data().calls_left == 0 {
        let chain = named(&chain);
        return Err(fault(caller, format!("call_function: more than {} calls of other scripts' functions in one call: {chain}", crate::MAX_CALLS_PER_CALL)));
    }
    let mut guard = match target.try_lock() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => {
            let chain = named(&chain);
            return Err(fault(caller, format!("call_function: {called} is running on another thread: {chain}")));
        }
    };
    let store = &mut *guard;
    let slot = callee.slot;
    let callee_name = callee.script_name.clone();
    let named_chain = named(&chain);
    {
        let state = store.data_mut();
        if !state.select(slot) || !state.running {
            return nothing(crate::CALL_NO_COMPONENT);
        }
    }
    // The caller's lines so far come before the called script's.
    {
        let state = caller.data_mut();
        let object = state.object;
        let lines: Vec<LogLine> = state.logs.drain(..).map(|text| LogLine { object, script: own.clone(), text }).collect();
        state.nested_logs.extend(lines);
    }
    {
        let from = caller.data();
        let state = store.data_mut();
        share_from(state, from, object);
        state.message = None;
        state.message_args = Arc::from(inputs);
        state.message_from = None;
        state.chain = std::mem::take(&mut chain);
        state.calls_left = from.calls_left - 1;
        state.call_outputs = None;
        state.fault = None;
        state.defer = false;
    }
    // The call runs on what is left of the caller's instructions, and uses them up.
    let fuel = caller.get_fuel().unwrap_or(0);
    let result = store.set_fuel(fuel).and_then(|()| match &entry {
        CallEntry::Own(f) => f.call(&mut *store, function as i32),
        CallEntry::Slot(f) => f.call(&mut *store, (slot as i32, function as i32)),
    });
    let left = store.get_fuel().unwrap_or(0);
    // What it did goes with the caller's call, to happen when that ends.
    let state = store.data_mut();
    let mut logs = std::mem::take(&mut state.nested_logs);
    logs.extend(state.logs.drain(..).map(|text| LogLine { object, script: callee_name.clone(), text }));
    let mut writes = std::mem::take(&mut state.writes);
    if std::mem::take(&mut state.transform_changed) {
        writes.push((object, state.transform, state.position));
    }
    let requests = std::mem::take(&mut state.requests);
    let outbox = std::mem::take(&mut state.outbox);
    let property_writes = std::mem::take(&mut state.property_writes);
    let calls_left = state.calls_left;
    let outputs = state.call_outputs.take();
    let reason = state.fault.take();
    state.chain.clear();
    state.message_args = Arc::from([]);
    release_view(state);
    drop(guard);
    let _ = caller.set_fuel(left);
    {
        let state = caller.data_mut();
        state.nested_logs.extend(logs);
        state.writes.extend(writes);
        state.requests.extend(requests);
        state.outbox.extend(outbox);
        state.property_writes.extend(property_writes);
        state.calls_left = calls_left;
    }
    match result {
        Ok(0) => nothing(crate::CALL_NO_FUNCTION),
        Ok(_) => Ok((crate::CALL_DONE, outputs.unwrap_or_default())),
        Err(error) => {
            let reason = reason.unwrap_or_else(|| {
                if out_of_fuel(&error) { "ran longer than the limit of instructions of the call it is part of".to_owned() } else { trap_message(&error) }
            });
            // A fault deeper down already names its chain.
            let message = if reason.starts_with("call_function: ") { reason } else { format!("call_function: {named_chain}: {reason}") };
            Err(fault(caller, message))
        }
    }
}

/// Calling a function of another script at once (`call_function`), reading a text it gave back
/// (`call_text`), and giving back what a function this script answers gives (`call_return`).
fn link_calls(linker: &mut Linker<HostState>) -> Result<(), LinkError> {
    linker.func_wrap(
        "bayleaf",
        "call_function",
        |mut caller: Caller<'_, HostState>, handle: i32, script: i32, ptr: i32, len: i32, args: i32, count: i32, out: i32, wanted: i32| -> Result<i32, Error> {
            let name = read_text(&mut caller, ptr, len, MAX_MESSAGE_NAME).map_err(|m| fault(&mut caller, format!("call_function: {m}")))?;
            let inputs = read_event_args(&mut caller, args, count).map_err(|m| fault(&mut caller, format!("call_function: {m}")))?;
            let Some(places) = usize::try_from(wanted).ok().filter(|n| *n <= MAX_EVENT_ARGS) else {
                return Err(fault(&mut caller, format!("call_function: 0 to {MAX_EVENT_ARGS} outputs, not {wanted}")));
            };
            let asked = read_guest(&mut caller, out, (places * EVENT_SLOT) as i32, MAX_EVENT_ARGS * EVENT_SLOT)
                .map_err(|m| fault(&mut caller, format!("call_function: {m}")))?;
            let kinds: Vec<u32> = asked.as_chunks::<EVENT_SLOT>().0.iter().map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).collect();
            if let Some(kind) = kinds.iter().find(|k| **k > 5 && **k != AS_GIVEN) {
                return Err(fault(&mut caller, format!("call_function: {kind} is not a kind of value")));
            }
            let (code, given) = run_call(&mut caller, handle, script, &name, inputs)?;
            let values: Vec<Option<EventArg>> = kinds.iter().enumerate().map(|(i, kind)| output_as(given.get(i), *kind)).collect();
            let bytes: Vec<u8> = values.iter().flat_map(|v| output_slot(&caller.data().world, v.as_ref())).collect();
            write_guest(&mut caller, out, &bytes, "call_function")?;
            caller.data_mut().call_results = values.into_iter().map(|v| v.unwrap_or(EventArg::Number(0.0))).collect();
            Ok(code)
        },
    )?;
    linker.func_wrap("bayleaf", "call_text", |mut caller: Caller<'_, HostState>, index: i32, out: i32, cap: i32| -> Result<i32, Error> {
        let text = match usize::try_from(index).ok().and_then(|i| caller.data().call_results.get(i)) {
            Some(EventArg::Text(text)) => text.clone(),
            _ => return Ok(0),
        };
        let room = usize::try_from(cap).map_err(|_| fault(&mut caller, "call_text: negative length".to_owned()))?;
        if room > 0 {
            write_guest(&mut caller, out, &text.as_bytes()[..text.len().min(room)], "call_text")?;
        }
        Ok(text.len() as i32)
    })?;
    linker.func_wrap("bayleaf", "call_return", |mut caller: Caller<'_, HostState>, ptr: i32, count: i32| -> Result<i32, Error> {
        if caller.data().chain.is_empty() {
            return Ok(0);
        }
        let values = read_event_args(&mut caller, ptr, count).map_err(|m| fault(&mut caller, format!("call_return: {m}")))?;
        caller.data_mut().call_outputs = Some(values);
        Ok(1)
    })?;
    Ok(())
}

/// Triggering events (`event_send`) and reading the values of the one being delivered.
fn link_events(linker: &mut Linker<HostState>) -> Result<(), LinkError> {
    linker.func_wrap(
        "bayleaf",
        "event_send",
        |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, args: i32, count: i32| -> Result<i32, Error> {
            let name = read_text(&mut caller, ptr, len, MAX_MESSAGE_NAME).map_err(|m| fault(&mut caller, format!("event_send: {m}")))?;
            if name.is_empty() {
                return Err(fault(&mut caller, "event_send: give the event's name".to_owned()));
            }
            let values = read_event_args(&mut caller, args, count).map_err(|m| fault(&mut caller, format!("event_send: {m}")))?;
            let to = if handle == EVERY_OBJECT {
                None
            } else {
                let Some(object) = caller.data().world.get(handle).map(|(id, _)| id) else {
                    return Err(fault(&mut caller, format!("event_send: there is no object with handle {handle}")));
                };
                Some(object)
            };
            let state = caller.data_mut();
            if state.outbox.len() >= MAX_MESSAGES_PER_CALL {
                return Ok(0);
            }
            state.outbox.push(Message { to, name, value: 0.0, args: Arc::from(values), script: None, from: None, to_off: false });
            Ok(1)
        },
    )?;
    link_components(linker)?;
    let arg = |caller: &Caller<'_, HostState>, index: i32| usize::try_from(index).ok().and_then(|i| caller.data().message_args.get(i).cloned());
    linker.func_wrap("bayleaf", "event_number", move |caller: Caller<'_, HostState>, index: i32| -> f32 {
        match arg(&caller, index) {
            Some(EventArg::Number(v)) => v,
            Some(EventArg::Whole(v)) => v as f32,
            _ => 0.0,
        }
    })?;
    linker.func_wrap("bayleaf", "event_whole", move |caller: Caller<'_, HostState>, index: i32| -> i32 {
        match arg(&caller, index) {
            Some(EventArg::Whole(v)) => v,
            Some(EventArg::Number(v)) => v as i32,
            Some(EventArg::Flag(b)) => i32::from(b),
            _ => 0,
        }
    })?;
    linker.func_wrap("bayleaf", "event_flag", move |caller: Caller<'_, HostState>, index: i32| -> i32 {
        i32::from(matches!(arg(&caller, index), Some(EventArg::Flag(true))))
    })?;
    linker.func_wrap("bayleaf", "event_vector", move |caller: Caller<'_, HostState>, index: i32, part: i32| -> f32 {
        match (arg(&caller, index), usize::try_from(part)) {
            (Some(EventArg::Vector(v)), Ok(part)) => v.get(part).copied().unwrap_or(0.0),
            _ => 0.0,
        }
    })?;
    linker.func_wrap("bayleaf", "event_object", move |caller: Caller<'_, HostState>, index: i32| -> i32 {
        match arg(&caller, index) {
            Some(EventArg::Object(Some(id))) => caller.data().world.handle_of(id),
            _ => 0,
        }
    })?;
    // A list or map the event brings becomes one this script keeps under `name`, so list and map
    // nodes work on it.
    linker.func_wrap("bayleaf", "event_keep", move |mut caller: Caller<'_, HostState>, index: i32, map: i32, p: i32, l: i32| -> Result<i32, Error> {
        let name = read_text(&mut caller, p, l, MAX_MESSAGE_NAME).map_err(|m| fault(&mut caller, format!("event_keep: {m}")))?;
        let kept = match arg(&caller, index) {
            Some(EventArg::List(items)) if map == 0 => Stored::List(items),
            Some(EventArg::Map(entries)) if map != 0 => Stored::Map(entries),
            _ if map == 0 => Stored::List(Vec::new()),
            _ => Stored::Map(Default::default()),
        };
        let state = caller.data_mut();
        if !state.collections.contains_key(&name) && state.collections.len() >= MAX_STORED_COLLECTIONS {
            return Err(fault(&mut caller, format!("event_keep: a script keeps at most {MAX_STORED_COLLECTIONS} lists and maps")));
        }
        state.seeds.remove(&name);
        state.collections.insert(name, kept);
        Ok(1)
    })?;
    linker.func_wrap("bayleaf", "event_text", move |mut caller: Caller<'_, HostState>, index: i32, out: i32, cap: i32| -> Result<i32, Error> {
        let Some(EventArg::Text(text)) = arg(&caller, index) else { return Ok(0) };
        let room = usize::try_from(cap).map_err(|_| fault(&mut caller, "event_text: negative length".to_owned()))?;
        if room > 0 {
            write_guest(&mut caller, out, &text.as_bytes()[..text.len().min(room)], "event_text")?;
        }
        Ok(text.len() as i32)
    })?;
    Ok(())
}

/// Reads `len` bytes at `ptr` from the guest's memory.
/// The trace points of a visual script compiled with them (`visual::compile_traced`). They call
/// only while the host watches the file; what they say goes to the store's record, for the
/// object followed (or one that ran a breakpoint). A trace point never stops a script: what
/// cannot be read is left out.
fn link_debug(linker: &mut Linker<HostState>) -> Result<(), LinkError> {
    linker.func_wrap("bayleaf", "debug_node", |mut caller: Caller<'_, HostState>, node: i32, from: i32| {
        let state = caller.data_mut();
        let object = state.object;
        if let Some(debug) = state.debug.as_deref_mut() {
            debug.ran(object, node, from);
        }
    })?;
    linker.func_wrap("bayleaf", "debug_number", |mut caller: Caller<'_, HostState>, node: i32, at: i32, len: i32, part: i32, value: f32| {
        let value = match usize::try_from(part) {
            Ok(part) if part < 3 => crate::DebugValue::Part(part, value),
            _ => crate::DebugValue::Number(value),
        };
        debug_value(&mut caller, node, (at, len), value);
    })?;
    linker.func_wrap("bayleaf", "debug_whole", |mut caller: Caller<'_, HostState>, node: i32, at: i32, len: i32, kind: i32, value: i32| {
        let value = match kind {
            1 => crate::DebugValue::Bool(value != 0),
            2 => crate::DebugValue::Object(caller.data().world.object(value).map(|(id, _)| id)),
            _ => crate::DebugValue::Whole(value),
        };
        debug_value(&mut caller, node, (at, len), value);
    })?;
    linker.func_wrap("bayleaf", "debug_text", |mut caller: Caller<'_, HostState>, node: i32, at: i32, len: i32, text: i64| {
        if !debug_follows(&caller) {
            return;
        }
        let (ptr, bytes) = ((text >> 32) as i32, (text & 0xffff_ffff) as i32);
        let shown = bytes.clamp(0, crate::MAX_DEBUG_TEXT as i32);
        let Ok(mut read) = read_guest(&mut caller, ptr, shown, crate::MAX_DEBUG_TEXT) else { return };
        // Cut at a whole character.
        while std::str::from_utf8(&read).is_err() && !read.is_empty() {
            read.pop();
        }
        let mut value = String::from_utf8(read).unwrap_or_default();
        if bytes > shown {
            value.push('…');
        }
        debug_value(&mut caller, node, (at, len), crate::DebugValue::Text(value));
    })?;
    Ok(())
}

/// Whether the store records what the selected object's script does.
fn debug_follows(caller: &Caller<'_, HostState>) -> bool {
    let state = caller.data();
    state.debug.as_ref().is_some_and(|d| d.follows(state.object))
}

/// Records that an input of `node` (its name at `pin` in the module's memory) read `value`.
fn debug_value(caller: &mut Caller<'_, HostState>, node: i32, (at, len): (i32, i32), value: crate::DebugValue) {
    let Ok(node) = u32::try_from(node) else { return };
    if !debug_follows(caller) {
        return;
    }
    let Ok(pin) = read_text(caller, at, len, 64) else { return };
    let state = caller.data_mut();
    let object = state.object;
    if let Some(debug) = state.debug.as_deref_mut() {
        debug.push(object, crate::DebugKind::Value { node, pin, value });
    }
}

fn read_guest(caller: &mut Caller<'_, HostState>, ptr: i32, len: i32, limit: usize) -> Result<Vec<u8>, String> {
    let memory = caller.get_export("memory").and_then(rt::Extern::into_memory).ok_or("the script exports no memory")?;
    let (Ok(ptr), Ok(len)) = (usize::try_from(ptr), usize::try_from(len)) else {
        return Err("negative pointer or length".to_owned());
    };
    if len > limit {
        return Err(format!("text of {len} bytes is longer than the limit of {limit}"));
    }
    let mut buffer = vec![0; len];
    memory.read(&*caller, ptr, &mut buffer).map_err(|_| format!("reading {len} bytes at {ptr} is outside the script's memory"))?;
    Ok(buffer)
}

fn read_text(caller: &mut Caller<'_, HostState>, ptr: i32, len: i32, limit: usize) -> Result<String, String> {
    let bytes = read_guest(caller, ptr, len, limit)?;
    String::from_utf8(bytes).map_err(|_| "text is not valid UTF-8".to_owned())
}

/// A module's file name (`mover.wasm`), which a save keeps to know a script again: the same file
/// moved to another folder is still the same script.
fn module_file(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Asks for a save slot request after the step: 1 when asked, 0 for a slot that cannot be (a name
/// that is no slot's, a slot not listed when `listed` is asked) or after 64 asks in one call.
fn slot_request(
    caller: &mut Caller<'_, HostState>,
    what: &str,
    (ptr, len): (i32, i32),
    listed: bool,
    make: impl FnOnce(StableId, String) -> Request,
) -> Result<i32, Error> {
    let name = read_text(caller, ptr, len, bayleaf_scene::save_game::MAX_SLOT_NAME).map_err(|m| fault(caller, format!("{what}: {m}")))?;
    let state = caller.data_mut();
    if !bayleaf_scene::save_game::valid_slot_name(&name) || (listed && !state.slots.has(&name)) || state.requests.len() >= MAX_REQUESTS_PER_CALL {
        return Ok(0);
    }
    let by = state.object;
    state.requests.push(make(by, name));
    Ok(1)
}

/// Records a guest error so the trap message explains it, and returns the trap.
/// Says once, in the console, that setting `component`'s `field` on `object` did nothing and why.
fn nothing_done(state: &mut HostState, object: StableId, component: &str, field: &str, reason: String) {
    if state.told.insert(format!("{}:{component}:{field}", object.as_u128())) {
        state.logs.push(format!("Warning: setting {component} {field} did nothing: {reason}"));
    }
}

/// Writes `bytes` into the guest's memory at `ptr`.
fn write_guest(caller: &mut Caller<'_, HostState>, ptr: i32, bytes: &[u8], what: &str) -> Result<(), Error> {
    let memory = caller.get_export("memory").and_then(rt::Extern::into_memory).ok_or_else(|| error("no memory"))?;
    let at = usize::try_from(ptr).map_err(|_| fault(caller, format!("{what}: negative pointer")))?;
    memory.write(&mut *caller, at, bytes).map_err(|_| fault(caller, format!("{what}: writing outside the script's memory")))
}

/// Writes as much of `text` as fits in `cap` bytes at `out`, and returns its whole length.
fn write_text_out(caller: &mut Caller<'_, HostState>, out: i32, cap: i32, text: &str, what: &str) -> Result<i32, Error> {
    let cap = usize::try_from(cap).map_err(|_| fault(caller, format!("{what}: the room must not be negative")))?;
    let bytes = text.as_bytes();
    write_guest(caller, out, &bytes[..bytes.len().min(cap)], what)?;
    Ok(i32::try_from(bytes.len()).unwrap_or(i32::MAX))
}

fn fault(caller: &mut Caller<'_, HostState>, message: String) -> Error {
    caller.data_mut().fault = Some(message.clone());
    error(message)
}

/// Records a request to the Particle Emitter of the object with `handle`, applied after the step.
fn particles_request(caller: &mut Caller<'_, HostState>, what: &str, handle: i32, action: crate::ParticleAction) -> Result<i32, Error> {
    let Some(object) = caller.data().world.get(handle).map(|(id, _)| id) else {
        return Err(fault(caller, format!("{what}: there is no object with handle {handle}")));
    };
    let state = caller.data_mut();
    if state.requests.len() >= MAX_REQUESTS_PER_CALL {
        return Ok(0);
    }
    let by = state.object;
    state.requests.push(Request::Particles { by, object, action });
    Ok(1)
}

/// Longest clip, parameter or joint name a script passes, in bytes.
const MAX_ANIMATION_NAME: usize = 256;

/// A fade a script asks for: 0 to 60 seconds; anything else is the script's fault.
fn animation_fade(caller: &mut Caller<'_, HostState>, what: &str, fade: f32) -> Result<f32, Error> {
    if fade.is_finite() && (0.0..=60.0).contains(&fade) { Ok(fade) } else { Err(fault(caller, format!("{what}: the fade must be from 0 to 60 seconds"))) }
}

/// Records an animation change for the object with `handle`, done after the step.
fn animation_request(caller: &mut Caller<'_, HostState>, what: &str, handle: i32, action: crate::AnimationAction) -> Result<i32, Error> {
    let Some(object) = caller.data().world.get(handle).map(|(id, _)| id) else {
        return Err(fault(caller, format!("{what}: there is no object with handle {handle}")));
    };
    let state = caller.data_mut();
    if state.requests.len() >= MAX_REQUESTS_PER_CALL {
        return Ok(0);
    }
    let by = state.object;
    state.requests.push(Request::Animation { by, object, action });
    Ok(1)
}

/// Longest tree value name a script reads or sets.
const MAX_TREE_NAME: usize = 256;

/// The object `handle` names and the tree value name at `ptr`, for the `tree_*` host functions.
fn tree_target(caller: &mut Caller<'_, HostState>, what: &str, handle: i32, ptr: i32, len: i32) -> Result<(StableId, String), Error> {
    let Some(object) = caller.data().world.get(handle).map(|(id, _)| id) else {
        return Err(fault(caller, format!("{what}: there is no object with handle {handle}")));
    };
    let name = read_text(caller, ptr, len, MAX_TREE_NAME).map_err(|m| fault(caller, format!("{what}: {m}")))?;
    Ok((object, name))
}

/// Longest text a script sets on a tree value, as trees hold it.
const MAX_TREE_TEXT: usize = 1024;

/// The item at `index` of the list tree value named by `(handle, ptr, len)`, if it has one.
fn tree_item(caller: &mut Caller<'_, HostState>, what: &str, (handle, ptr, len): (i32, i32, i32), index: i32) -> Result<Option<EventArg>, Error> {
    let (object, name) = tree_target(caller, what, handle, ptr, len)?;
    Ok(match (caller.data().behaviour.value(object, &name), usize::try_from(index)) {
        (Some(crate::TreeValue::List(items)), Ok(i)) => items.get(i).cloned(),
        _ => None,
    })
}

/// The key and value at `index` (in the keys' order) of the map tree value named by `(handle,
/// ptr, len)`, if it has one.
fn tree_entry(caller: &mut Caller<'_, HostState>, what: &str, (handle, ptr, len): (i32, i32, i32), index: i32) -> Result<Option<(String, EventArg)>, Error> {
    let (object, name) = tree_target(caller, what, handle, ptr, len)?;
    Ok(match (caller.data().behaviour.value(object, &name), usize::try_from(index)) {
        (Some(crate::TreeValue::Map(entries)), Ok(i)) => entries.get(i).cloned(),
        _ => None,
    })
}

/// The key at `(ptr, len)` of a map tree value, as trees hold their maps' keys.
fn tree_map_key(caller: &mut Caller<'_, HostState>, what: &str, ptr: i32, len: i32) -> Result<String, Error> {
    read_text(caller, ptr, len, MAX_TREE_TEXT).map_err(|m| fault(caller, format!("{what}: {m}")))
}

/// Records a behaviour tree change for `object`, done after the step.
fn behaviour_request(caller: &mut Caller<'_, HostState>, object: StableId, request: crate::BehaviourRequest) -> i32 {
    let state = caller.data_mut();
    if state.requests.len() >= MAX_REQUESTS_PER_CALL {
        return 0;
    }
    let by = state.object;
    state.requests.push(Request::Behaviour { by, object, request });
    1
}

/// Longest text a script sets on an Interface element, as layouts allow.
const MAX_INTERFACE_TEXT: usize = 4096;

/// Records a change to an element of the Interface of the object with `handle`, applied after the step.
fn interface_request(caller: &mut Caller<'_, HostState>, what: &str, handle: i32, name: (i32, i32), change: crate::InterfaceChange) -> Result<i32, Error> {
    let element = read_text(caller, name.0, name.1, 64).map_err(|m| fault(caller, format!("{what}: {m}")))?;
    let Some(object) = caller.data().world.get(handle).map(|(id, _)| id) else {
        return Err(fault(caller, format!("{what}: there is no object with handle {handle}")));
    };
    let state = caller.data_mut();
    if state.requests.len() >= MAX_REQUESTS_PER_CALL {
        return Ok(0);
    }
    let by = state.object;
    state.requests.push(Request::Interface { by, object, element, change });
    Ok(1)
}

/// Records what a script asks of the Cutscene Player of the object with `handle`, done after the step.
fn cutscene_request(caller: &mut Caller<'_, HostState>, what: &str, handle: i32, action: crate::CutsceneAction) -> Result<i32, Error> {
    let Some(object) = caller.data().world.get(handle).map(|(id, _)| id) else {
        return Err(fault(caller, format!("{what}: there is no object with handle {handle}")));
    };
    let state = caller.data_mut();
    if state.requests.len() >= MAX_REQUESTS_PER_CALL {
        return Ok(0);
    }
    let by = state.object;
    state.requests.push(Request::Cutscene { by, object, action });
    Ok(1)
}

/// Records a physics request for the object with `handle`, applied after the step.
/// The layer names a project without names of its own has: the built-in ones.
fn default_layer_names() -> Vec<String> {
    let mut names = vec![String::new(); usize::from(bayleaf_scene::components::LAYERS)];
    for (name, built_in) in names.iter_mut().zip(bayleaf_scene::components::BUILT_IN_LAYERS) {
        *name = built_in.to_owned();
    }
    names
}

/// Most corners `nav_path` writes in one call.
const MAX_PATH_CORNERS: usize = 4096;

fn physics_request(
    caller: &mut Caller<'_, HostState>,
    what: &str,
    handle: i32,
    v: [f32; 3],
    make: impl FnOnce(StableId, StableId, [f32; 3]) -> Request,
) -> Result<i32, Error> {
    if !v.iter().all(|c| c.is_finite()) {
        return Err(fault(caller, format!("{what}: give finite numbers")));
    }
    let Some(object) = caller.data().world.get(handle).map(|(id, _)| id) else {
        return Err(fault(caller, format!("{what}: there is no object with handle {handle}")));
    };
    let state = caller.data_mut();
    if state.requests.len() >= MAX_REQUESTS_PER_CALL {
        return Ok(0);
    }
    let by = state.object;
    state.requests.push(make(by, object, v));
    Ok(1)
}

/// Which state a call means: `None` the game's; `Some(Some(id))` a player's; `Some(None)` a
/// player that is not there (handle 0 with no player). Scope 0 is the game, 1 a player: handle 0
/// the first player, else that object.
/// The store a `state_get` or `state_set` call names; `None` when it names a player that is not
/// there.
fn state_scope(caller: &mut Caller<'_, HostState>, what: &str, scope: i32, handle: i32) -> Result<Option<Scope>, Error> {
    match scope {
        0 => Ok(Some(Scope::Game)),
        2 => Ok(Some(Scope::Saved)),
        1 if handle == 0 => Ok(caller.data().world.players().first().copied().map(Scope::Player)),
        // -1 names no object, as a search that found nothing; it is no player.
        1 if handle == -1 => Ok(None),
        1 => match caller.data().world.object(handle) {
            // Only objects with Player Control have a player state.
            Some((id, _)) => Ok(caller.data().world.players().contains(&id).then_some(Scope::Player(id))),
            None => Err(fault(caller, format!("{what}: there is no object with handle {handle}"))),
        },
        _ => Err(fault(caller, format!("{what}: scope is 0 (the game), 1 (a player) or 2 (saved)"))),
    }
}

/// The SDK's way to the host for a native script: each call goes through the trampoline's
/// `call_<name>` export, so the host function runs as for a WebAssembly script.
#[cfg(not(target_arch = "wasm32"))]
struct NativeBridge<'a, 'c> {
    caller: &'a mut Caller<'c, HostState>,
    /// The first call that failed; later calls do nothing.
    failed: Option<Error>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Bridge for NativeBridge<'_, '_> {
    fn call(&mut self, name: &str, args: &[Value]) -> Option<Value> {
        if self.failed.is_some() {
            return None;
        }
        let Some(func) = self.caller.get_export(&format!("call_{name}")).and_then(rt::Extern::into_func) else {
            self.failed = Some(fault(self.caller, format!("{name}: there is no such host function")));
            return None;
        };
        let params: Vec<rt::Val> = args.iter().map(|a| to_val(*a)).collect();
        let mut results = vec![rt::Val::I32(0); func.ty(&*self.caller).results().len()];
        match func.call(&mut *self.caller, &params, &mut results) {
            Ok(()) => Some(results.first().map_or(Value::I32(0), from_val)),
            Err(e) => {
                self.failed = Some(e);
                None
            }
        }
    }

    fn read(&mut self, at: u32, out: &mut [u8]) -> bool {
        let Some(memory) = self.caller.get_export("memory").and_then(rt::Extern::into_memory) else { return false };
        memory.read(&*self.caller, at as usize, out).is_ok()
    }

    fn write(&mut self, at: u32, bytes: &[u8]) -> bool {
        let Some(memory) = self.caller.get_export("memory").and_then(rt::Extern::into_memory) else { return false };
        memory.write(&mut *self.caller, at as usize, bytes).is_ok()
    }
}

/// Runs one of a native script's functions with the bridge set. A failed host call, or a panic,
/// stops the script with its reason.
#[cfg(not(target_arch = "wasm32"))]
fn run_native(caller: &mut Caller<'_, HostState>, run: impl FnOnce(&mut dyn NativeObject)) -> Result<(), Error> {
    let Some(mut object) = caller.data_mut().native.take() else { return Ok(()) };
    let mut bridge = NativeBridge { caller: &mut *caller, failed: None };
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        bayleaf_script_sdk::native::with_bridge(&mut bridge, || run(object.as_mut()));
    }));
    let failed = bridge.failed.take();
    caller.data_mut().native = Some(object);
    if let Err(payload) = outcome {
        let message = payload
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "no message".to_owned());
        return Err(fault(caller, format!("the script panicked: {message}")));
    }
    failed.map_or(Ok(()), Err)
}

/// In a browser the SDK is a guest's, with no bridge to the host: the web player builds no script
/// in, so no native script gets here, and one that did would stop with this reason.
#[cfg(target_arch = "wasm32")]
fn run_native(caller: &mut Caller<'_, HostState>, _run: impl FnOnce(&mut dyn NativeObject)) -> Result<(), Error> {
    if caller.data().native.is_none() {
        return Ok(());
    }
    Err(fault(caller, "native scripts do not run in a browser".to_owned()))
}

/// The functions the trampoline module calls for a native script.
fn link_native(linker: &mut Linker<HostState>) -> Result<(), LinkError> {
    linker.func_wrap("native", "init", |mut caller: Caller<'_, HostState>| -> Result<(), Error> { run_native(&mut caller, |o| o.init()) })?;
    linker.func_wrap("native", "start", |mut caller: Caller<'_, HostState>| -> Result<(), Error> { run_native(&mut caller, |o| o.start()) })?;
    linker.func_wrap("native", "update", |mut caller: Caller<'_, HostState>, dt: f32| -> Result<(), Error> { run_native(&mut caller, |o| o.update(dt)) })?;
    linker.func_wrap("native", "message", |mut caller: Caller<'_, HostState>, value: f32| -> Result<(), Error> {
        run_native(&mut caller, |o| o.message(value))
    })?;
    linker.func_wrap("native", "draw", |mut caller: Caller<'_, HostState>| -> Result<(), Error> { run_native(&mut caller, |o| o.draw()) })?;
    linker.func_wrap("native", "draw_selected", |mut caller: Caller<'_, HostState>| -> Result<(), Error> { run_native(&mut caller, |o| o.draw_selected()) })?;
    // Another script calls function `function` (its place in the description's list): 1 when the
    // script answered it.
    linker.func_wrap("native", "call", |mut caller: Caller<'_, HostState>, function: i32| -> Result<i32, Error> {
        let mut answered = false;
        run_native(&mut caller, |o| answered = o.call(function))?;
        Ok(i32::from(answered))
    })?;
    // The description is written at the start of the exchange memory: `(0 << 32) | len`.
    linker.func_wrap("native", "describe", |mut caller: Caller<'_, HostState>| -> Result<i64, Error> {
        let text = caller.data().native.as_ref().map(|o| o.describe()).unwrap_or_default();
        write_guest(&mut caller, 0, text.as_bytes(), "describe")?;
        Ok(i64::try_from(text.len()).unwrap_or(0))
    })?;
    Ok(())
}

/// A field of a data file, as `data_*` imports name them: the file's path and the field's name.
fn data_field(
    caller: &mut Caller<'_, HostState>,
    what: &str,
    file: (i32, i32),
    field: (i32, i32),
) -> Result<Option<(PropertyType, PropertyShape, PropertyValue)>, Error> {
    let path = read_text(caller, file.0, file.1, bayleaf_scene::components::MAX_PROPERTY_PATH).map_err(|m| fault(caller, format!("{what}: {m}")))?;
    let name = read_text(caller, field.0, field.1, 256).map_err(|m| fault(caller, format!("{what}: {m}")))?;
    Ok(caller.data().data.get(&crate::data_key(&path)).and_then(|values| values.get(&name)).cloned())
}

/// Writes a value's three numbers (as `component_get` does) at `out`; 1 when it is a number, whole
/// number, true/false, vector or colour, else 0 and zeros.
fn write_numbers(caller: &mut Caller<'_, HostState>, out: i32, value: Option<&PropertyValue>, what: &str) -> Result<i32, Error> {
    let numbers = value.and_then(PropertyValue::numbers);
    let bytes: Vec<u8> = numbers.unwrap_or([0.0; 3]).iter().flat_map(|v| v.to_le_bytes()).collect();
    write_guest(caller, out, &bytes, what)?;
    Ok(i32::from(numbers.is_some()))
}

/// Copies at most `cap` bytes of a text value to `out` and returns its whole length; -1 when it is
/// no text (text, an object's name or a file's path).
fn write_text_value(caller: &mut Caller<'_, HostState>, out: i32, cap: i32, value: Option<&PropertyValue>, what: &str) -> Result<i32, Error> {
    let Some(text) = value.and_then(PropertyValue::text).map(str::to_owned) else { return Ok(-1) };
    let room = usize::try_from(cap).map_err(|_| fault(caller, format!("{what}: the room must not be negative")))?;
    write_guest(caller, out, &text.as_bytes()[..text.len().min(room)], what)?;
    Ok(i32::try_from(text.len()).unwrap_or(i32::MAX))
}

/// An item of a list field by place, or of a map field by its key as text (`3`, `true`, `1,2,3`).
fn data_item(value: &PropertyValue, place: Result<usize, &str>) -> Option<PropertyValue> {
    match (value, place) {
        (PropertyValue::List { list }, Ok(index)) => list.get(index).cloned(),
        (PropertyValue::Map { map }, Err(key)) => map.get(key).cloned(),
        _ => None,
    }
}

/// The one value of a field that holds one (not a list or map).
fn single(field: Option<(PropertyType, PropertyShape, PropertyValue)>) -> Option<PropertyValue> {
    field.filter(|(_, shape, _)| *shape == PropertyShape::Single).map(|(_, _, v)| v)
}

/// The data imports: scripts read the project's data files, as they were saved when play started.
fn link_data(linker: &mut Linker<HostState>) -> Result<(), LinkError> {
    linker.func_wrap("bayleaf", "data_get", |mut caller: Caller<'_, HostState>, fp: i32, fl: i32, np: i32, nl: i32, out: i32| -> Result<i32, Error> {
        let value = single(data_field(&mut caller, "data_get", (fp, fl), (np, nl))?);
        write_numbers(&mut caller, out, value.as_ref(), "data_get")
    })?;
    linker.func_wrap(
        "bayleaf",
        "data_text",
        |mut caller: Caller<'_, HostState>, fp: i32, fl: i32, np: i32, nl: i32, out: i32, cap: i32| -> Result<i32, Error> {
            let value = single(data_field(&mut caller, "data_text", (fp, fl), (np, nl))?);
            write_text_value(&mut caller, out, cap, value.as_ref(), "data_text")
        },
    )?;
    linker.func_wrap("bayleaf", "data_len", |mut caller: Caller<'_, HostState>, fp: i32, fl: i32, np: i32, nl: i32| -> Result<i32, Error> {
        let field = data_field(&mut caller, "data_len", (fp, fl), (np, nl))?;
        Ok(match field.map(|(_, _, v)| v) {
            Some(PropertyValue::List { list }) => i32::try_from(list.len()).unwrap_or(i32::MAX),
            Some(PropertyValue::Map { map }) => i32::try_from(map.len()).unwrap_or(i32::MAX),
            _ => -1,
        })
    })?;
    linker.func_wrap(
        "bayleaf",
        "data_item",
        |mut caller: Caller<'_, HostState>, fp: i32, fl: i32, np: i32, nl: i32, index: i32, out: i32| -> Result<i32, Error> {
            let field = data_field(&mut caller, "data_item", (fp, fl), (np, nl))?;
            let item = field.zip(usize::try_from(index).ok()).and_then(|((_, _, v), i)| data_item(&v, Ok(i)));
            write_numbers(&mut caller, out, item.as_ref(), "data_item")
        },
    )?;
    linker.func_wrap(
        "bayleaf",
        "data_item_text",
        |mut caller: Caller<'_, HostState>, fp: i32, fl: i32, np: i32, nl: i32, index: i32, out: i32, cap: i32| -> Result<i32, Error> {
            let field = data_field(&mut caller, "data_item_text", (fp, fl), (np, nl))?;
            let item = field.zip(usize::try_from(index).ok()).and_then(|((_, _, v), i)| data_item(&v, Ok(i)));
            write_text_value(&mut caller, out, cap, item.as_ref(), "data_item_text")
        },
    )?;
    linker.func_wrap(
        "bayleaf",
        "data_key",
        |mut caller: Caller<'_, HostState>, fp: i32, fl: i32, np: i32, nl: i32, index: i32, out: i32, cap: i32| -> Result<i32, Error> {
            let field = data_field(&mut caller, "data_key", (fp, fl), (np, nl))?;
            let key = match (field, usize::try_from(index)) {
                (Some((_, _, PropertyValue::Map { map })), Ok(i)) => map.keys().nth(i).map(|k| PropertyValue::Text(k.clone())),
                _ => None,
            };
            write_text_value(&mut caller, out, cap, key.as_ref(), "data_key")
        },
    )?;
    linker.func_wrap(
        "bayleaf",
        "data_entry",
        |mut caller: Caller<'_, HostState>, fp: i32, fl: i32, np: i32, nl: i32, kp: i32, kl: i32, out: i32| -> Result<i32, Error> {
            let field = data_field(&mut caller, "data_entry", (fp, fl), (np, nl))?;
            let key =
                read_text(&mut caller, kp, kl, bayleaf_scene::components::MAX_PROPERTY_TEXT).map_err(|m| fault(&mut caller, format!("data_entry: {m}")))?;
            let item = field.and_then(|(_, _, v)| data_item(&v, Err(&key)));
            write_numbers(&mut caller, out, item.as_ref(), "data_entry")
        },
    )?;
    linker.func_wrap(
        "bayleaf",
        "data_entry_text",
        |mut caller: Caller<'_, HostState>, fp: i32, fl: i32, np: i32, nl: i32, kp: i32, kl: i32, out: i32, cap: i32| -> Result<i32, Error> {
            let field = data_field(&mut caller, "data_entry_text", (fp, fl), (np, nl))?;
            let key = read_text(&mut caller, kp, kl, bayleaf_scene::components::MAX_PROPERTY_TEXT)
                .map_err(|m| fault(&mut caller, format!("data_entry_text: {m}")))?;
            let item = field.and_then(|(_, _, v)| data_item(&v, Err(&key)));
            write_text_value(&mut caller, out, cap, item.as_ref(), "data_entry_text")
        },
    )?;
    Ok(())
}

fn make_linker(engine: &Engine) -> Linker<HostState> {
    let mut linker = Linker::new(engine);
    let result = (|| -> Result<(), LinkError> {
        // A module that runs many objects picks the one the next calls are about (see `bayleaf_update_all`):
        // 0 when it does not run, 1 when it does, 2 when its properties changed since last asked.
        linker.func_wrap("bayleaf", "slot_select", |mut caller: Caller<'_, HostState>, slot: i32| -> i32 {
            let state = caller.data_mut();
            let Ok(slot) = usize::try_from(slot) else { return 0 };
            if !state.select(slot) || !state.running {
                return 0;
            }
            1 + i32::from(std::mem::take(&mut state.properties_changed))
        })?;
        linker.func_wrap("bayleaf", "log", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> Result<(), Error> {
            let text = read_text(&mut caller, ptr, len, MAX_LOG_BYTES).map_err(|m| fault(&mut caller, format!("log: {m}")))?;
            caller.data_mut().logs.push(text);
            Ok(())
        })?;
        // A shape for this frame (see `crate::drawing`): its kind (with its line style above the
        // low 8 bits), two points (or a point and a direction or size), a size and a colour.
        // 1 kept, 0 not (past the limit, or drawings off).
        linker.func_wrap(
            "bayleaf",
            "draw",
            |mut caller: Caller<'_, HostState>,
             kind: i32,
             ax: f32,
             ay: f32,
             az: f32,
             bx: f32,
             by: f32,
             bz: f32,
             size: f32,
             red: f32,
             green: f32,
             blue: f32,
             alpha: f32|
             -> Result<i32, Error> {
                if ![ax, ay, az, bx, by, bz, size, red, green, blue, alpha].iter().all(|v| v.is_finite()) {
                    return Err(fault(&mut caller, "draw: give finite numbers".to_owned()));
                }
                let (shape_kind, style) = LineStyle::of(kind);
                let Some(shape) = Shape::of(shape_kind, [ax, ay, az], [bx, by, bz], size) else {
                    return Err(fault(&mut caller, format!("draw: {kind} is not a shape (0 to 6, its line style above the low 8 bits)")));
                };
                Ok(i32::from(drawn(caller.data_mut(), shape, [red, green, blue, alpha], style)))
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "draw_text",
            |mut caller: Caller<'_, HostState>,
             ptr: i32,
             len: i32,
             x: f32,
             y: f32,
             z: f32,
             red: f32,
             green: f32,
             blue: f32,
             alpha: f32|
             -> Result<i32, Error> {
                let text = read_text(&mut caller, ptr, len, crate::drawing::MAX_TEXT).map_err(|m| fault(&mut caller, format!("draw_text: {m}")))?;
                if ![x, y, z, red, green, blue, alpha].iter().all(|v| v.is_finite()) {
                    return Err(fault(&mut caller, "draw_text: give finite numbers".to_owned()));
                }
                Ok(i32::from(drawn(caller.data_mut(), Shape::Text { at: [x, y, z], text }, [red, green, blue, alpha], LineStyle::default())))
            },
        )?;
        linker.func_wrap("bayleaf", "transform_get", |mut caller: Caller<'_, HostState>, out: i32| -> Result<(), Error> {
            let memory = caller.get_export("memory").and_then(rt::Extern::into_memory).ok_or_else(|| error("no memory"))?;
            let bytes: Vec<u8> = caller.data().transform.iter().flat_map(|v| v.to_le_bytes()).collect();
            let ptr = usize::try_from(out).map_err(|_| fault(&mut caller, "transform_get: negative pointer".to_owned()))?;
            memory.write(&mut caller, ptr, &bytes).map_err(|_| error("transform_get: writing outside the script's memory"))?;
            Ok(())
        })?;
        linker.func_wrap("bayleaf", "transform_set", |mut caller: Caller<'_, HostState>, ptr: i32| -> Result<(), Error> {
            let bytes = read_guest(&mut caller, ptr, 36, 36).map_err(|m| fault(&mut caller, format!("transform_set: {m}")))?;
            let mut values = [0.0f32; 9];
            for (value, chunk) in values.iter_mut().zip(bytes.as_chunks::<4>().0) {
                *value = f32::from_le_bytes(*chunk);
            }
            if !values.iter().all(|v| v.is_finite()) {
                return Err(fault(&mut caller, "transform_set: values must be finite numbers".to_owned()));
            }
            let state = caller.data_mut();
            state.position = merged_position(&values, state.position);
            state.transform = values;
            state.transform_changed = true;
            Ok(())
        })?;
        linker.func_wrap("bayleaf", "position_get_of", |mut caller: Caller<'_, HostState>, handle: i32, out: i32| -> Result<(), Error> {
            let Some((object, index)) = caller.data().world.object(handle) else {
                return Err(fault(&mut caller, format!("position_get_of: there is no object with handle {handle}")));
            };
            let (_, position) = caller.data().current(object, index);
            let bytes: Vec<u8> = position.iter().flat_map(|v| v.to_le_bytes()).collect();
            write_guest(&mut caller, out, &bytes, "position_get_of")
        })?;
        linker.func_wrap("bayleaf", "position_set_of", |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32| -> Result<(), Error> {
            let bytes = read_guest(&mut caller, ptr, 24, 24).map_err(|m| fault(&mut caller, format!("position_set_of: {m}")))?;
            let mut position = [0.0f64; 3];
            for (value, chunk) in position.iter_mut().zip(bytes.as_chunks::<8>().0) {
                *value = f64::from_le_bytes(*chunk);
            }
            if !position.iter().all(|v| v.is_finite()) {
                return Err(fault(&mut caller, "position_set_of: values must be finite numbers".to_owned()));
            }
            let Some((object, index)) = caller.data().world.object(handle) else {
                return Err(fault(&mut caller, format!("position_set_of: there is no object with handle {handle}")));
            };
            let state = caller.data_mut();
            let (mut values, _) = state.current(object, index);
            values[..3].copy_from_slice(&position.map(|v| v as f32));
            state.set(object, values, position);
            Ok(())
        })?;
        linker.func_wrap("bayleaf", "property", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> Result<f32, Error> {
            let key = read_text(&mut caller, ptr, len, 256).map_err(|m| fault(&mut caller, format!("property: {m}")))?;
            Ok(caller.data().properties.get(&key).and_then(|(_, v)| v.number()).unwrap_or(f32::NAN))
        })?;
        linker.func_wrap("bayleaf", "property_whole", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> Result<i32, Error> {
            let key = read_text(&mut caller, ptr, len, 256).map_err(|m| fault(&mut caller, format!("property_whole: {m}")))?;
            Ok(caller.data().properties.get(&key).and_then(|(_, v)| v.number()).map_or(0, |n| n.round() as i32))
        })?;
        linker.func_wrap("bayleaf", "property_vector", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32, out: i32| -> Result<i32, Error> {
            let key = read_text(&mut caller, ptr, len, 256).map_err(|m| fault(&mut caller, format!("property_vector: {m}")))?;
            let numbers = caller.data().properties.get(&key).and_then(|(_, v)| v.numbers());
            let bytes: Vec<u8> = numbers.unwrap_or([0.0; 3]).iter().flat_map(|v| v.to_le_bytes()).collect();
            write_guest(&mut caller, out, &bytes, "property_vector")?;
            Ok(i32::from(numbers.is_some()))
        })?;
        linker.func_wrap("bayleaf", "property_text", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32, out: i32, cap: i32| -> Result<i32, Error> {
            let key = read_text(&mut caller, ptr, len, 256).map_err(|m| fault(&mut caller, format!("property_text: {m}")))?;
            let text = caller.data().properties.get(&key).and_then(|(_, v)| v.text().map(str::to_owned)).unwrap_or_default();
            let cap = usize::try_from(cap).map_err(|_| fault(&mut caller, "property_text: the room must not be negative".to_owned()))?;
            let bytes = text.as_bytes();
            write_guest(&mut caller, out, &bytes[..bytes.len().min(cap)], "property_text")?;
            Ok(i32::try_from(bytes.len()).unwrap_or(i32::MAX))
        })?;
        linker.func_wrap("bayleaf", "property_set", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32, x: f32, y: f32, z: f32| -> Result<i32, Error> {
            let key = read_text(&mut caller, ptr, len, 256).map_err(|m| fault(&mut caller, format!("property_set: {m}")))?;
            if ![x, y, z].iter().all(|v| v.is_finite()) {
                return Err(fault(&mut caller, "property_set: give finite numbers".to_owned()));
            }
            // A drawing event changes no property.
            if caller.data().draw.event {
                return Ok(0);
            }
            let Some((ty, slot)) = caller.data_mut().properties.get_mut(&key) else { return Ok(0) };
            match PropertyValue::from_numbers(*ty, [x, y, z]) {
                Some(value) => {
                    *slot = value;
                    Ok(1)
                }
                None => Ok(0),
            }
        })?;
        linker.func_wrap(
            "bayleaf",
            "property_set_text",
            |mut caller: Caller<'_, HostState>, ptr: i32, len: i32, t_ptr: i32, t_len: i32| -> Result<i32, Error> {
                let key = read_text(&mut caller, ptr, len, 256).map_err(|m| fault(&mut caller, format!("property_set_text: {m}")))?;
                let text = read_text(&mut caller, t_ptr, t_len, bayleaf_scene::components::MAX_PROPERTY_TEXT)
                    .map_err(|m| fault(&mut caller, format!("property_set_text: {m}")))?;
                if caller.data().draw.event {
                    return Ok(0);
                }
                let Some((ty, slot)) = caller.data_mut().properties.get_mut(&key) else { return Ok(0) };
                let value = PropertyValue::Text(text);
                if !value.fits(*ty) {
                    return Ok(0);
                }
                *slot = value;
                Ok(1)
            },
        )?;
        linker.func_wrap("bayleaf", "property_object", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> Result<i32, Error> {
            let key = read_text(&mut caller, ptr, len, 256).map_err(|m| fault(&mut caller, format!("property_object: {m}")))?;
            let state = caller.data();
            let name = state.properties.get(&key).filter(|(ty, _)| *ty == PropertyType::Object).and_then(|(_, v)| v.text()).unwrap_or_default();
            if name.is_empty() {
                return Ok(0);
            }
            Ok(state.world.find_near(state.object, name))
        })?;
        linker.func_wrap("bayleaf", "time", |caller: Caller<'_, HostState>| -> f64 { caller.data().time })?;
        linker.func_wrap("bayleaf", "key_down", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> Result<i32, Error> {
            let name = read_text(&mut caller, ptr, len, 64).map_err(|m| fault(&mut caller, format!("key_down: {m}")))?;
            Ok(i32::from(caller.data().input.keys.contains(&name)))
        })?;
        linker.func_wrap("bayleaf", "pointer", |mut caller: Caller<'_, HostState>, out: i32| -> Result<i32, Error> {
            let (xy, inside) = match caller.data().input.pointer {
                Some(p) => (p, 1),
                None => ([0.0; 2], 0),
            };
            let bytes: Vec<u8> = xy.iter().flat_map(|v| v.to_le_bytes()).collect();
            write_guest(&mut caller, out, &bytes, "pointer")?;
            Ok(inside)
        })?;
        linker.func_wrap("bayleaf", "wheel", |caller: Caller<'_, HostState>| -> f32 { caller.data().input.wheel })?;
        linker.func_wrap("bayleaf", "touch_count", |caller: Caller<'_, HostState>| -> i32 { i32::try_from(caller.data().input.touches.len()).unwrap_or(0) })?;
        linker.func_wrap("bayleaf", "touch_point", |mut caller: Caller<'_, HostState>, index: i32, out: i32| -> Result<i32, Error> {
            let found = usize::try_from(index).ok().and_then(|i| caller.data().input.touches.get(i).copied());
            let (xy, id) = found.map_or(([0.0; 2], 0), |t| (t.position, i32::try_from(t.id).unwrap_or(i32::MAX)));
            let bytes: Vec<u8> = xy.iter().flat_map(|v| v.to_le_bytes()).collect();
            write_guest(&mut caller, out, &bytes, "touch_point")?;
            Ok(id)
        })?;
        linker.func_wrap("bayleaf", "gesture", |caller: Caller<'_, HostState>, kind: i32| -> f32 {
            crate::touch::gesture_value(&caller.data().input.gestures, kind)
        })?;
        linker.func_wrap("bayleaf", "gesture_at", |mut caller: Caller<'_, HostState>, out: i32| -> Result<i32, Error> {
            let at = caller.data().input.gestures.at;
            let bytes: Vec<u8> = at.unwrap_or([0.0; 2]).iter().flat_map(|v| v.to_le_bytes()).collect();
            write_guest(&mut caller, out, &bytes, "gesture_at")?;
            Ok(i32::from(at.is_some()))
        })?;
        linker.func_wrap("bayleaf", "gravity", |mut caller: Caller<'_, HostState>, out: i32| -> Result<i32, Error> {
            let gravity = caller.data().world.gravity;
            let bytes: Vec<u8> = gravity.iter().flat_map(|v| v.to_le_bytes()).collect();
            write_guest(&mut caller, out, &bytes, "gravity")?;
            Ok(i32::from(gravity != [0.0; 3]))
        })?;
        linker.func_wrap("bayleaf", "pointer_over_interface", |caller: Caller<'_, HostState>| -> i32 { i32::from(caller.data().input.over_interface) })?;
        linker.func_wrap("bayleaf", "pointer_locked", |caller: Caller<'_, HostState>| -> i32 { i32::from(caller.data().input.pointer_locked) })?;
        linker.func_wrap("bayleaf", "pointer_lock", |mut caller: Caller<'_, HostState>, on: i32| -> i32 {
            let state = caller.data_mut();
            if state.requests.len() >= MAX_REQUESTS_PER_CALL {
                return 0;
            }
            let by = state.object;
            state.requests.push(Request::PointerLock { by, on: on != 0 });
            1
        })?;
        linker.func_wrap("bayleaf", "pointer_motion", |mut caller: Caller<'_, HostState>, out: i32| -> Result<i32, Error> {
            let (motion, locked) = (caller.data().input.motion_raw, caller.data().input.pointer_locked);
            let bytes: Vec<u8> = motion.iter().flat_map(|v| v.to_le_bytes()).collect();
            write_guest(&mut caller, out, &bytes, "pointer_motion")?;
            Ok(i32::from(locked))
        })?;
        // Power for visual scripts, which WebAssembly has no instruction for.
        linker.func_wrap("bayleaf", "math_pow", |_: Caller<'_, HostState>, base: f32, exponent: f32| -> f32 { base.powf(exponent) })?;
        linker.func_wrap("bayleaf", "mouse_down", |caller: Caller<'_, HostState>, button: i32| -> i32 {
            match u32::try_from(button) {
                Ok(b) if b < 3 => i32::from((caller.data().input.buttons >> b) & 1),
                _ => 0,
            }
        })?;
        linker.func_wrap("bayleaf", "apply_impulse", |mut caller: Caller<'_, HostState>, handle: i32, x: f32, y: f32, z: f32| -> Result<i32, Error> {
            physics_request(&mut caller, "apply_impulse", handle, [x, y, z], |by, object, impulse| Request::Push { by, object, impulse })
        })?;
        linker.func_wrap("bayleaf", "set_velocity", |mut caller: Caller<'_, HostState>, handle: i32, x: f32, y: f32, z: f32| -> Result<i32, Error> {
            physics_request(&mut caller, "set_velocity", handle, [x, y, z], |by, object, velocity| Request::SetVelocity { by, object, velocity })
        })?;
        linker.func_wrap(
            "bayleaf",
            "state_get",
            |mut caller: Caller<'_, HostState>, scope: i32, handle: i32, ptr: i32, len: i32, out: i32| -> Result<i32, Error> {
                let name = read_text(&mut caller, ptr, len, 64).map_err(|m| fault(&mut caller, format!("state_get: {m}")))?;
                let value = state_scope(&mut caller, "state_get", scope, handle)?.and_then(|scope| caller.data().state_value(scope, &name));
                write_guest(&mut caller, out, &value.unwrap_or(0.0).to_le_bytes(), "state_get")?;
                Ok(i32::from(value.is_some()))
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "state_set",
            |mut caller: Caller<'_, HostState>, scope: i32, handle: i32, ptr: i32, len: i32, value: f64| -> Result<i32, Error> {
                let name = read_text(&mut caller, ptr, len, 64).map_err(|m| fault(&mut caller, format!("state_set: {m}")))?;
                let scope = state_scope(&mut caller, "state_set", scope, handle)?;
                let stored = scope.is_some_and(|scope| caller.data_mut().set_state_value(scope, &name, value));
                Ok(i32::from(stored))
            },
        )?;
        linker.func_wrap("bayleaf", "game_end", |mut caller: Caller<'_, HostState>, won: i32| -> i32 { i32::from(caller.data_mut().end_game(won != 0)) })?;
        linker.func_wrap("bayleaf", "action", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> Result<f32, Error> {
            // `map/action`: two names of up to 64 bytes and the slash.
            let name = read_text(&mut caller, ptr, len, 129).map_err(|m| fault(&mut caller, format!("action: {m}")))?;
            let state = caller.data();
            Ok(actions::lock(&state.input_maps).of(state.object).map_or(0.0, |maps| maps.value(&name, &state.input)))
        })?;
        linker.func_wrap("bayleaf", "action_state", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> Result<i32, Error> {
            let name = read_text(&mut caller, ptr, len, 129).map_err(|m| fault(&mut caller, format!("action_state: {m}")))?;
            let state = caller.data();
            Ok(actions::lock(&state.input_maps).of(state.object).map_or(0, |maps| maps.state(&name)))
        })?;
        linker.func_wrap("bayleaf", "input_map_set", |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32| -> Result<i32, Error> {
            let name = read_text(&mut caller, ptr, len, 64).map_err(|m| fault(&mut caller, format!("input_map_set: {m}")))?;
            // 0 is the project's map; a handle an object with its own Input Map.
            let object = match handle {
                0 => None,
                _ => match caller.data().world.object(handle) {
                    Some((id, _)) => Some(id),
                    None => return Err(fault(&mut caller, format!("input_map_set: there is no object with handle {handle}"))),
                },
            };
            Ok(i32::from(caller.data_mut().switch_input_map(object, &name)))
        })?;
        linker.func_wrap("bayleaf", "binding_listen", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32, slot: i32| -> Result<i32, Error> {
            let name = read_text(&mut caller, ptr, len, 129).map_err(|m| fault(&mut caller, format!("binding_listen: {m}")))?;
            let Ok(slot) = usize::try_from(slot) else { return Ok(0) };
            Ok(i32::from(caller.data_mut().rebind(actions::RebindAsk::Listen(name, slot))))
        })?;
        linker.func_wrap("bayleaf", "binding_cancel", |mut caller: Caller<'_, HostState>| -> i32 {
            i32::from(caller.data_mut().rebind(actions::RebindAsk::Cancel))
        })?;
        linker.func_wrap("bayleaf", "binding_listening", |caller: Caller<'_, HostState>| -> i32 {
            let state = caller.data();
            i32::from(actions::lock(&state.input_maps).of(state.object).is_some_and(|s| s.listening().is_some()))
        })?;
        linker.func_wrap("bayleaf", "binding_reset", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> Result<i32, Error> {
            let name = read_text(&mut caller, ptr, len, 129).map_err(|m| fault(&mut caller, format!("binding_reset: {m}")))?;
            let ask = actions::RebindAsk::Reset((!name.is_empty()).then_some(name));
            Ok(i32::from(caller.data_mut().rebind(ask)))
        })?;
        linker.func_wrap(
            "bayleaf",
            "binding_get",
            |mut caller: Caller<'_, HostState>, ptr: i32, len: i32, index: i32, readable: i32, out: i32, cap: i32| -> Result<i32, Error> {
                let name = read_text(&mut caller, ptr, len, 129).map_err(|m| fault(&mut caller, format!("binding_get: {m}")))?;
                let found = {
                    let data = caller.data();
                    let maps = actions::lock(&data.input_maps);
                    maps.of(data.object)
                        .and_then(|s| s.resolve(&name).and_then(|full| s.maps().actions().iter().find(|a| a.full_name() == full).map(|a| a.bindings.clone())))
                };
                let Some(bindings) = found else { return Ok(-1) };
                if index < 0 {
                    return Ok(i32::try_from(bindings.len()).unwrap_or(i32::MAX));
                }
                let Some(binding) = usize::try_from(index).ok().and_then(|i| bindings.get(i)) else { return Ok(-1) };
                let text = if readable != 0 { binding.label() } else { binding.text() };
                write_text_out(&mut caller, out, cap, &text, "binding_get")
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "binding_conflicts",
            |mut caller: Caller<'_, HostState>, ptr: i32, len: i32, out: i32, cap: i32| -> Result<i32, Error> {
                let name = read_text(&mut caller, ptr, len, 129).map_err(|m| fault(&mut caller, format!("binding_conflicts: {m}")))?;
                let found = {
                    let data = caller.data();
                    let maps = actions::lock(&data.input_maps);
                    maps.of(data.object).and_then(|s| s.resolve(&name).map(|full| s.maps().conflicts(&full)))
                };
                let Some(conflicts) = found else { return Ok(-1) };
                let mut names: Vec<String> = conflicts.into_iter().map(|(action, _)| action).collect();
                names.dedup();
                write_text_out(&mut caller, out, cap, &names.join(", "), "binding_conflicts")
            },
        )?;
        linker.func_wrap("bayleaf", "character_walk", |mut caller: Caller<'_, HostState>, handle: i32, x: f32, y: f32, z: f32| -> Result<i32, Error> {
            physics_request(&mut caller, "character_walk", handle, [x, y, z], |by, object, velocity| Request::Walk { by, object, velocity })
        })?;
        linker.func_wrap("bayleaf", "character_jump", |mut caller: Caller<'_, HostState>, handle: i32, speed: f32| -> Result<i32, Error> {
            physics_request(&mut caller, "character_jump", handle, [speed, 0.0, 0.0], |by, object, v| Request::Jump { by, object, speed: v[0] })
        })?;
        linker.func_wrap("bayleaf", "character_drop_through", |mut caller: Caller<'_, HostState>, handle: i32, seconds: f32| -> Result<i32, Error> {
            physics_request(&mut caller, "character_drop_through", handle, [seconds, 0.0, 0.0], |by, object, v| Request::DropThrough {
                by,
                object,
                seconds: v[0],
            })
        })?;
        linker.func_wrap("bayleaf", "character_velocity", |mut caller: Caller<'_, HostState>, handle: i32, out: i32| -> Result<i32, Error> {
            let Some((object, _)) = caller.data().world.object(handle) else {
                return Err(fault(&mut caller, format!("character_velocity: there is no object with handle {handle}")));
            };
            let found = caller.data().carried.get(&object).copied();
            let bytes: Vec<u8> = found.unwrap_or([0.0; 3]).iter().flat_map(|v| v.to_le_bytes()).collect();
            write_guest(&mut caller, out, &bytes, "character_velocity")?;
            Ok(i32::from(found.is_some()))
        })?;
        linker.func_wrap(
            "bayleaf",
            "character_set_velocity",
            |mut caller: Caller<'_, HostState>, handle: i32, x: f32, y: f32, z: f32| -> Result<i32, Error> {
                physics_request(&mut caller, "character_set_velocity", handle, [x, y, z], |by, object, velocity| Request::CharacterVelocity {
                    by,
                    object,
                    velocity,
                    add: false,
                })
            },
        )?;
        linker.func_wrap("bayleaf", "character_push", |mut caller: Caller<'_, HostState>, handle: i32, x: f32, y: f32, z: f32| -> Result<i32, Error> {
            physics_request(&mut caller, "character_push", handle, [x, y, z], |by, object, velocity| Request::CharacterVelocity {
                by,
                object,
                velocity,
                add: true,
            })
        })?;
        linker.func_wrap("bayleaf", "character_grounded", |mut caller: Caller<'_, HostState>, handle: i32| -> Result<i32, Error> {
            let Some((object, _)) = caller.data().world.object(handle) else {
                return Err(fault(&mut caller, format!("character_grounded: there is no object with handle {handle}")));
            };
            Ok(i32::from(caller.data().grounded.contains(&object)))
        })?;
        linker.func_wrap("bayleaf", "nav_move_to", |mut caller: Caller<'_, HostState>, handle: i32, x: f32, y: f32, z: f32| -> Result<i32, Error> {
            physics_request(&mut caller, "nav_move_to", handle, [x, y, z], |by, object, to| Request::MoveTo { by, object, to })
        })?;
        linker.func_wrap("bayleaf", "nav_stop", |mut caller: Caller<'_, HostState>, handle: i32| -> Result<i32, Error> {
            physics_request(&mut caller, "nav_stop", handle, [0.0; 3], |by, object, _| Request::StopMoving { by, object })
        })?;
        linker.func_wrap("bayleaf", "nav_status", |mut caller: Caller<'_, HostState>, handle: i32| -> Result<i32, Error> {
            let Some((object, _)) = caller.data().world.object(handle) else {
                return Err(fault(&mut caller, format!("nav_status: there is no object with handle {handle}")));
            };
            Ok(caller.data().navigation.status.get(&object).copied().unwrap_or(0))
        })?;
        linker.func_wrap("bayleaf", "nav_path", |mut caller: Caller<'_, HostState>, at: i32, out: i32, cap: i32| -> Result<i32, Error> {
            let bytes = read_guest(&mut caller, at, 24, 24).map_err(|m| fault(&mut caller, format!("nav_path: {m}")))?;
            let v: Vec<f32> = bytes.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect();
            let Ok(cap) = usize::try_from(cap) else { return Err(fault(&mut caller, "nav_path: give room for 0 or more corners".to_owned())) };
            if !v.iter().all(|c| c.is_finite()) || cap > MAX_PATH_CORNERS {
                return Err(fault(&mut caller, format!("nav_path: give finite points and room for 0 to {MAX_PATH_CORNERS} corners")));
            }
            let (from, to) = ([v[0], v[1], v[2]].map(f64::from), [v[3], v[4], v[5]].map(f64::from));
            let found = caller.data().navigation.paths.as_ref().and_then(|find| find(from, to));
            let Some(corners) = found else { return Ok(-1) };
            let bytes: Vec<u8> = corners.iter().take(cap).flat_map(|p| p.map(|c| c as f32)).flat_map(f32::to_le_bytes).collect();
            write_guest(&mut caller, out, &bytes, "nav_path")?;
            Ok(i32::try_from(corners.len()).unwrap_or(i32::MAX))
        })?;
        linker.func_wrap("bayleaf", "spline_sample", |mut caller: Caller<'_, HostState>, handle: i32, distance: f32, out: i32| -> Result<i32, Error> {
            let Some(object) = caller.data().world.get(handle).map(|(id, _)| id) else {
                return Err(fault(&mut caller, format!("spline_sample: there is no object with handle {handle}")));
            };
            if !distance.is_finite() {
                return Err(fault(&mut caller, "spline_sample: the distance must be a finite number".to_owned()));
            }
            let found = caller.data().splines.sample.as_ref().and_then(|sample| sample(object, f64::from(distance)));
            let values: [f32; 10] = found.map_or([0.0; 10], |s| {
                let [x, y, z] = s.position.map(|v| v as f32);
                let ([dx, dy, dz], [ux, uy, uz]) = (s.direction, s.up);
                [x, y, z, dx, dy, dz, ux, uy, uz, s.length as f32]
            });
            let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
            write_guest(&mut caller, out, &bytes, "spline_sample")?;
            Ok(i32::from(found.is_some()))
        })?;
        linker.func_wrap("bayleaf", "velocity_of", |mut caller: Caller<'_, HostState>, handle: i32, out: i32| -> Result<i32, Error> {
            let Some(object) = caller.data().world.get(handle).map(|(id, _)| id) else {
                return Err(fault(&mut caller, format!("velocity_of: there is no object with handle {handle}")));
            };
            let found = caller.data().velocities.get(&object).copied();
            let bytes: Vec<u8> = found.unwrap_or([0.0; 3]).iter().flat_map(|v| v.to_le_bytes()).collect();
            write_guest(&mut caller, out, &bytes, "velocity_of")?;
            Ok(i32::from(found.is_some()))
        })?;
        linker.func_wrap(
            "bayleaf",
            "raycast",
            |mut caller: Caller<'_, HostState>, ox: f32, oy: f32, oz: f32, dx: f32, dy: f32, dz: f32, max: f32, out: i32| -> Result<i32, Error> {
                let (origin, direction) = (Vec3::new(ox, oy, oz).as_dvec3(), Vec3::new(dx, dy, dz).as_dvec3());
                if !(origin.is_finite() && direction.is_finite() && max.is_finite()) || direction.length_squared() < 1e-12 || max < 0.0 {
                    return Err(fault(&mut caller, "raycast: give a finite origin, a direction that is not zero, and a distance of 0 or more".to_owned()));
                }
                let direction = direction.normalize();
                let state = caller.data();
                let hit = state.world.raycast(origin, direction, f64::from(max), state.object);
                let (handle, values) = match hit {
                    Some((index, distance)) => {
                        let point = (origin + direction * distance).as_vec3();
                        (index as i32 + 1, [distance as f32, point.x, point.y, point.z])
                    }
                    None => (0, [0.0; 4]),
                };
                let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
                write_guest(&mut caller, out, &bytes, "raycast")?;
                Ok(handle)
            },
        )?;
        linker.func_wrap("bayleaf", "sweep", |mut caller: Caller<'_, HostState>, at: i32, out: i32| -> Result<i32, Error> {
            let bytes = read_guest(&mut caller, at, 32, 32).map_err(|m| fault(&mut caller, format!("sweep: {m}")))?;
            let mut values = [0.0f32; 8];
            for (value, chunk) in values.iter_mut().zip(bytes.as_chunks::<4>().0) {
                *value = f32::from_le_bytes(*chunk);
            }
            let [ox, oy, oz, dx, dy, dz, radius, max] = values.map(f64::from);
            let (origin, direction) = (DVec3::new(ox, oy, oz), DVec3::new(dx, dy, dz));
            if !values.iter().all(|v| v.is_finite()) || direction.length_squared() < 1e-12 || radius < 0.0 || max < 0.0 {
                return Err(fault(
                    &mut caller,
                    "sweep: give a finite origin, a direction that is not zero, and a radius and a distance of 0 or more".to_owned(),
                ));
            }
            let direction = direction.normalize();
            let state = caller.data();
            let (handle, values) = match state.world.sweep(origin, direction, radius, max, state.object) {
                Some((index, distance, point)) => {
                    let point = point.as_vec3();
                    (index as i32 + 1, [distance as f32, point.x, point.y, point.z])
                }
                None => (0, [0.0; 4]),
            };
            let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
            write_guest(&mut caller, out, &bytes, "sweep")?;
            Ok(handle)
        })?;
        linker.func_wrap("bayleaf", "overlap", |mut caller: Caller<'_, HostState>, kind: i32, layers: i32, at: i32, out: i32, cap: i32| -> Result<i32, Error> {
            let bytes = read_guest(&mut caller, at, 36, 36).map_err(|m| fault(&mut caller, format!("overlap: {m}")))?;
            let mut values = [0.0f32; 9];
            for (value, chunk) in values.iter_mut().zip(bytes.as_chunks::<4>().0) {
                *value = f32::from_le_bytes(*chunk);
            }
            let [cx, cy, cz, sx, sy, sz, rx, ry, rz] = values;
            let area = match kind {
                0 if sx > 0.0 => Some(crate::AreaKind::Ball(f64::from(sx))),
                1 if sx > 0.0 && sy > 0.0 && sz > 0.0 => Some(crate::AreaKind::Box(DVec3::new(f64::from(sx), f64::from(sy), f64::from(sz)) * 0.5)),
                2 if sx > 0.0 && sy > 0.0 => Some(crate::AreaKind::Capsule((f64::from(sy) * 0.5 - f64::from(sx)).max(0.0), f64::from(sx))),
                _ => None,
            };
            let (Some(kind), true, Ok(cap)) = (area, values.iter().all(|v| v.is_finite()), usize::try_from(cap)) else {
                return Err(fault(
                    &mut caller,
                    "overlap: give a kind of 0 (ball), 1 (box) or 2 (capsule), a finite centre, size and rotation, sizes above 0, and room for 0 or more objects".to_owned(),
                ));
            };
            let place = bayleaf_scene::components::Transform { position: [cx, cy, cz].map(f64::from), rotation: [rx, ry, rz], scale: [1.0; 3] };
            let area = crate::Area { kind, pose: place.matrix() };
            let state = caller.data();
            let found = state.world.overlap(&area, state.object, layers as u32);
            let bytes: Vec<u8> = found.iter().take(cap).flat_map(|index| (*index as i32 + 1).to_le_bytes()).collect();
            write_guest(&mut caller, out, &bytes, "overlap")?;
            Ok(i32::try_from(found.len()).unwrap_or(i32::MAX))
        })?;
        linker.func_wrap("bayleaf", "raycast_all", |mut caller: Caller<'_, HostState>, at: i32, layers: i32, out: i32, cap: i32| -> Result<i32, Error> {
            let bytes = read_guest(&mut caller, at, 32, 32).map_err(|m| fault(&mut caller, format!("raycast_all: {m}")))?;
            let mut values = [0.0f32; 8];
            for (value, chunk) in values.iter_mut().zip(bytes.as_chunks::<4>().0) {
                *value = f32::from_le_bytes(*chunk);
            }
            let [ox, oy, oz, dx, dy, dz, radius, max] = values.map(f64::from);
            let (origin, direction) = (DVec3::new(ox, oy, oz), DVec3::new(dx, dy, dz));
            let fine = values.iter().all(|v| v.is_finite()) && direction.length_squared() >= 1e-12 && radius >= 0.0 && max >= 0.0;
            let (true, Ok(cap)) = (fine, usize::try_from(cap)) else {
                return Err(fault(
                    &mut caller,
                    "raycast_all: give a finite origin, a direction that is not zero, a radius and a distance of 0 or more, and room for 0 or more hits"
                        .to_owned(),
                ));
            };
            let state = caller.data();
            let hits = state.world.hits(origin, direction.normalize(), radius, max, state.object, layers as u32);
            let mut bytes = Vec::with_capacity(hits.len().min(cap) * 20);
            for (index, distance, point) in hits.iter().take(cap) {
                bytes.extend((*index as i32 + 1).to_le_bytes());
                for v in [*distance as f32, point.x as f32, point.y as f32, point.z as f32] {
                    bytes.extend(v.to_le_bytes());
                }
            }
            write_guest(&mut caller, out, &bytes, "raycast_all")?;
            Ok(i32::try_from(hits.len()).unwrap_or(i32::MAX))
        })?;
        linker.func_wrap("bayleaf", "layer_of", |mut caller: Caller<'_, HostState>, handle: i32| -> Result<i32, Error> {
            let Some((_, index)) = caller.data().world.object(handle) else {
                return Err(fault(&mut caller, format!("layer_of: there is no object with handle {handle}")));
            };
            Ok(i32::from(caller.data().world.layer(index)))
        })?;
        linker.func_wrap("bayleaf", "layer_set", |mut caller: Caller<'_, HostState>, handle: i32, layer: i32| -> Result<i32, Error> {
            let Some(layer) = u8::try_from(layer).ok().filter(|l| *l < bayleaf_scene::components::LAYERS) else {
                return Err(fault(&mut caller, format!("layer_set: there is no layer {layer}; layers are 0 to 31")));
            };
            let Some((object, _)) = caller.data().world.object(handle) else {
                return Err(fault(&mut caller, format!("layer_set: there is no object with handle {handle}")));
            };
            let state = caller.data_mut();
            if state.requests.len() >= MAX_REQUESTS_PER_CALL {
                return Ok(0);
            }
            let by = state.object;
            state.requests.push(Request::SetLayer { by, object, layer });
            Ok(1)
        })?;
        linker.func_wrap("bayleaf", "active_of", |mut caller: Caller<'_, HostState>, handle: i32| -> Result<i32, Error> {
            let Some((_, index)) = caller.data().world.object(handle) else {
                return Err(fault(&mut caller, format!("active_of: there is no object with handle {handle}")));
            };
            Ok(i32::from(caller.data().world.active(index, true)))
        })?;
        linker.func_wrap("bayleaf", "active_in_world", |mut caller: Caller<'_, HostState>, handle: i32| -> Result<i32, Error> {
            let Some((_, index)) = caller.data().world.object(handle) else {
                return Err(fault(&mut caller, format!("active_in_world: there is no object with handle {handle}")));
            };
            Ok(i32::from(caller.data().world.active(index, false)))
        })?;
        linker.func_wrap("bayleaf", "active_set", |mut caller: Caller<'_, HostState>, handle: i32, on: i32| -> Result<i32, Error> {
            let Some((object, _)) = caller.data().world.object(handle) else {
                return Err(fault(&mut caller, format!("active_set: there is no object with handle {handle}")));
            };
            let state = caller.data_mut();
            if state.requests.len() >= MAX_REQUESTS_PER_CALL {
                return Ok(0);
            }
            let by = state.object;
            state.requests.push(Request::SetActive { by, object, active: on != 0 });
            Ok(1)
        })?;
        linker.func_wrap("bayleaf", "sprite_image", |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32| -> Result<i32, Error> {
            let image = read_text(&mut caller, ptr, len, 512).map_err(|m| fault(&mut caller, format!("sprite_image: {m}")))?.replace('\\', "/");
            let lower = image.to_ascii_lowercase();
            if !(image.is_empty() || [".png", ".jpg", ".jpeg"].iter().any(|e| lower.ends_with(e))) {
                return Err(fault(&mut caller, format!("sprite_image: {image:?} is not a PNG or JPEG image (or empty, for none)")));
            }
            let Some((object, _)) = caller.data().world.object(handle) else {
                return Err(fault(&mut caller, format!("sprite_image: there is no object with handle {handle}")));
            };
            let state = caller.data_mut();
            if state.requests.len() >= MAX_REQUESTS_PER_CALL {
                return Ok(0);
            }
            let by = state.object;
            state.requests.push(Request::SpriteImage { by, object, image });
            Ok(1)
        })?;
        linker.func_wrap("bayleaf", "picture_refresh", |mut caller: Caller<'_, HostState>, handle: i32| -> Result<i32, Error> {
            let Some((object, _)) = caller.data().world.object(handle) else {
                return Err(fault(&mut caller, format!("picture_refresh: there is no object with handle {handle}")));
            };
            let state = caller.data_mut();
            if state.requests.len() >= MAX_REQUESTS_PER_CALL {
                return Ok(0);
            }
            let by = state.object;
            state.requests.push(Request::RefreshPicture { by, object });
            Ok(1)
        })?;
        linker.func_wrap("bayleaf", "layer_named", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> Result<i32, Error> {
            let name = read_text(&mut caller, ptr, len, 256).map_err(|m| fault(&mut caller, format!("layer_named: {m}")))?;
            Ok(caller.data().world.layer_named(&name).map_or(-1, i32::from))
        })?;
        linker.func_wrap("bayleaf", "layer_name", |mut caller: Caller<'_, HostState>, layer: i32, out: i32, cap: i32| -> Result<i32, Error> {
            let name = usize::try_from(layer).ok().and_then(|l| caller.data().world.layer_names.get(l).cloned()).unwrap_or_default();
            write_text(&mut caller, Some(EventArg::Text(name)), out, cap, "layer_name")
        })?;
        linker.func_wrap("bayleaf", "layer_mask", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> Result<i32, Error> {
            let names = read_text(&mut caller, ptr, len, 4096).map_err(|m| fault(&mut caller, format!("layer_mask: {m}")))?;
            let mut mask = 0u32;
            for name in names.split(',').map(str::trim).filter(|n| !n.is_empty()) {
                match caller.data().world.layer_named(name) {
                    Some(layer) => mask |= 1 << layer,
                    None => return Err(fault(&mut caller, format!("layer_mask: the project has no layer named {name:?}"))),
                }
            }
            Ok(if names.trim().is_empty() { -1 } else { mask as i32 })
        })?;
        linker.func_wrap("bayleaf", "lighting_get", |mut caller: Caller<'_, HostState>, f_ptr: i32, f_len: i32, out: i32| -> Result<i32, Error> {
            let field = read_text(&mut caller, f_ptr, f_len, 256).map_err(|m| fault(&mut caller, format!("lighting_get: {m}")))?;
            let numbers = crate::LIGHTING_FIELDS.contains(&field.as_str()).then(|| caller.data().world.lighting.get(&field).and_then(field_numbers)).flatten();
            let bytes: Vec<u8> = numbers.unwrap_or([0.0; 3]).iter().flat_map(|v| v.to_le_bytes()).collect();
            write_guest(&mut caller, out, &bytes, "lighting_get")?;
            Ok(i32::from(numbers.is_some()))
        })?;
        linker.func_wrap("bayleaf", "lighting_set", |mut caller: Caller<'_, HostState>, f_ptr: i32, f_len: i32, ptr: i32| -> Result<i32, Error> {
            let field = read_text(&mut caller, f_ptr, f_len, 256).map_err(|m| fault(&mut caller, format!("lighting_set: {m}")))?;
            let bytes = read_guest(&mut caller, ptr, 12, 12).map_err(|m| fault(&mut caller, format!("lighting_set: {m}")))?;
            let mut value = [0.0f32; 3];
            for (slot, chunk) in value.iter_mut().zip(bytes.as_chunks::<4>().0) {
                *slot = f32::from_le_bytes(*chunk);
            }
            if !value.iter().all(|v| v.is_finite()) {
                return Err(fault(&mut caller, "lighting_set: give finite numbers".to_owned()));
            }
            let state = caller.data_mut();
            if !crate::LIGHTING_FIELDS.contains(&field.as_str()) || state.requests.len() >= MAX_REQUESTS_PER_CALL {
                return Ok(0);
            }
            let by = state.object;
            state.requests.push(Request::SetLighting { by, field, value });
            Ok(1)
        })?;
        linker.func_wrap("bayleaf", "pad_connected", |caller: Caller<'_, HostState>| -> i32 { i32::from(caller.data().input.pad.is_some()) })?;
        linker.func_wrap("bayleaf", "pad_can_vibrate", |caller: Caller<'_, HostState>| -> i32 {
            let input = &caller.data().input;
            i32::from(input.pad.is_some() && input.pad_vibrates)
        })?;
        linker.func_wrap("bayleaf", "pad_vibrate", |mut caller: Caller<'_, HostState>, strong: f32, weak: f32, seconds: f32| -> Result<i32, Error> {
            if !(strong.is_finite() && weak.is_finite() && seconds.is_finite()) {
                return Err(fault(&mut caller, "pad_vibrate: give finite numbers".to_owned()));
            }
            let state = caller.data_mut();
            if state.input.pad.is_none() || !state.input.pad_vibrates {
                return Ok(-1);
            }
            if state.requests.len() >= MAX_REQUESTS_PER_CALL {
                return Ok(0);
            }
            let by = state.object;
            let (strong, weak, seconds) = (strong.clamp(0.0, 1.0), weak.clamp(0.0, 1.0), seconds.clamp(0.0, crate::MAX_VIBRATION_SECONDS));
            state.requests.push(Request::Vibrate { by, strong, weak, seconds });
            Ok(1)
        })?;
        linker.func_wrap("bayleaf", "pad_axis", |caller: Caller<'_, HostState>, index: i32| -> f32 {
            let pad = caller.data().input.pad.unwrap_or_default();
            usize::try_from(index).ok().and_then(|i| pad.axes.get(i).copied()).unwrap_or(0.0)
        })?;
        linker.func_wrap("bayleaf", "pad_button", |caller: Caller<'_, HostState>, index: i32| -> i32 {
            let pad = caller.data().input.pad.unwrap_or_default();
            match u32::try_from(index) {
                Ok(b) if b < 32 => i32::from((pad.buttons >> b) & 1 == 1),
                _ => 0,
            }
        })?;
        linker.func_wrap("bayleaf", "self_handle", |caller: Caller<'_, HostState>| -> i32 {
            let state = caller.data();
            state.world.handle_of(state.object)
        })?;
        linker.func_wrap("bayleaf", "find", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> Result<i32, Error> {
            let name = read_text(&mut caller, ptr, len, 256).map_err(|m| fault(&mut caller, format!("find: {m}")))?;
            Ok(caller.data().world.find(&name))
        })?;
        linker.func_wrap("bayleaf", "find_with", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32, index: i32| -> Result<i32, Error> {
            let kind = read_text(&mut caller, ptr, len, 256).map_err(|m| fault(&mut caller, format!("find_with: {m}")))?;
            let Ok(index) = usize::try_from(index) else { return Ok(0) };
            Ok(caller.data().world.with_kind(&kind).nth(index).unwrap_or(0))
        })?;
        linker.func_wrap(
            "bayleaf",
            "component_get",
            |mut caller: Caller<'_, HostState>, handle: i32, c_ptr: i32, c_len: i32, f_ptr: i32, f_len: i32, out: i32| -> Result<i32, Error> {
                let component = read_text(&mut caller, c_ptr, c_len, 256).map_err(|m| fault(&mut caller, format!("component_get: {m}")))?;
                let field = read_text(&mut caller, f_ptr, f_len, 256).map_err(|m| fault(&mut caller, format!("component_get: {m}")))?;
                let world = Arc::clone(&caller.data().world);
                let numbers = match readable_component(&component) {
                    Some(name) => {
                        let value = world.object(handle).and_then(|(_, index)| world.fields.get(index)?.iter().find(|(n, _)| *n == name).map(|(_, v)| v));
                        // An empty field asks only whether the object has the component.
                        match value {
                            Some(_) if field.is_empty() => Some([0.0; 3]),
                            Some(v) => v.get(&field).and_then(|v| component_field_numbers(name, &field, v)),
                            None => None,
                        }
                    }
                    // A script on the object, by its name: its properties are numbers.
                    None => {
                        let key = kind_key(&component);
                        let script = world.object(handle).and_then(|(id, _)| world.scripts.get(&id)?.iter().find(|s| s.answers(&world.bases, &key)));
                        match script {
                            Some(_) if field.is_empty() => Some([0.0; 3]),
                            Some(s) => s.properties.get(&field).and_then(|(_, v)| v.numbers()),
                            None => None,
                        }
                    }
                };
                let bytes: Vec<u8> = numbers.unwrap_or([0.0; 3]).iter().flat_map(|v| v.to_le_bytes()).collect();
                write_guest(&mut caller, out, &bytes, "component_get")?;
                Ok(i32::from(numbers.is_some()))
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "component_set",
            |mut caller: Caller<'_, HostState>, handle: i32, c_ptr: i32, c_len: i32, f_ptr: i32, f_len: i32, ptr: i32| -> Result<i32, Error> {
                let component = read_text(&mut caller, c_ptr, c_len, 256).map_err(|m| fault(&mut caller, format!("component_set: {m}")))?;
                let field = read_text(&mut caller, f_ptr, f_len, 256).map_err(|m| fault(&mut caller, format!("component_set: {m}")))?;
                let bytes = read_guest(&mut caller, ptr, 12, 12).map_err(|m| fault(&mut caller, format!("component_set: {m}")))?;
                let mut value = [0.0f32; 3];
                for (slot, chunk) in value.iter_mut().zip(bytes.as_chunks::<4>().0) {
                    *slot = f32::from_le_bytes(*chunk);
                }
                let [x, y, z] = value;
                if ![x, y, z].iter().all(|v| v.is_finite()) {
                    return Err(fault(&mut caller, "component_set: give finite numbers".to_owned()));
                }
                let world = Arc::clone(&caller.data().world);
                let Some((object, index)) = world.object(handle) else { return Ok(0) };
                let who = world.get(handle).map(|(_, name)| name.clone()).unwrap_or_default();
                let Some(name) = readable_component(&component) else {
                    // A script on the object, by its name: set one of its properties after the step.
                    let key = kind_key(&component);
                    // Text and objects are not set through numbers.
                    let declares = world.scripts.get(&object).is_some_and(|scripts| {
                        scripts.iter().any(|s| {
                            s.answers(&world.bases, &key)
                                && s.properties.get(&field).is_some_and(|(ty, _)| PropertyValue::from_numbers(*ty, [0.0; 3]).is_some())
                        })
                    });
                    let state = caller.data_mut();
                    if !declares {
                        nothing_done(state, object, &component, &field, format!("{who} has no script {component} with a number property {field}"));
                        return Ok(0);
                    }
                    if state.property_writes.len() >= MAX_REQUESTS_PER_CALL {
                        return Ok(0);
                    }
                    state.property_writes.push(PropertyWrite { object, key, name: field, value: [x, y, z] });
                    return Ok(1);
                };
                let Some(def) = visual::COMPONENTS.iter().find(|c| c.name == name) else { return Ok(0) };
                if !def.settable() {
                    let label = def.label;
                    nothing_done(caller.data_mut(), object, name, &field, format!("{label} is read only while playing: physics reads it when play starts"));
                    return Ok(0);
                }
                let fields = world.fields.get(index).and_then(|fields| fields.iter().find(|(n, _)| *n == name));
                let settable = fields.and_then(|(_, v)| v.get(&field)).is_some_and(|v| component_field_numbers(name, &field, v).is_some());
                let state = caller.data_mut();
                if !settable {
                    let label = def.label;
                    let reason = if fields.is_none() { format!("{who} has no {label}") } else { format!("{label} has no number field {field}") };
                    nothing_done(state, object, name, &field, reason);
                    return Ok(0);
                }
                if let Some(names) = field_choices(name, &field)
                    && !(-0.5..names.len() as f32 - 0.5).contains(&x)
                {
                    let (label, last) = (def.label, names.len() - 1);
                    nothing_done(state, object, name, &field, format!("{label} {field} is a whole number from 0 to {last}: {}", names.join(", ")));
                    return Ok(0);
                }
                if state.requests.len() >= MAX_REQUESTS_PER_CALL {
                    return Ok(0);
                }
                let by = state.object;
                state.requests.push(Request::SetField { by, object, component: name, field, value: [x, y, z] });
                Ok(1)
            },
        )?;
        linker.func_wrap("bayleaf", "object_ref", |mut caller: Caller<'_, HostState>, handle: i32| -> Result<i32, Error> {
            let Some((id, _)) = caller.data().world.object(handle) else { return Ok(0) };
            let state = caller.data_mut();
            let index = match state.refs.iter().position(|r| *r == id) {
                Some(index) => index,
                None if state.refs.len() < MAX_OBJECT_REFS => {
                    state.refs.push(id);
                    state.refs.len() - 1
                }
                None => return Err(fault(&mut caller, format!("object_ref: a script keeps at most {MAX_OBJECT_REFS} objects"))),
            };
            Ok(i32::try_from(index + 1).unwrap_or(0))
        })?;
        linker.func_wrap("bayleaf", "object_of", |caller: Caller<'_, HostState>, reference: i32| -> i32 {
            let state = caller.data();
            usize::try_from(reference).ok().and_then(|r| r.checked_sub(1)).and_then(|i| state.refs.get(i)).map_or(0, |id| state.world.handle_of(*id))
        })?;
        linker.func_wrap("bayleaf", "name_of", |mut caller: Caller<'_, HostState>, handle: i32, out: i32, cap: i32| -> Result<i32, Error> {
            let name = caller.data().world.get(handle).map(|(_, name)| name.clone()).unwrap_or_default();
            let cap = usize::try_from(cap).map_err(|_| fault(&mut caller, "name_of: the room must not be negative".to_owned()))?;
            let bytes = name.as_bytes();
            write_guest(&mut caller, out, &bytes[..bytes.len().min(cap)], "name_of")?;
            Ok(i32::try_from(bytes.len()).unwrap_or(i32::MAX))
        })?;
        linker.func_wrap("bayleaf", "count_with", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> Result<i32, Error> {
            let kind = read_text(&mut caller, ptr, len, 256).map_err(|m| fault(&mut caller, format!("count_with: {m}")))?;
            Ok(i32::try_from(caller.data().world.with_kind(&kind).count()).unwrap_or(i32::MAX))
        })?;
        linker.func_wrap("bayleaf", "transform_get_of", |mut caller: Caller<'_, HostState>, handle: i32, out: i32| -> Result<(), Error> {
            let Some((object, index)) = caller.data().world.object(handle) else {
                return Err(fault(&mut caller, format!("transform_get_of: there is no object with handle {handle}")));
            };
            let (value, _) = caller.data().current(object, index);
            let bytes: Vec<u8> = value.iter().flat_map(|v| v.to_le_bytes()).collect();
            write_guest(&mut caller, out, &bytes, "transform_get_of")
        })?;
        linker.func_wrap("bayleaf", "transform_set_of", |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32| -> Result<(), Error> {
            let bytes = read_guest(&mut caller, ptr, 36, 36).map_err(|m| fault(&mut caller, format!("transform_set_of: {m}")))?;
            let mut values = [0.0f32; 9];
            for (value, chunk) in values.iter_mut().zip(bytes.as_chunks::<4>().0) {
                *value = f32::from_le_bytes(*chunk);
            }
            if !values.iter().all(|v| v.is_finite()) {
                return Err(fault(&mut caller, "transform_set_of: values must be finite numbers".to_owned()));
            }
            let Some((object, index)) = caller.data().world.object(handle) else {
                return Err(fault(&mut caller, format!("transform_set_of: there is no object with handle {handle}")));
            };
            let state = caller.data_mut();
            let (_, precise) = state.current(object, index);
            state.set(object, values, merged_position(&values, precise));
            Ok(())
        })?;
        linker.func_wrap("bayleaf", "parent_of", |caller: Caller<'_, HostState>, handle: i32| -> i32 {
            let world = &caller.data().world;
            world.object(handle).and_then(|(_, index)| world.layout()?.parents.get(index).copied().flatten()).map_or(0, |p| p as i32 + 1)
        })?;
        linker.func_wrap("bayleaf", "child_count", |caller: Caller<'_, HostState>, handle: i32| -> i32 {
            let world = &caller.data().world;
            world.object(handle).and_then(|(_, index)| world.layout()?.children.get(index).map(Vec::len)).map_or(0, |n| i32::try_from(n).unwrap_or(i32::MAX))
        })?;
        linker.func_wrap("bayleaf", "child_of", |caller: Caller<'_, HostState>, handle: i32, at: i32| -> i32 {
            let world = &caller.data().world;
            let Ok(at) = usize::try_from(at) else { return 0 };
            world.object(handle).and_then(|(_, index)| world.layout()?.children.get(index)?.get(at).copied()).map_or(0, |c| c as i32 + 1)
        })?;
        linker.func_wrap("bayleaf", "world_transform_of", |mut caller: Caller<'_, HostState>, handle: i32, out: i32| -> Result<i32, Error> {
            let found = caller.data().world.object(handle).map(|(_, index)| caller.data().world_matrix(index));
            let values = found.map_or([0.0; 9], |m| crate::abi_transform(&bayleaf_scene::components::Transform::from_matrix(m)));
            let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
            write_guest(&mut caller, out, &bytes, "world_transform_of")?;
            Ok(i32::from(found.is_some()))
        })?;
        linker.func_wrap("bayleaf", "world_axes_of", |mut caller: Caller<'_, HostState>, handle: i32, out: i32| -> Result<i32, Error> {
            let found = caller.data().world.object(handle).map(|(_, index)| caller.data().world_matrix(index));
            let axes = found.map_or([DVec3::ZERO; 3], |m| [m.x_axis, m.y_axis, -m.z_axis].map(|a| a.truncate().normalize_or_zero()));
            let bytes: Vec<u8> = axes.iter().flat_map(|a| a.to_array()).flat_map(|v| (v as f32).to_le_bytes()).collect();
            write_guest(&mut caller, out, &bytes, "world_axes_of")?;
            Ok(i32::from(found.is_some()))
        })?;
        linker.func_wrap("bayleaf", "world_place_of", |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32| -> Result<i32, Error> {
            let bytes = read_guest(&mut caller, ptr, 24, 24).map_err(|m| fault(&mut caller, format!("world_place_of: {m}")))?;
            let mut given = [0.0f32; 6];
            for (value, chunk) in given.iter_mut().zip(bytes.as_chunks::<4>().0) {
                *value = f32::from_le_bytes(*chunk);
            }
            if !given.iter().all(|v| v.is_finite()) {
                return Err(fault(&mut caller, "world_place_of: values must be finite numbers".to_owned()));
            }
            let Some((object, index)) = caller.data().world.object(handle) else { return Ok(0) };
            let state = caller.data_mut();
            let (values, _) = state.current(object, index);
            let parent = state.parent_matrix(index);
            let (_, turned, _) = parent.to_scale_rotation_translation();
            let [rx, ry, rz] = [given[3], given[4], given[5]].map(|d| f64::from(d).to_radians());
            let rotation = turned.inverse() * bayleaf_core::math::DQuat::from_euler(bayleaf_core::math::EulerRot::XYZ, rx, ry, rz);
            let position = parent.inverse().transform_point3(DVec3::new(f64::from(given[0]), f64::from(given[1]), f64::from(given[2])));
            let (ax, ay, az) = rotation.to_euler(bayleaf_core::math::EulerRot::XYZ);
            let local = bayleaf_scene::components::Transform {
                position: position.to_array(),
                rotation: [ax, ay, az].map(|a| a.to_degrees() as f32),
                scale: [values[6], values[7], values[8]],
            };
            if !local.is_finite() {
                // A parent scaled to nothing has no inside to place in.
                return Ok(0);
            }
            state.set(object, crate::abi_transform(&local), local.position);
            Ok(1)
        })?;
        linker.func_wrap("bayleaf", "spawn", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32, x: f32, y: f32, z: f32| -> Result<i32, Error> {
            let prefab = read_text(&mut caller, ptr, len, 512).map_err(|m| fault(&mut caller, format!("spawn: {m}")))?;
            if !prefab.ends_with(".bprefab") || ![x, y, z].iter().all(|v| v.is_finite()) {
                return Err(fault(&mut caller, "spawn: give a .bprefab path and a finite position".to_owned()));
            }
            let state = caller.data_mut();
            if state.requests.len() >= MAX_REQUESTS_PER_CALL {
                return Ok(0);
            }
            let by = state.object;
            state.requests.push(Request::Spawn { by, prefab, position: [x, y, z] });
            Ok(1)
        })?;
        for (name, action) in [("particles_play", crate::ParticleAction::Play), ("particles_stop", crate::ParticleAction::Stop)] {
            linker.func_wrap("bayleaf", name, move |mut caller: Caller<'_, HostState>, handle: i32| -> Result<i32, Error> {
                particles_request(&mut caller, name, handle, action)
            })?;
        }
        linker.func_wrap("bayleaf", "particles_burst", |mut caller: Caller<'_, HostState>, handle: i32, count: i32| -> Result<i32, Error> {
            let count = u32::try_from(count).map_err(|_| fault(&mut caller, "particles_burst: the count must not be negative".to_owned()))?;
            particles_request(&mut caller, "particles_burst", handle, crate::ParticleAction::Burst(count))
        })?;
        linker.func_wrap(
            "bayleaf",
            "animation_play",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, fade: f32, looping: i32| -> Result<i32, Error> {
                let clip = read_text(&mut caller, ptr, len, MAX_ANIMATION_NAME).map_err(|m| fault(&mut caller, format!("animation_play: {m}")))?;
                let fade = animation_fade(&mut caller, "animation_play", fade)?;
                animation_request(&mut caller, "animation_play", handle, crate::AnimationAction::Play { clip, fade, looping: looping != 0 })
            },
        )?;
        linker.func_wrap("bayleaf", "animation_stop", |mut caller: Caller<'_, HostState>, handle: i32, fade: f32| -> Result<i32, Error> {
            let fade = animation_fade(&mut caller, "animation_stop", fade)?;
            animation_request(&mut caller, "animation_stop", handle, crate::AnimationAction::Stop { fade })
        })?;
        linker.func_wrap(
            "bayleaf",
            "animation_number",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, value: f32| -> Result<i32, Error> {
                let name = read_text(&mut caller, ptr, len, MAX_ANIMATION_NAME).map_err(|m| fault(&mut caller, format!("animation_number: {m}")))?;
                if !value.is_finite() {
                    return Err(fault(&mut caller, "animation_number: the value must be a finite number".to_owned()));
                }
                animation_request(&mut caller, "animation_number", handle, crate::AnimationAction::Number { name, value })
            },
        )?;
        linker.func_wrap("bayleaf", "morph_set", |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, weight: f32| -> Result<i32, Error> {
            let name = read_text(&mut caller, ptr, len, MAX_ANIMATION_NAME).map_err(|m| fault(&mut caller, format!("morph_set: {m}")))?;
            if !weight.is_finite() || weight.abs() > 100.0 {
                return Err(fault(&mut caller, "morph_set: the weight must be a number from -100 to 100".to_owned()));
            }
            animation_request(&mut caller, "morph_set", handle, crate::AnimationAction::Morph { name, weight: Some(weight) })
        })?;
        linker.func_wrap("bayleaf", "morph_clear", |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32| -> Result<i32, Error> {
            let name = read_text(&mut caller, ptr, len, MAX_ANIMATION_NAME).map_err(|m| fault(&mut caller, format!("morph_clear: {m}")))?;
            animation_request(&mut caller, "morph_clear", handle, crate::AnimationAction::Morph { name, weight: None })
        })?;
        linker.func_wrap(
            "bayleaf",
            "animation_flag",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, value: i32| -> Result<i32, Error> {
                let name = read_text(&mut caller, ptr, len, MAX_ANIMATION_NAME).map_err(|m| fault(&mut caller, format!("animation_flag: {m}")))?;
                animation_request(&mut caller, "animation_flag", handle, crate::AnimationAction::Flag { name, value: value != 0 })
            },
        )?;
        linker.func_wrap("bayleaf", "animation_trigger", |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32| -> Result<i32, Error> {
            let name = read_text(&mut caller, ptr, len, MAX_ANIMATION_NAME).map_err(|m| fault(&mut caller, format!("animation_trigger: {m}")))?;
            animation_request(&mut caller, "animation_trigger", handle, crate::AnimationAction::Trigger { name })
        })?;
        linker.func_wrap(
            "bayleaf",
            "limb_weight",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, weight: f32| -> Result<i32, Error> {
                let joint = read_text(&mut caller, ptr, len, MAX_ANIMATION_NAME).map_err(|m| fault(&mut caller, format!("limb_weight: {m}")))?;
                if !(weight.is_finite() && (0.0..=1.0).contains(&weight)) {
                    return Err(fault(&mut caller, "limb_weight: the weight must be a number from 0 to 1".to_owned()));
                }
                animation_request(&mut caller, "limb_weight", handle, crate::AnimationAction::LimbWeight { joint, weight })
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "limb_target",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, target: i32| -> Result<i32, Error> {
                let joint = read_text(&mut caller, ptr, len, MAX_ANIMATION_NAME).map_err(|m| fault(&mut caller, format!("limb_target: {m}")))?;
                let target = match target {
                    0 => None,
                    handle => match caller.data().world.get(handle).map(|(id, _)| id) {
                        Some(id) => Some(id),
                        None => return Err(fault(&mut caller, format!("limb_target: there is no object with handle {handle}"))),
                    },
                };
                animation_request(&mut caller, "limb_target", handle, crate::AnimationAction::LimbTarget { joint, target })
            },
        )?;
        linker.func_wrap("bayleaf", "limp_set", |mut caller: Caller<'_, HostState>, handle: i32, limp: i32| -> Result<i32, Error> {
            animation_request(&mut caller, "limp_set", handle, crate::AnimationAction::Limp { limp: limp != 0 })
        })?;
        linker.func_wrap("bayleaf", "animation_state", |mut caller: Caller<'_, HostState>, handle: i32, out: i32, cap: i32| -> Result<i32, Error> {
            let Some(object) = caller.data().world.get(handle).map(|(id, _)| id) else {
                return Err(fault(&mut caller, format!("animation_state: there is no object with handle {handle}")));
            };
            let room = usize::try_from(cap).map_err(|_| fault(&mut caller, "animation_state: negative length".to_owned()))?;
            let Some(state) = caller.data().animation.objects.get(&object).and_then(|a| a.state.clone()) else { return Ok(-1) };
            let bytes = state.as_bytes();
            write_guest(&mut caller, out, bytes.get(..room.min(bytes.len())).unwrap_or_default(), "animation_state")?;
            Ok(i32::try_from(bytes.len()).unwrap_or(i32::MAX))
        })?;
        linker.func_wrap(
            "bayleaf",
            "joint_transform",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, out: i32| -> Result<i32, Error> {
                let joint = read_text(&mut caller, ptr, len, MAX_ANIMATION_NAME).map_err(|m| fault(&mut caller, format!("joint_transform: {m}")))?;
                let Some(object) = caller.data().world.get(handle).map(|(id, _)| id) else {
                    return Err(fault(&mut caller, format!("joint_transform: there is no object with handle {handle}")));
                };
                let found =
                    caller.data().animation.objects.get(&object).and_then(|a| a.names.iter().position(|n| *n == joint).and_then(|i| a.joints.get(i).copied()));
                let (values, result) = match found {
                    Some(values) => (values, 1),
                    None => ([0.0; 9], 0),
                };
                let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
                write_guest(&mut caller, out, &bytes, "joint_transform")?;
                Ok(result)
            },
        )?;
        linker.func_wrap("bayleaf", "tree_number", |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32| -> Result<f64, Error> {
            let (object, name) = tree_target(&mut caller, "tree_number", handle, ptr, len)?;
            Ok(match caller.data().behaviour.value(object, &name) {
                Some(crate::TreeValue::Number(n)) => *n,
                _ => 0.0,
            })
        })?;
        linker.func_wrap("bayleaf", "tree_vector", |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, out: i32| -> Result<i32, Error> {
            let (object, name) = tree_target(&mut caller, "tree_vector", handle, ptr, len)?;
            let (values, found) = match caller.data().behaviour.value(object, &name) {
                Some(crate::TreeValue::Vector(v)) => (*v, 1),
                _ => ([0.0; 3], 0),
            };
            let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
            write_guest(&mut caller, out, &bytes, "tree_vector")?;
            Ok(found)
        })?;
        linker.func_wrap("bayleaf", "tree_object", |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32| -> Result<i32, Error> {
            let (object, name) = tree_target(&mut caller, "tree_object", handle, ptr, len)?;
            let state = caller.data();
            Ok(match state.behaviour.value(object, &name) {
                Some(crate::TreeValue::Object(Some(id))) => state.world.handle_of(*id),
                _ => 0,
            })
        })?;
        linker.func_wrap(
            "bayleaf",
            "tree_text",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, out: i32, cap: i32| -> Result<i32, Error> {
                let (object, name) = tree_target(&mut caller, "tree_text", handle, ptr, len)?;
                let room = usize::try_from(cap).map_err(|_| fault(&mut caller, "tree_text: negative length".to_owned()))?;
                let Some(crate::TreeValue::Text(text)) = caller.data().behaviour.value(object, &name).cloned() else { return Ok(-1) };
                let bytes = text.as_bytes();
                write_guest(&mut caller, out, bytes.get(..room.min(bytes.len())).unwrap_or_default(), "tree_text")?;
                Ok(i32::try_from(bytes.len()).unwrap_or(i32::MAX))
            },
        )?;
        linker.func_wrap("bayleaf", "tree_list_len", |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32| -> Result<i32, Error> {
            let (object, name) = tree_target(&mut caller, "tree_list_len", handle, ptr, len)?;
            Ok(match caller.data().behaviour.value(object, &name) {
                Some(crate::TreeValue::List(items)) => i32::try_from(items.len()).unwrap_or(i32::MAX),
                _ => -1,
            })
        })?;
        linker.func_wrap(
            "bayleaf",
            "tree_list_get",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, index: i32, out: i32| -> Result<i32, Error> {
                match tree_item(&mut caller, "tree_list_get", (handle, ptr, len), index)? {
                    Some(item) => write_value(&mut caller, out, &item, "tree_list_get").map(|()| 1),
                    None => Ok(0),
                }
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "tree_list_text",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, index: i32, out: i32, cap: i32| -> Result<i32, Error> {
                let item = tree_item(&mut caller, "tree_list_text", (handle, ptr, len), index)?;
                write_text(&mut caller, item, out, cap, "tree_list_text")
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "tree_set_number",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, value: f64| -> Result<i32, Error> {
                let (object, name) = tree_target(&mut caller, "tree_set_number", handle, ptr, len)?;
                if !value.is_finite() {
                    return Err(fault(&mut caller, "tree_set_number: the value must be a finite number".to_owned()));
                }
                Ok(behaviour_request(&mut caller, object, crate::BehaviourRequest::Set { name, value: crate::TreeValue::Number(value) }))
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "tree_set_vector",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, x: f32, y: f32, z: f32| -> Result<i32, Error> {
                let (object, name) = tree_target(&mut caller, "tree_set_vector", handle, ptr, len)?;
                if ![x, y, z].iter().all(|v| v.is_finite()) {
                    return Err(fault(&mut caller, "tree_set_vector: the vector must be finite".to_owned()));
                }
                Ok(behaviour_request(&mut caller, object, crate::BehaviourRequest::Set { name, value: crate::TreeValue::Vector([x, y, z]) }))
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "tree_set_object",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, target: i32| -> Result<i32, Error> {
                let (object, name) = tree_target(&mut caller, "tree_set_object", handle, ptr, len)?;
                let value = if target == 0 {
                    None
                } else {
                    let Some(id) = caller.data().world.get(target).map(|(id, _)| id) else {
                        return Err(fault(&mut caller, format!("tree_set_object: there is no object with handle {target}")));
                    };
                    Some(id)
                };
                Ok(behaviour_request(&mut caller, object, crate::BehaviourRequest::Set { name, value: crate::TreeValue::Object(value) }))
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "tree_set_text",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, text_ptr: i32, text_len: i32| -> Result<i32, Error> {
                let (object, name) = tree_target(&mut caller, "tree_set_text", handle, ptr, len)?;
                let text = read_text(&mut caller, text_ptr, text_len, MAX_TREE_TEXT).map_err(|m| fault(&mut caller, format!("tree_set_text: {m}")))?;
                Ok(behaviour_request(&mut caller, object, crate::BehaviourRequest::Set { name, value: crate::TreeValue::Text(text.into()) }))
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "tree_list_put",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, op: i32, index: i32, value: i32| -> Result<i32, Error> {
                let (object, name) = tree_target(&mut caller, "tree_list_put", handle, ptr, len)?;
                let value = read_value(&mut caller, value, "tree_list_put")?;
                let Ok(at) = usize::try_from(index) else { return Ok(0) };
                let change = match op {
                    0 => crate::TreeListChange::Add(value),
                    1 => crate::TreeListChange::Insert(at, value),
                    2 => crate::TreeListChange::Replace(at, value),
                    _ => return Err(fault(&mut caller, format!("tree_list_put: op {op} is not 0, 1 or 2"))),
                };
                Ok(behaviour_request(&mut caller, object, crate::BehaviourRequest::List { name, change }))
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "tree_list_remove",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, index: i32| -> Result<i32, Error> {
                let (object, name) = tree_target(&mut caller, "tree_list_remove", handle, ptr, len)?;
                let Ok(at) = usize::try_from(index) else { return Ok(0) };
                Ok(behaviour_request(&mut caller, object, crate::BehaviourRequest::List { name, change: crate::TreeListChange::Remove(at) }))
            },
        )?;
        linker.func_wrap("bayleaf", "tree_list_clear", |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32| -> Result<i32, Error> {
            let (object, name) = tree_target(&mut caller, "tree_list_clear", handle, ptr, len)?;
            Ok(behaviour_request(&mut caller, object, crate::BehaviourRequest::List { name, change: crate::TreeListChange::Clear }))
        })?;
        linker.func_wrap("bayleaf", "tree_map_count", |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32| -> Result<i32, Error> {
            let (object, name) = tree_target(&mut caller, "tree_map_count", handle, ptr, len)?;
            Ok(match caller.data().behaviour.value(object, &name) {
                Some(crate::TreeValue::Map(entries)) => i32::try_from(entries.len()).unwrap_or(i32::MAX),
                _ => -1,
            })
        })?;
        linker.func_wrap(
            "bayleaf",
            "tree_map_key",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, index: i32, out: i32, cap: i32| -> Result<i32, Error> {
                let Some((key, _)) = tree_entry(&mut caller, "tree_map_key", (handle, ptr, len), index)? else { return Ok(-1) };
                write_text_out(&mut caller, out, cap, &key, "tree_map_key")
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "tree_map_get",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, index: i32, out: i32| -> Result<i32, Error> {
                match tree_entry(&mut caller, "tree_map_get", (handle, ptr, len), index)? {
                    Some((_, value)) => write_value(&mut caller, out, &value, "tree_map_get").map(|()| 1),
                    None => Ok(0),
                }
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "tree_map_text",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, index: i32, out: i32, cap: i32| -> Result<i32, Error> {
                let value = tree_entry(&mut caller, "tree_map_text", (handle, ptr, len), index)?.map(|(_, v)| v);
                write_text(&mut caller, value, out, cap, "tree_map_text")
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "tree_map_put",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, key_ptr: i32, key_len: i32, value: i32| -> Result<i32, Error> {
                let (object, name) = tree_target(&mut caller, "tree_map_put", handle, ptr, len)?;
                let key = tree_map_key(&mut caller, "tree_map_put", key_ptr, key_len)?;
                let value = read_value(&mut caller, value, "tree_map_put")?;
                Ok(behaviour_request(&mut caller, object, crate::BehaviourRequest::Map { name, change: crate::TreeMapChange::Set(key, value) }))
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "tree_map_remove",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, key_ptr: i32, key_len: i32| -> Result<i32, Error> {
                let (object, name) = tree_target(&mut caller, "tree_map_remove", handle, ptr, len)?;
                let key = tree_map_key(&mut caller, "tree_map_remove", key_ptr, key_len)?;
                Ok(behaviour_request(&mut caller, object, crate::BehaviourRequest::Map { name, change: crate::TreeMapChange::Remove(key) }))
            },
        )?;
        linker.func_wrap("bayleaf", "tree_map_clear", |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32| -> Result<i32, Error> {
            let (object, name) = tree_target(&mut caller, "tree_map_clear", handle, ptr, len)?;
            Ok(behaviour_request(&mut caller, object, crate::BehaviourRequest::Map { name, change: crate::TreeMapChange::Clear }))
        })?;
        linker.func_wrap(
            "bayleaf",
            "tree_load",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, into_ptr: i32, into_len: i32, map: i32| -> Result<i32, Error> {
                let (object, name) = tree_target(&mut caller, "tree_load", handle, ptr, len)?;
                let held = caller.data().behaviour.value(object, &name).cloned();
                let (loaded, count) = match held {
                    Some(crate::TreeValue::List(items)) if map == 0 => (Stored::List(items.to_vec()), items.len()),
                    Some(crate::TreeValue::Map(entries)) if map != 0 => {
                        (Stored::Map(entries.iter().map(|(k, v)| (MapKey::Text(k.clone()), v.clone())).collect()), entries.len())
                    }
                    // No such list (or map): the script's starts empty.
                    _ => (if map == 0 { Stored::List(Vec::new()) } else { Stored::Map(Default::default()) }, usize::MAX),
                };
                with_stored(&mut caller, into_ptr, into_len, map == 0, "tree_load", |stored| *stored = loaded)?;
                Ok(i32::try_from(count).unwrap_or(-1))
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "tree_store",
            |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, from_ptr: i32, from_len: i32, map: i32| -> Result<i32, Error> {
                let (object, name) = tree_target(&mut caller, "tree_store", handle, ptr, len)?;
                let value = with_stored(&mut caller, from_ptr, from_len, map == 0, "tree_store", |stored| match stored {
                    Stored::List(items) => Ok(crate::TreeValue::List(items.as_slice().into())),
                    Stored::Map(entries) => entries
                        .iter()
                        .map(|(k, v)| match k {
                            MapKey::Text(k) => Ok((k.clone(), v.clone())),
                            _ => Err(()),
                        })
                        .collect::<Result<Vec<_>, ()>>()
                        .map(|entries| crate::TreeValue::Map(entries.into())),
                })?;
                let Ok(value) = value else { return Err(fault(&mut caller, "tree_store: a tree's maps have text keys".to_owned())) };
                Ok(behaviour_request(&mut caller, object, crate::BehaviourRequest::Set { name, value }))
            },
        )?;
        linker.func_wrap("bayleaf", "tree_finish", |mut caller: Caller<'_, HostState>, handle: i32, succeeded: i32| -> Result<i32, Error> {
            let Some(object) = caller.data().world.get(handle).map(|(id, _)| id) else {
                return Err(fault(&mut caller, format!("tree_finish: there is no object with handle {handle}")));
            };
            Ok(behaviour_request(&mut caller, object, crate::BehaviourRequest::Finish { succeeded: succeeded != 0 }))
        })?;
        linker.func_wrap(
            "bayleaf",
            "ui_set_text",
            |mut caller: Caller<'_, HostState>, handle: i32, name_ptr: i32, name_len: i32, ptr: i32, len: i32| -> Result<i32, Error> {
                let text = read_text(&mut caller, ptr, len, MAX_INTERFACE_TEXT).map_err(|m| fault(&mut caller, format!("ui_set_text: {m}")))?;
                interface_request(&mut caller, "ui_set_text", handle, (name_ptr, name_len), crate::InterfaceChange::Text(text))
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "ui_set_value",
            |mut caller: Caller<'_, HostState>, handle: i32, name_ptr: i32, name_len: i32, value: f64| -> Result<i32, Error> {
                if !value.is_finite() {
                    return Err(fault(&mut caller, "ui_set_value: the value must be a finite number".to_owned()));
                }
                interface_request(&mut caller, "ui_set_value", handle, (name_ptr, name_len), crate::InterfaceChange::Value(value))
            },
        )?;
        linker.func_wrap("bayleaf", "text_get", |mut caller: Caller<'_, HostState>, key_ptr: i32, key_len: i32, out: i32, cap: i32| -> Result<i32, Error> {
            let key = read_text(&mut caller, key_ptr, key_len, bayleaf_scene::text::MAX_KEY).map_err(|m| fault(&mut caller, format!("text_get: {m}")))?;
            let text = caller.data().text.text(&key);
            write_text_out(&mut caller, out, cap, &text, "text_get")
        })?;
        linker.func_wrap(
            "bayleaf",
            "text_count",
            |mut caller: Caller<'_, HostState>, key_ptr: i32, key_len: i32, count: i32, out: i32, cap: i32| -> Result<i32, Error> {
                let key = read_text(&mut caller, key_ptr, key_len, bayleaf_scene::text::MAX_KEY).map_err(|m| fault(&mut caller, format!("text_count: {m}")))?;
                let text = caller.data().text.text_count(&key, i64::from(count));
                write_text_out(&mut caller, out, cap, &text, "text_count")
            },
        )?;
        linker.func_wrap("bayleaf", "language_get", |mut caller: Caller<'_, HostState>, out: i32, cap: i32| -> Result<i32, Error> {
            let language = caller.data().text.language();
            write_text_out(&mut caller, out, cap, &language, "language_get")
        })?;
        linker.func_wrap("bayleaf", "language_at", |mut caller: Caller<'_, HostState>, index: i32, out: i32, cap: i32| -> Result<i32, Error> {
            let language = usize::try_from(index).ok().and_then(|i| caller.data().text.texts().languages.get(i).cloned());
            let Some(language) = language else { return Ok(-1) };
            write_text_out(&mut caller, out, cap, &language, "language_at")
        })?;
        linker.func_wrap("bayleaf", "language_set", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> Result<i32, Error> {
            let code = read_text(&mut caller, ptr, len, bayleaf_scene::text::MAX_LANGUAGE).map_err(|m| fault(&mut caller, format!("language_set: {m}")))?;
            if caller.data().draw.event {
                return Ok(0);
            }
            Ok(i32::from(caller.data().text.set_language(&code)))
        })?;
        linker.func_wrap("bayleaf", "sound_group_volume", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> Result<f32, Error> {
            let group = read_text(&mut caller, ptr, len, crate::MAX_GROUP_NAME_BYTES).map_err(|m| fault(&mut caller, format!("sound_group_volume: {m}")))?;
            Ok(caller.data().volumes.volume(&group).unwrap_or(-1.0))
        })?;
        linker.func_wrap("bayleaf", "sound_group_set_volume", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32, volume: f32| -> Result<i32, Error> {
            let group =
                read_text(&mut caller, ptr, len, crate::MAX_GROUP_NAME_BYTES).map_err(|m| fault(&mut caller, format!("sound_group_set_volume: {m}")))?;
            if !volume.is_finite() {
                return Err(fault(&mut caller, "sound_group_set_volume: give a finite volume".to_owned()));
            }
            if caller.data().draw.event {
                return Ok(0);
            }
            Ok(i32::from(caller.data().volumes.set(&group, volume)))
        })?;
        linker.func_wrap(
            "bayleaf",
            "save_slot",
            |mut caller: Caller<'_, HostState>, ptr: i32, len: i32, label_ptr: i32, label_len: i32, flags: i32| -> Result<i32, Error> {
                let label = read_text(&mut caller, label_ptr, label_len, bayleaf_scene::save_game::MAX_LABEL)
                    .map_err(|m| fault(&mut caller, format!("save_slot: {m}")))?;
                if !bayleaf_scene::save_game::valid_label(&label) {
                    return Ok(0);
                }
                slot_request(&mut caller, "save_slot", (ptr, len), false, |by, name| Request::SaveSlot { by, name, label, picture: flags & 1 != 0 })
            },
        )?;
        linker.func_wrap("bayleaf", "load_slot", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> Result<i32, Error> {
            slot_request(&mut caller, "load_slot", (ptr, len), true, |by, name| Request::LoadSlot { by, name })
        })?;
        linker.func_wrap("bayleaf", "delete_slot", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> Result<i32, Error> {
            slot_request(&mut caller, "delete_slot", (ptr, len), true, |by, name| Request::DeleteSlot { by, name })
        })?;
        linker.func_wrap("bayleaf", "list_slots", |mut caller: Caller<'_, HostState>, index: i32, field: i32, out: i32, cap: i32| -> Result<i32, Error> {
            let slots = Arc::clone(&caller.data().slots);
            if index < 0 {
                return Ok(i32::try_from(slots.list().len()).unwrap_or(i32::MAX));
            }
            let Some(slot) = usize::try_from(index).ok().and_then(|i| slots.get(i)) else { return Ok(-1) };
            let text = match field {
                0 => slot.name,
                1 => slot.label,
                2 => slot.saved_at,
                _ => return Err(fault(&mut caller, format!("list_slots: field {field} is not 0 (name), 1 (label) or 2 (time)"))),
            };
            write_text_out(&mut caller, out, cap, &text, "list_slots")
        })?;
        linker.func_wrap("bayleaf", "ui_value", |mut caller: Caller<'_, HostState>, handle: i32, name_ptr: i32, name_len: i32| -> Result<f64, Error> {
            let name = read_text(&mut caller, name_ptr, name_len, 64).map_err(|m| fault(&mut caller, format!("ui_value: {m}")))?;
            let Some(object) = caller.data().world.get(handle).map(|(id, _)| id) else {
                return Err(fault(&mut caller, format!("ui_value: there is no object with handle {handle}")));
            };
            Ok(caller.data().interface.get(&(object, name)).map_or(f64::NAN, |(value, _)| *value))
        })?;
        linker.func_wrap(
            "bayleaf",
            "ui_text",
            |mut caller: Caller<'_, HostState>, handle: i32, name_ptr: i32, name_len: i32, out: i32, cap: i32| -> Result<i32, Error> {
                let name = read_text(&mut caller, name_ptr, name_len, 64).map_err(|m| fault(&mut caller, format!("ui_text: {m}")))?;
                let Some(object) = caller.data().world.get(handle).map(|(id, _)| id) else {
                    return Err(fault(&mut caller, format!("ui_text: there is no object with handle {handle}")));
                };
                let Some(text) = caller.data().interface.get(&(object, name)).map(|(_, text)| text.clone()) else { return Ok(-1) };
                let cap = usize::try_from(cap).map_err(|_| fault(&mut caller, "ui_text: the room must not be negative".to_owned()))?;
                let bytes = text.as_bytes();
                write_guest(&mut caller, out, &bytes[..bytes.len().min(cap)], "ui_text")?;
                Ok(i32::try_from(bytes.len()).unwrap_or(i32::MAX))
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "ui_add",
            |mut caller: Caller<'_, HostState>,
             handle: i32,
             parent_ptr: i32,
             parent_len: i32,
             what_ptr: i32,
             what_len: i32,
             name_ptr: i32,
             name_len: i32|
             -> Result<i32, Error> {
                let parent = read_text(&mut caller, parent_ptr, parent_len, 64).map_err(|m| fault(&mut caller, format!("ui_add: {m}")))?;
                let what = read_text(&mut caller, what_ptr, what_len, 512).map_err(|m| fault(&mut caller, format!("ui_add: {m}")))?;
                interface_request(&mut caller, "ui_add", handle, (name_ptr, name_len), crate::InterfaceChange::Add { parent, what })
            },
        )?;
        linker.func_wrap("bayleaf", "ui_remove", |mut caller: Caller<'_, HostState>, handle: i32, name_ptr: i32, name_len: i32| -> Result<i32, Error> {
            interface_request(&mut caller, "ui_remove", handle, (name_ptr, name_len), crate::InterfaceChange::Remove)
        })?;
        linker.func_wrap(
            "bayleaf",
            "ui_show",
            |mut caller: Caller<'_, HostState>, handle: i32, name_ptr: i32, name_len: i32, visible: i32| -> Result<i32, Error> {
                interface_request(&mut caller, "ui_show", handle, (name_ptr, name_len), crate::InterfaceChange::Visible(visible != 0))
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "ui_set_style",
            |mut caller: Caller<'_, HostState>,
             handle: i32,
             name_ptr: i32,
             name_len: i32,
             property_ptr: i32,
             property_len: i32,
             value_ptr: i32,
             value_len: i32|
             -> Result<i32, Error> {
                let property = read_text(&mut caller, property_ptr, property_len, 64).map_err(|m| fault(&mut caller, format!("ui_set_style: {m}")))?;
                let value = read_text(&mut caller, value_ptr, value_len, 128).map_err(|m| fault(&mut caller, format!("ui_set_style: {m}")))?;
                interface_request(&mut caller, "ui_set_style", handle, (name_ptr, name_len), crate::InterfaceChange::Style { property, value })
            },
        )?;
        linker.func_wrap(
            "bayleaf",
            "ui_class",
            |mut caller: Caller<'_, HostState>, handle: i32, name_ptr: i32, name_len: i32, class_ptr: i32, class_len: i32, mode: i32| -> Result<i32, Error> {
                let class = read_text(&mut caller, class_ptr, class_len, 64).map_err(|m| fault(&mut caller, format!("ui_class: {m}")))?;
                let change = match mode {
                    0 => crate::ClassChange::Remove,
                    1 => crate::ClassChange::Add,
                    2 => crate::ClassChange::Only,
                    _ => return Err(fault(&mut caller, format!("ui_class: mode {mode} is not 0 (remove), 1 (add) or 2 (only this class)"))),
                };
                interface_request(&mut caller, "ui_class", handle, (name_ptr, name_len), crate::InterfaceChange::Class { class, change })
            },
        )?;
        linker.func_wrap("bayleaf", "ui_focus", |mut caller: Caller<'_, HostState>, handle: i32, name_ptr: i32, name_len: i32| -> Result<i32, Error> {
            interface_request(&mut caller, "ui_focus", handle, (name_ptr, name_len), crate::InterfaceChange::Focus)
        })?;
        for (name, stop) in [("sound_play", false), ("sound_stop", true)] {
            linker.func_wrap("bayleaf", name, move |mut caller: Caller<'_, HostState>, handle: i32| -> Result<i32, Error> {
                let Some(object) = caller.data().world.get(handle).map(|(id, _)| id) else {
                    return Err(fault(&mut caller, format!("{name}: there is no object with handle {handle}")));
                };
                let state = caller.data_mut();
                if state.requests.len() >= MAX_REQUESTS_PER_CALL {
                    return Ok(0);
                }
                let by = state.object;
                state.requests.push(if stop { Request::StopSound { by, object } } else { Request::PlaySound { by, object } });
                Ok(1)
            })?;
        }
        for name in ["cutscene_play", "cutscene_stop"] {
            linker.func_wrap("bayleaf", name, move |mut caller: Caller<'_, HostState>, handle: i32| -> Result<i32, Error> {
                let action = if name == "cutscene_play" { crate::CutsceneAction::Play } else { crate::CutsceneAction::Stop };
                cutscene_request(&mut caller, name, handle, action)
            })?;
        }
        linker.func_wrap("bayleaf", "cutscene_pause", |mut caller: Caller<'_, HostState>, handle: i32, paused: i32| -> Result<i32, Error> {
            cutscene_request(&mut caller, "cutscene_pause", handle, crate::CutsceneAction::Pause(paused != 0))
        })?;
        linker.func_wrap("bayleaf", "cutscene_seek", |mut caller: Caller<'_, HostState>, handle: i32, seconds: f32| -> Result<i32, Error> {
            if !seconds.is_finite() {
                return Err(fault(&mut caller, "cutscene_seek: give a finite number of seconds".to_owned()));
            }
            cutscene_request(&mut caller, "cutscene_seek", handle, crate::CutsceneAction::Seek(seconds.max(0.0)))
        })?;
        linker.func_wrap("bayleaf", "cutscene_playing", |mut caller: Caller<'_, HostState>, handle: i32| -> Result<i32, Error> {
            let Some(object) = caller.data().world.get(handle).map(|(id, _)| id) else {
                return Err(fault(&mut caller, format!("cutscene_playing: there is no object with handle {handle}")));
            };
            Ok(i32::from(caller.data().cutscenes.contains(&object)))
        })?;
        for (name, play) in [("timeline_play", true), ("timeline_stop", false)] {
            linker.func_wrap("bayleaf", name, move |mut caller: Caller<'_, HostState>, handle: i32| -> Result<i32, Error> {
                let Some(object) = caller.data().world.get(handle).map(|(id, _)| id) else {
                    return Err(fault(&mut caller, format!("{name}: there is no object with handle {handle}")));
                };
                let state = caller.data_mut();
                if state.requests.len() >= MAX_REQUESTS_PER_CALL {
                    return Ok(0);
                }
                let by = state.object;
                state.requests.push(Request::KeyframeAnimation { by, object, play });
                Ok(1)
            })?;
        }
        linker.func_wrap(
            "bayleaf",
            "sound_play_at",
            |mut caller: Caller<'_, HostState>, ptr: i32, len: i32, x: f32, y: f32, z: f32, volume: f32| -> Result<i32, Error> {
                let path = read_text(&mut caller, ptr, len, 512).map_err(|m| fault(&mut caller, format!("sound_play_at: {m}")))?;
                if ![x, y, z, volume].iter().all(|v| v.is_finite()) {
                    return Err(fault(&mut caller, "sound_play_at: give a finite position and volume".to_owned()));
                }
                let state = caller.data_mut();
                if state.requests.len() >= MAX_REQUESTS_PER_CALL {
                    return Ok(0);
                }
                let by = state.object;
                state.requests.push(Request::PlaySoundAt { by, path, position: [x, y, z], volume: volume.clamp(0.0, 4.0) });
                Ok(1)
            },
        )?;
        linker.func_wrap("bayleaf", "scene_load", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32, additive: i32| -> Result<i32, Error> {
            let path = read_text(&mut caller, ptr, len, 512).map_err(|m| fault(&mut caller, format!("scene_load: {m}")))?;
            if !path.ends_with(".bscene") {
                return Err(fault(&mut caller, "scene_load: give a .bscene path".to_owned()));
            }
            let state = caller.data_mut();
            if state.requests.len() >= MAX_REQUESTS_PER_CALL {
                return Ok(0);
            }
            let by = state.object;
            state.requests.push(Request::LoadScene { by, path, additive: additive != 0 });
            Ok(1)
        })?;
        linker.func_wrap("bayleaf", "scene_unload", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> Result<i32, Error> {
            let path = read_text(&mut caller, ptr, len, 512).map_err(|m| fault(&mut caller, format!("scene_unload: {m}")))?;
            let state = caller.data_mut();
            if state.requests.len() >= MAX_REQUESTS_PER_CALL {
                return Ok(0);
            }
            let by = state.object;
            state.requests.push(Request::UnloadScene { by, path });
            Ok(1)
        })?;
        for (name, load) in [("pack_load", true), ("pack_unload", false)] {
            linker.func_wrap("bayleaf", name, move |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> Result<i32, Error> {
                let pack = read_text(&mut caller, ptr, len, crate::MAX_PACK_NAME_BYTES).map_err(|m| fault(&mut caller, format!("{name}: {m}")))?;
                let state = caller.data_mut();
                if state.draw.event || state.requests.len() >= MAX_REQUESTS_PER_CALL || state.packs.get(&pack).is_none() {
                    return Ok(0);
                }
                let by = state.object;
                state.requests.push(if load { Request::LoadPack { by, name: pack } } else { Request::UnloadPack { by, name: pack } });
                Ok(1)
            })?;
        }
        linker.func_wrap("bayleaf", "pack_progress", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> Result<f32, Error> {
            let pack = read_text(&mut caller, ptr, len, crate::MAX_PACK_NAME_BYTES).map_err(|m| fault(&mut caller, format!("pack_progress: {m}")))?;
            Ok(caller.data().packs.get(&pack).map_or(-1.0, |p| if p.loaded { 1.0 } else { p.progress.clamp(0.0, 0.999) }))
        })?;
        linker.func_wrap("bayleaf", "added_scene", |mut caller: Caller<'_, HostState>, index: i32, field: i32, out: i32, cap: i32| -> Result<i32, Error> {
            let packs = Arc::clone(&caller.data().packs);
            if index < 0 {
                return Ok(i32::try_from(packs.added().len()).unwrap_or(i32::MAX));
            }
            let Some(added) = usize::try_from(index).ok().and_then(|i| packs.added_at(i)) else { return Ok(-1) };
            let text = match field {
                0 => added.scene,
                1 => added.pack,
                _ => return Err(fault(&mut caller, format!("added_scene: field {field} is not 0 (scene) or 1 (pack)"))),
            };
            write_text_out(&mut caller, out, cap, &text, "added_scene")
        })?;
        linker.func_wrap("bayleaf", "scene_load_progress", |caller: Caller<'_, HostState>| -> f32 {
            caller.data().packs.scene().map_or(-1.0, |p| p.clamp(0.0, 1.0))
        })?;
        linker.func_wrap("bayleaf", "destroy", |mut caller: Caller<'_, HostState>, handle: i32| -> Result<i32, Error> {
            let Some(object) = caller.data().world.get(handle).map(|(id, _)| id) else {
                return Err(fault(&mut caller, format!("destroy: there is no object with handle {handle}")));
            };
            let state = caller.data_mut();
            if state.requests.len() >= MAX_REQUESTS_PER_CALL {
                return Ok(0);
            }
            state.requests.push(Request::Destroy(object));
            Ok(1)
        })?;
        linker.func_wrap("bayleaf", "send", |mut caller: Caller<'_, HostState>, handle: i32, ptr: i32, len: i32, value: f32| -> Result<i32, Error> {
            let name = read_text(&mut caller, ptr, len, MAX_MESSAGE_NAME).map_err(|m| fault(&mut caller, format!("send: {m}")))?;
            if name.is_empty() || !value.is_finite() {
                return Err(fault(&mut caller, "send: give a message name and a finite number".to_owned()));
            }
            let to = if handle == EVERY_OBJECT {
                None
            } else {
                let Some(object) = caller.data().world.get(handle).map(|(id, _)| id) else {
                    return Err(fault(&mut caller, format!("send: there is no object with handle {handle}")));
                };
                Some(object)
            };
            let state = caller.data_mut();
            if state.outbox.len() >= MAX_MESSAGES_PER_CALL {
                return Ok(0);
            }
            state.outbox.push(Message { to, name, value, args: Arc::from([]), script: None, from: None, to_off: false });
            Ok(1)
        })?;
        linker.func_wrap("bayleaf", "message_is", |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> Result<i32, Error> {
            let name = read_guest(&mut caller, ptr, len, 4096).map_err(|m| fault(&mut caller, format!("message_is: {m}")))?;
            Ok(i32::from(caller.data().message.as_ref().is_some_and(|m| m.as_bytes() == name)))
        })?;
        linker.func_wrap("bayleaf", "message_name", |mut caller: Caller<'_, HostState>, out: i32, cap: i32| -> Result<i32, Error> {
            let Some(name) = caller.data().message.clone() else { return Ok(0) };
            let room = usize::try_from(cap).map_err(|_| fault(&mut caller, "message_name: negative length".to_owned()))?;
            let bytes = &name.as_bytes()[..name.len().min(room)];
            write_guest(&mut caller, out, bytes, "message_name")?;
            Ok(name.len() as i32)
        })?;
        link_events(&mut linker)?;
        link_calls(&mut linker)?;
        link_debug(&mut linker)?;
        link_collections(&mut linker)?;
        link_frames(&mut linker)?;
        link_native(&mut linker)?;
        link_data(&mut linker)?;
        Ok(())
    })();
    // The names are fixed and unique, so defining them cannot fail.
    debug_assert!(result.is_ok());
    linker
}

/// The words of one value as `event_send` lists them, written at `out` in the script's memory; a
/// text gives its length (its bytes come from `list_text` and `map_text`), an object its handle.
fn write_value(caller: &mut Caller<'_, HostState>, out: i32, value: &EventArg, what: &str) -> Result<(), Error> {
    let words: [u32; 4] = match value {
        EventArg::Number(v) => [0, v.to_bits(), 0, 0],
        EventArg::Whole(v) => [1, *v as u32, 0, 0],
        EventArg::Flag(v) => [2, u32::from(*v), 0, 0],
        EventArg::Vector([x, y, z]) => [3, x.to_bits(), y.to_bits(), z.to_bits()],
        EventArg::Text(text) => [4, text.len() as u32, 0, 0],
        EventArg::Object(id) => [5, id.map_or(0, |id| caller.data().world.handle_of(id)) as u32, 0, 0],
        EventArg::List(_) | EventArg::Map(_) => [0; 4],
    };
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    write_guest(caller, out, &bytes, what)
}

/// The one value at `ptr`, as `event_send` lists values.
fn read_value(caller: &mut Caller<'_, HostState>, ptr: i32, what: &str) -> Result<EventArg, Error> {
    let mut values = read_event_args(caller, ptr, 1).map_err(|m| fault(caller, format!("{what}: {m}")))?;
    if matches!(values.first(), Some(EventArg::List(_) | EventArg::Map(_))) {
        return Err(fault(caller, format!("{what}: a list or map holds no lists or maps")));
    }
    values.pop().ok_or_else(|| fault(caller, format!("{what}: no value")))
}

/// Writes a text's bytes, up to `cap`, at `out`; its whole length, or 0 when it is not a text.
fn write_text(caller: &mut Caller<'_, HostState>, value: Option<EventArg>, out: i32, cap: i32, what: &str) -> Result<i32, Error> {
    let Some(EventArg::Text(text)) = value else { return Ok(0) };
    let room = usize::try_from(cap).map_err(|_| fault(caller, format!("{what}: negative length")))?;
    if room > 0 {
        write_guest(caller, out, &text.as_bytes()[..text.len().min(room)], what)?;
    }
    Ok(text.len() as i32)
}

/// Runs `f` on the list (`list`) or map named at `ptr`, made empty the first time. A name that does
/// not read, a script keeping too many, or a list named as a map (or the other way) stops the script.
fn with_stored<R>(caller: &mut Caller<'_, HostState>, ptr: i32, len: i32, list: bool, what: &str, f: impl FnOnce(&mut Stored) -> R) -> Result<R, Error> {
    let name = read_text(caller, ptr, len, MAX_MESSAGE_NAME).map_err(|m| fault(caller, format!("{what}: {m}")))?;
    let known = caller.data().collections.contains_key(&name);
    if !known && caller.data().collections.len() >= MAX_STORED_COLLECTIONS {
        return Err(fault(caller, format!("{what}: a script keeps at most {MAX_STORED_COLLECTIONS} lists and maps")));
    }
    let other = caller.data().collections.get(&name).is_some_and(|s| matches!(s, Stored::List(_)) != list);
    if other {
        return Err(fault(caller, format!("{what}: {name} is a {}", if list { "map" } else { "list" })));
    }
    if !known && let Some(seed) = caller.data_mut().seeds.remove(&name) {
        let seeded = seeded(caller, &seed);
        if matches!(seeded, Stored::List(_)) != list {
            return Err(fault(caller, format!("{what}: {name} is a {}", if list { "map" } else { "list" })));
        }
        caller.data_mut().collections.insert(name.clone(), seeded);
    }
    let stored = caller.data_mut().collections.entry(name).or_insert_with(|| if list { Stored::List(Vec::new()) } else { Stored::Map(Default::default()) });
    Ok(f(stored))
}

/// A list or map as a property or variable starts it, its values as the script reads them: an
/// object by its name, found as the step began nearest the script's object (see
/// [`WorldView::find_near`]; none when there is no such object).
fn seeded(caller: &Caller<'_, HostState>, seed: &DeclaredProperty) -> Stored {
    let (world, owner) = (&caller.data().world, caller.data().object);
    let arg = |value: &PropertyValue| -> EventArg {
        match (seed.ty, value) {
            (PropertyType::WholeNumber, PropertyValue::Number(n)) => EventArg::Whole(*n as i32),
            (PropertyType::Object, PropertyValue::Text(name)) => EventArg::Object(world.get(world.find_near(owner, name)).map(|(id, _)| id)),
            (_, PropertyValue::Number(n)) => EventArg::Number(*n as f32),
            (_, PropertyValue::Flag(b)) => EventArg::Flag(*b),
            (_, PropertyValue::Triple(v)) => EventArg::Vector(*v),
            (_, PropertyValue::Text(t)) => EventArg::Text(t.clone()),
            (_, PropertyValue::List { .. } | PropertyValue::Map { .. }) => EventArg::Number(0.0),
        }
    };
    match (&seed.shape, &seed.default) {
        (PropertyShape::Map(key), PropertyValue::Map { map }) => {
            Stored::Map(map.iter().filter_map(|(k, v)| Some((seeded_key(world, owner, *key, k)?, arg(v)))).collect())
        }
        (PropertyShape::Map(_), _) => Stored::Map(Default::default()),
        (_, PropertyValue::List { list }) => Stored::List(list.iter().map(arg).collect()),
        _ => Stored::List(Vec::new()),
    }
}

/// A map key of type `ty` as a property or variable starts it (always text: `3`, `true`, `1,2,3`, an
/// object's name, found nearest `owner`); `None` when it is no such key, or names no object in the scene.
fn seeded_key(world: &WorldView, owner: StableId, ty: PropertyType, key: &str) -> Option<MapKey> {
    let number = |t: &str| t.trim().parse::<f32>().ok().filter(|v| v.is_finite());
    Some(match ty {
        // A file's path is text to a script.
        PropertyType::Text | PropertyType::Prefab | PropertyType::Sound | PropertyType::Material | PropertyType::Data => MapKey::Text(key.to_owned()),
        PropertyType::Object => MapKey::Object(world.get(world.find_near(owner, key)).map(|(id, _)| id)?),
        PropertyType::Number => MapKey::Number(Ordered::new(number(key)?)),
        PropertyType::WholeNumber => MapKey::Whole(key.trim().parse().ok()?),
        PropertyType::TrueFalse => MapKey::Flag(key.parse().ok()?),
        PropertyType::Vector | PropertyType::Color => {
            let parts: Vec<f32> = key.split(',').map(number).collect::<Option<_>>()?;
            let [x, y, z] = parts.as_slice() else { return None };
            MapKey::Vector([*x, *y, *z].map(Ordered::new))
        }
    })
}

/// The frame functions: a module that runs many objects reads every object's transform in one
/// call before its update and writes the changed ones back in one call after it, instead of a call
/// per object for each.
fn link_frames(linker: &mut Linker<HostState>) -> Result<(), LinkError> {
    linker.func_wrap("bayleaf", "world_stamp", |caller: Caller<'_, HostState>| -> i64 { caller.data().world.layout().map_or(0, |l| l.structure as i64) })?;
    linker.func_wrap("bayleaf", "frame_get", |mut caller: Caller<'_, HostState>, out: i32, cap: i32| -> Result<i32, Error> {
        let state = caller.data_mut();
        let count = state.parked.len();
        let room = usize::try_from(cap).unwrap_or(0);
        if room < count {
            return Ok(count as i32);
        }
        if state.step.active {
            // The frame the step made, in one copy; every slot whose properties changed is told now.
            for slot in std::mem::take(&mut state.properties_pending) {
                if let Some(view) = state.slot_view(slot) {
                    *view.properties_changed = false;
                }
            }
            let bytes = std::mem::take(&mut state.step.entries);
            let written = write_guest(&mut caller, out, &bytes, "frame_get");
            let state = caller.data_mut();
            state.step.entries = bytes;
            written?;
            state.frame_at = Some((out, count));
            return Ok(count as i32);
        }
        let mut bytes = vec![0u8; count * FRAME_ENTRY];
        let handles = std::mem::take(&mut state.slot_handles);
        for (slot, entry) in bytes.as_chunks_mut::<FRAME_ENTRY>().0.iter_mut().enumerate() {
            let Some(view) = state.slot_view(slot) else { continue };
            for (i, v) in view.transform.iter().enumerate() {
                entry[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
            let mut flags = if *view.running { FRAME_RUNNING } else { 0 };
            if std::mem::take(view.properties_changed) {
                flags |= FRAME_PROPERTIES;
            }
            flags |= handles.get(slot).map_or(0, |h| (*h as u32) << FRAME_HANDLE_SHIFT);
            entry[36..40].copy_from_slice(&flags.to_le_bytes());
            for (i, v) in view.position.iter().enumerate() {
                entry[40 + i * 8..48 + i * 8].copy_from_slice(&v.to_le_bytes());
            }
        }
        caller.data_mut().slot_handles = handles;
        write_guest(&mut caller, out, &bytes, "frame_get")?;
        caller.data_mut().frame_at = Some((out, count));
        Ok(count as i32)
    })?;
    linker.func_wrap("bayleaf", "frame_set", |mut caller: Caller<'_, HostState>, ptr: i32, count: i32| -> Result<(), Error> {
        let slots = caller.data().parked.len();
        let count = usize::try_from(count).map_err(|_| fault(&mut caller, "frame_set: negative count".to_owned()))?;
        if count > slots {
            return Err(fault(&mut caller, format!("frame_set: {count} objects, but the module runs {slots}")));
        }
        if caller.data().step.active {
            // Read where it is, checked and applied when the call ends (`ScriptHost::update`).
            let memory = caller.get_export("memory").and_then(rt::Extern::into_memory).ok_or_else(|| fault(&mut caller, "frame_set: no memory".to_owned()))?;
            let len = count * FRAME_ENTRY;
            let at = usize::try_from(ptr).ok().filter(|at| at.checked_add(len).is_some_and(|end| end <= memory.data_size(&caller)));
            let Some(at) = at else {
                return Err(fault(&mut caller, format!("frame_set: reading {len} bytes at {ptr} is outside the script's memory")));
            };
            caller.data_mut().step.returned_at = Some((at, count));
            return Ok(());
        }
        let bytes =
            read_guest(&mut caller, ptr, (count * FRAME_ENTRY) as i32, slots * FRAME_ENTRY).map_err(|m| fault(&mut caller, format!("frame_set: {m}")))?;
        for (slot, entry) in bytes.as_chunks::<FRAME_ENTRY>().0.iter().enumerate() {
            let word = |at: usize| [entry[at], entry[at + 1], entry[at + 2], entry[at + 3]];
            if u32::from_le_bytes(word(36)) & FRAME_CHANGED == 0 {
                continue;
            }
            let values: [f32; 9] = std::array::from_fn(|i| f32::from_le_bytes(word(i * 4)));
            if !values.iter().all(|v| v.is_finite()) {
                return Err(fault(&mut caller, "frame_set: values must be finite numbers".to_owned()));
            }
            let state = caller.data_mut();
            if let Some(view) = state.slot_view(slot)
                && *view.running
            {
                // The entry's precise position, when the module set it (it narrows to the single-
                // precision one); else the single-precision one, keeping the old where it agrees.
                let precise: [f64; 3] = std::array::from_fn(|i| f64::from_le_bytes(std::array::from_fn(|b| entry[40 + i * 8 + b])));
                let narrowed = precise.map(|p| p as f32);
                *view.position = if narrowed == [values[0], values[1], values[2]] && precise.iter().all(|p| p.is_finite()) {
                    precise
                } else {
                    merged_position(&values, *view.position)
                };
                *view.transform = values;
                *view.changed = true;
            }
        }
        Ok(())
    })?;
    Ok(())
}

/// Lists and maps a visual script keeps (`list_*`, `map_*`): each by its name, made empty the first
/// time it is used. Values go and come as `event_send` lists them; an index past the end, or a key
/// a map lacks, reads as nothing and changes nothing.
fn link_collections(linker: &mut Linker<HostState>) -> Result<(), LinkError> {
    linker.func_wrap("bayleaf", "list_put", |mut caller: Caller<'_, HostState>, p: i32, l: i32, op: i32, index: i32, value: i32| -> Result<i32, Error> {
        let value = read_value(&mut caller, value, "list_put")?;
        let put = with_stored(&mut caller, p, l, true, "list_put", |s| {
            let Stored::List(items) = s else { return Ok(0) };
            let at = usize::try_from(index).ok();
            if op != 2 && items.len() >= MAX_COLLECTION_ITEMS {
                return Err(());
            }
            Ok(match op {
                0 => {
                    items.push(value);
                    1
                }
                1 => match at.filter(|i| *i <= items.len()) {
                    Some(i) => {
                        items.insert(i, value);
                        1
                    }
                    None => 0,
                },
                _ => match at.and_then(|i| items.get_mut(i)) {
                    Some(slot) => {
                        *slot = value;
                        1
                    }
                    None => 0,
                },
            })
        })?;
        put.map_err(|()| fault(&mut caller, format!("list_put: a list holds at most {MAX_COLLECTION_ITEMS} items")))
    })?;
    linker.func_wrap("bayleaf", "list_remove", |mut caller: Caller<'_, HostState>, p: i32, l: i32, index: i32| -> Result<i32, Error> {
        with_stored(&mut caller, p, l, true, "list_remove", |s| match (s, usize::try_from(index)) {
            (Stored::List(items), Ok(i)) if i < items.len() => {
                items.remove(i);
                1
            }
            _ => 0,
        })
    })?;
    linker.func_wrap("bayleaf", "list_clear", |mut caller: Caller<'_, HostState>, p: i32, l: i32| -> Result<(), Error> {
        with_stored(&mut caller, p, l, true, "list_clear", |s| {
            if let Stored::List(items) = s {
                items.clear();
            }
        })
    })?;
    linker.func_wrap("bayleaf", "list_len", |mut caller: Caller<'_, HostState>, p: i32, l: i32| -> Result<i32, Error> {
        with_stored(&mut caller, p, l, true, "list_len", |s| if let Stored::List(items) = s { items.len() as i32 } else { 0 })
    })?;
    linker.func_wrap("bayleaf", "list_get", |mut caller: Caller<'_, HostState>, p: i32, l: i32, index: i32, out: i32| -> Result<i32, Error> {
        match list_item(&mut caller, p, l, index, "list_get")? {
            Some(value) => write_value(&mut caller, out, &value, "list_get").map(|()| 1),
            None => Ok(0),
        }
    })?;
    linker.func_wrap("bayleaf", "list_text", |mut caller: Caller<'_, HostState>, p: i32, l: i32, index: i32, out: i32, cap: i32| -> Result<i32, Error> {
        let value = list_item(&mut caller, p, l, index, "list_text")?;
        write_text(&mut caller, value, out, cap, "list_text")
    })?;
    linker.func_wrap("bayleaf", "list_find", |mut caller: Caller<'_, HostState>, p: i32, l: i32, value: i32| -> Result<i32, Error> {
        let value = read_value(&mut caller, value, "list_find")?;
        with_stored(&mut caller, p, l, true, "list_find", |s| match s {
            Stored::List(items) => items.iter().position(|item| *item == value).map_or(-1, |i| i as i32),
            Stored::Map(_) => -1,
        })
    })?;
    link_maps(linker)
}

/// A list's item at `index`, if it has one.
fn list_item(caller: &mut Caller<'_, HostState>, p: i32, l: i32, index: i32, what: &str) -> Result<Option<EventArg>, Error> {
    with_stored(caller, p, l, true, what, |s| match (s, usize::try_from(index)) {
        (Stored::List(items), Ok(i)) => items.get(i).cloned(),
        _ => None,
    })
}

/// A map key read from the 16-byte value at `ptr`, as `event_send` lists values; `None` for an
/// object that is none.
fn map_key_at(caller: &mut Caller<'_, HostState>, ptr: i32, what: &str) -> Result<Option<MapKey>, Error> {
    let value = read_value(caller, ptr, what)?;
    Ok(MapKey::of(&value))
}

/// A map's value under the key at `key`, if it has one.
fn map_value(caller: &mut Caller<'_, HostState>, p: i32, l: i32, key: i32, what: &str) -> Result<Option<EventArg>, Error> {
    let Some(key) = map_key_at(caller, key, what)? else { return Ok(None) };
    with_stored(caller, p, l, false, what, |s| match s {
        Stored::Map(entries) => entries.get(&key).cloned(),
        Stored::List(_) => None,
    })
}

/// The map's first key, or the first after the key at `after` (below 0: from the start). For
/// Each in Map goes on from where it is, so keys added or removed on the way are no trouble.
fn map_next_key(caller: &mut Caller<'_, HostState>, p: i32, l: i32, after: i32, what: &str) -> Result<Option<MapKey>, Error> {
    let after = if after < 0 { None } else { map_key_at(caller, after, what)? };
    with_stored(caller, p, l, false, what, |s| match s {
        Stored::Map(entries) => match &after {
            None => entries.keys().next().cloned(),
            Some(after) => entries.range::<MapKey, _>((std::ops::Bound::Excluded(after), std::ops::Bound::Unbounded)).next().map(|(k, _)| k.clone()),
        },
        Stored::List(_) => None,
    })
}

/// The map half of [`link_collections`]: values by keys of one type, in key order. A key goes and
/// comes as a value does (16 bytes, as `event_send` lists values).
fn link_maps(linker: &mut Linker<HostState>) -> Result<(), LinkError> {
    linker.func_wrap("bayleaf", "map_put", |mut caller: Caller<'_, HostState>, p: i32, l: i32, key: i32, value: i32| -> Result<i32, Error> {
        let Some(key) = map_key_at(&mut caller, key, "map_put")? else { return Ok(0) };
        let value = read_value(&mut caller, value, "map_put")?;
        let put = with_stored(&mut caller, p, l, false, "map_put", |s| {
            let Stored::Map(entries) = s else { return Ok(0) };
            if !entries.contains_key(&key) && entries.len() >= MAX_COLLECTION_ITEMS {
                return Err(());
            }
            entries.insert(key, value);
            Ok(1)
        })?;
        put.map_err(|()| fault(&mut caller, format!("map_put: a map holds at most {MAX_COLLECTION_ITEMS} keys")))
    })?;
    linker.func_wrap("bayleaf", "map_remove", |mut caller: Caller<'_, HostState>, p: i32, l: i32, key: i32| -> Result<i32, Error> {
        let Some(key) = map_key_at(&mut caller, key, "map_remove")? else { return Ok(0) };
        with_stored(&mut caller, p, l, false, "map_remove", |s| match s {
            Stored::Map(entries) => i32::from(entries.remove(&key).is_some()),
            Stored::List(_) => 0,
        })
    })?;
    linker.func_wrap("bayleaf", "map_clear", |mut caller: Caller<'_, HostState>, p: i32, l: i32| -> Result<(), Error> {
        with_stored(&mut caller, p, l, false, "map_clear", |s| {
            if let Stored::Map(entries) = s {
                entries.clear();
            }
        })
    })?;
    linker.func_wrap("bayleaf", "map_count", |mut caller: Caller<'_, HostState>, p: i32, l: i32| -> Result<i32, Error> {
        with_stored(&mut caller, p, l, false, "map_count", |s| if let Stored::Map(entries) = s { entries.len() as i32 } else { 0 })
    })?;
    linker.func_wrap("bayleaf", "map_get", |mut caller: Caller<'_, HostState>, p: i32, l: i32, key: i32, out: i32| -> Result<i32, Error> {
        match map_value(&mut caller, p, l, key, "map_get")? {
            Some(value) => write_value(&mut caller, out, &value, "map_get").map(|()| 1),
            None => Ok(0),
        }
    })?;
    linker.func_wrap("bayleaf", "map_text", |mut caller: Caller<'_, HostState>, p: i32, l: i32, key: i32, out: i32, cap: i32| -> Result<i32, Error> {
        let value = map_value(&mut caller, p, l, key, "map_text")?;
        write_text(&mut caller, value, out, cap, "map_text")
    })?;
    linker.func_wrap("bayleaf", "map_next", |mut caller: Caller<'_, HostState>, p: i32, l: i32, after: i32, out: i32| -> Result<i32, Error> {
        match map_next_key(&mut caller, p, l, after, "map_next")? {
            Some(key) => write_value(&mut caller, out, &key.arg(), "map_next").map(|()| 1),
            None => Ok(0),
        }
    })?;
    linker.func_wrap(
        "bayleaf",
        "map_next_text",
        |mut caller: Caller<'_, HostState>, p: i32, l: i32, after: i32, out: i32, cap: i32| -> Result<i32, Error> {
            let key = map_next_key(&mut caller, p, l, after, "map_next_text")?;
            write_text(&mut caller, key.map(|k| k.arg()), out, cap, "map_next_text")
        },
    )?;
    Ok(())
}

mod step {
    //! One step's updates, on one thread or on several.
    //!
    //! A step's units are the instances with a module of their own and the modules that run many
    //! objects. Each unit's call gives back an [`Outcome`]: the transforms it set, what it asks of the
    //! engine, its logs and how it went. The step applies outcomes in the order it lists its units, so
    //! the result does not depend on which thread ran what.
    //!
    //! On one thread each outcome is applied as soon as its call returns, so a script reads what the
    //! scripts before it set this step. On several, a [`Plan`] says what may run at once: a task is the
    //! units of one object (so several scripts on one object still run in turn and read each other),
    //! or modules that run many objects and share some, and runs on one thread. Tasks of one stage run
    //! at once and see the poses as the stage began, apart from what their own task set; writes to what
    //! every script shares (the game's state, Input Maps) wait for the stage's end. A module that runs
    //! many objects is split by object across up to [`super::SHARDS`] instances when it loads, so one
    //! script on many objects runs on several threads too. A script that asks to run alone (`"alone":
    //! true` in its description) is never split, ends the stage before it and runs by itself, as on
    //! one thread.

    use super::{
        Batch, Calls, FRAME_CHANGED, FRAME_ENTRY, FRAME_HANDLE_SHIFT, FRAME_RUNNING, Instance, LogLine, Message, PropertyWrite, Request, ScriptError,
        ScriptFault, Shares, StableId, StepFrame, add_timing, call, drain_logs, failing_object, frame_finite, handle_copy, merged_position, release_view, rt,
    };

    /// A transform a script set: its object's place in the view, the single-precision transform and
    /// the position in double precision.
    pub(super) type Put = (usize, [f32; 9], [f64; 3]);

    /// What a task's units set so far, by place in the view, for the units after them.
    pub(super) type Local = bayleaf_core::hash::IdMap<usize, ([f32; 9], [f64; 3])>;

    /// Whether this build can run a step's updates on several threads.
    pub(super) const PARALLEL_AVAILABLE: bool = cfg!(all(feature = "parallel", not(target_arch = "wasm32")));

    /// What one unit's call gave back, to apply to the step in its order.
    #[derive(Default)]
    pub(super) struct Outcome {
        /// Transforms set, in the order set.
        poses: Vec<Put>,
        requests: Vec<Request>,
        messages: Vec<Message>,
        property_writes: Vec<PropertyWrite>,
        deferred: Vec<crate::Deferred>,
        logs: Vec<LogLine>,
        /// The script's name and how long its call took, when the profiler records.
        took: Option<(String, std::time::Duration)>,
        /// The instances that stop (their places) and why.
        failed: Option<(Vec<usize>, ScriptFault)>,
    }

    impl Outcome {
        /// Takes what a call left in its store besides its own transform: other objects' transforms,
        /// requests, messages, property writes and waiting shared writes.
        fn take_shared(&mut self, state: &mut super::HostState, layout: &crate::Layout) {
            for (object, values, position) in state.writes.drain(..) {
                if let Some(index) = layout.index.get(&object) {
                    self.poses.push((*index, values, position));
                }
            }
            self.requests.append(&mut state.requests);
            self.messages.append(&mut state.outbox);
            self.property_writes.append(&mut state.property_writes);
            self.deferred.append(&mut state.deferred);
        }
    }

    /// What the units of a step read while they run.
    pub(super) struct Run<'a> {
        pub shares: &'a Shares<'a>,
        pub world: &'a crate::WorldView,
        pub layout: &'a crate::Layout,
        pub instances: &'a [Instance],
        pub dt: f32,
        pub timing: bool,
    }

    /// The transform of the object at `index` for a call: as its task set it, else as the step (or on
    /// several threads, the stage) has it.
    fn pose_at(poses: &super::Poses, world: &crate::WorldView, local: &Local, index: usize) -> ([f32; 9], [f64; 3]) {
        local.get(&index).copied().unwrap_or_else(|| poses.get(world, index))
    }

    impl Run<'_> {
        /// Runs `bayleaf_update(dt)` of the instance at `place` (a module of its own).
        pub fn own(&self, place: usize, poses: &super::Poses, local: &Local, defer: bool, out: &mut Outcome) {
            let entry = &self.instances[place];
            let Calls::Own { update: Some(update), .. } = &entry.calls else { return };
            let update = handle_copy(update);
            let mut store = entry.store();
            {
                let state = store.data_mut();
                (state.transform, state.position) = pose_at(poses, self.world, local, entry.view_index);
                state.transform_changed = false;
                self.shares.prepare_shared(state);
                state.defer = defer;
            }
            let started = self.timing.then(bayleaf_core::time::Instant::now);
            let dt = self.dt;
            let result = call(&mut store, &entry.module_name, 1, |store| update.call(store, dt));
            if let Some(started) = started {
                out.took = Some((entry.script_name.clone(), started.elapsed()));
            }
            drain_logs(&mut store, &entry.script_name, &mut out.logs);
            let state = store.data_mut();
            state.defer = false;
            match result {
                Ok(()) => {
                    if std::mem::take(&mut state.transform_changed) {
                        out.poses.push((entry.view_index, state.transform, state.position));
                    }
                    out.take_shared(state, self.layout);
                    if !defer {
                        release_view(state);
                    }
                }
                Err(error) => {
                    state.writes.clear();
                    // What it set of the game's state before it stopped stays set, as on one thread.
                    out.deferred.append(&mut state.deferred);
                    if !defer {
                        release_view(state);
                    }
                    out.failed = Some((vec![place], ScriptFault { object: entry.object, script: entry.script_name.clone(), error }));
                }
            }
        }

        /// Runs `bayleaf_update_all(dt)` of a module that runs many objects.
        pub fn batch(&self, batch: &Batch, poses: &super::Poses, local: &Local, defer: bool, out: &mut Outcome) {
            let mut store = batch.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // The frame, in one pass: each running object's transform, handle and flags.
            {
                let state = store.data_mut();
                self.shares.prepare_shared(state);
                state.defer = defer;
                let slots = state.parked.len();
                state.step.begin(slots);
                state.slot_handles.clear();
                state.slot_handles.resize(slots, 0);
                for (slot, view) in batch.slots.iter().zip(&batch.views) {
                    let (transform, position) = pose_at(poses, self.world, local, *view as usize);
                    let handle = *view + 1;
                    state.step.set_entry(*slot as usize, &transform, &position, FRAME_RUNNING | handle << FRAME_HANDLE_SHIFT);
                    if let Some(kept) = state.slot_handles.get_mut(*slot as usize) {
                        *kept = handle as i32;
                    }
                }
                state.flag_changed_properties();
                // Host functions called before any select are about the object selected last.
                state.touch();
            }
            let Some(first) = batch.places.first().map(|p| &self.instances[*p]) else {
                store.data_mut().defer = false;
                return;
            };
            let (module_name, script_name) = (first.module_name.clone(), first.script_name.clone());
            let started = self.timing.then(bayleaf_core::time::Instant::now);
            let calls = batch.places.len() as u64;
            let dt = self.dt;
            let mut result = call(&mut store, &module_name, calls, |store| batch.update_all.call(store, dt));
            // The frame the module gave back, read where it is in the module's memory.
            let memory = first.module.get_export(&mut *store, "memory").and_then(rt::Extern::into_memory);
            let returned = store.data_mut().step.returned_at.take().zip(memory);
            if result.is_ok()
                && let Some(((at, count), memory)) = returned
                && !frame_finite(memory.data(&*store).get(at..at + count * FRAME_ENTRY).unwrap_or_default())
            {
                result = Err(ScriptError::Trapped { module: module_name.clone(), message: "frame_set: values must be finite numbers".to_owned() });
            }
            if let Some(started) = started {
                out.took = Some((script_name.clone(), started.elapsed()));
            }
            // The object whose update failed, if one did: the one its frame marks as being updated,
            // else the one selected when it stopped.
            let failing: StableId =
                if result.is_err() { failing_object(&mut store, &first.module, self.instances, &batch.places) } else { store.data().object };
            let state = store.data_mut();
            state.step.active = false;
            state.defer = false;
            // Lines of the scripts its calls called come first; then only the objects the call selected
            // can have logs, or a transform set through the host, in the order of their slots, which is
            // the order they loaded in.
            out.logs.append(&mut state.nested_logs);
            let mut touched = std::mem::take(&mut state.step.touched);
            touched.sort_unstable();
            for &slot in &touched {
                let Some(entry) = batch.place_of.get(slot).and_then(|p| self.instances.get(*p as usize)) else { continue };
                let Some(view) = state.slot_view(slot) else { continue };
                if std::mem::take(view.changed) && result.is_ok() {
                    out.poses.push((entry.view_index, *view.transform, *view.position));
                }
                if !view.logs.is_empty() {
                    out.logs.extend(view.logs.drain(..).map(|text| LogLine { object: entry.object, script: entry.script_name.clone(), text }));
                }
            }
            state.step.touched = touched;
            if result.is_ok() {
                out.take_shared(state, self.layout);
                // The frame the module gave back: each running object's changed transform.
                let (bytes, count) = match &returned {
                    Some(((at, count), memory)) => (memory.data(&*store).get(*at..*at + *count * FRAME_ENTRY).unwrap_or_default(), *count),
                    None => (&[][..], 0),
                };
                let state = store.data();
                for slot in 0..count {
                    let Some((values, precise, flags)) = StepFrame::entry(bytes, slot) else { break };
                    if flags & FRAME_CHANGED == 0 {
                        continue;
                    }
                    let Some((_, before, given)) = StepFrame::entry(&state.step.entries, slot) else { continue };
                    let Some(view) = ((given >> FRAME_HANDLE_SHIFT) as usize).checked_sub(1).filter(|_| given & FRAME_RUNNING != 0) else { continue };
                    // The entry's precise position, when the module set it (it narrows to the single-
                    // precision one); else the single-precision one, keeping the old where it agrees.
                    let narrowed = precise.map(|p| p as f32);
                    let position = if narrowed == [values[0], values[1], values[2]] && precise.iter().all(|p| p.is_finite()) {
                        precise
                    } else {
                        merged_position(&values, before)
                    };
                    out.poses.push((view, values, position));
                }
            } else {
                state.writes.clear();
                out.deferred.append(&mut state.deferred);
                for slot in &batch.slots {
                    if let Some(view) = state.slot_view(*slot as usize) {
                        *view.running = false;
                    }
                }
            }
            if !defer {
                release_view(store.data_mut());
            }
            drop(store);
            if let Err(error) = result {
                // An error stops the module, and with it every object it runs: the error is the one
                // object's whose update it was in.
                let others = batch.places.len().saturating_sub(1);
                let error = if others == 0 { error } else { super::with_others(error, others) };
                out.failed = Some((batch.places.clone(), ScriptFault { object: failing, script: script_name, error }));
            }
        }
    }

    /// Where outcomes go: the step's poses and what it gathers for after the scripts ran.
    pub(super) struct Done<'a> {
        pub poses: &'a mut super::Poses,
        pub requests: &'a mut Vec<Request>,
        pub messages: &'a mut Vec<Message>,
        pub property_writes: &'a mut Vec<PropertyWrite>,
        pub timings: &'a mut Vec<(String, std::time::Duration)>,
        pub state: &'a crate::SharedState,
        pub input_maps: &'a crate::actions::SharedInput,
        pub faults: Vec<ScriptFault>,
        pub logs: Vec<LogLine>,
        /// Places of the instances that stopped.
        pub stopped: Vec<usize>,
    }

    impl Done<'_> {
        fn apply(&mut self, out: &mut Outcome) {
            for (index, values, position) in out.poses.drain(..) {
                self.poses.put(index, values, position);
            }
            self.requests.append(&mut out.requests);
            self.messages.append(&mut out.messages);
            self.property_writes.append(&mut out.property_writes);
            if !out.deferred.is_empty() {
                crate::apply_deferred(std::mem::take(&mut out.deferred), self.state, self.input_maps);
            }
            self.logs.append(&mut out.logs);
            if let Some((name, took)) = out.took.take() {
                add_timing(self.timings, &name, took);
            }
            if let Some((places, fault)) = out.failed.take() {
                self.stopped.extend(places);
                self.faults.push(fault);
            }
        }
    }

    /// How a list of units runs on several threads, in stages.
    #[derive(Default)]
    pub(super) struct Plan {
        stages: Vec<Stage>,
    }

    enum Stage {
        /// Tasks that run at once, each a list of units (by their index in the step's list) that run in
        /// turn on one thread.
        Together(Vec<Vec<u32>>),
        /// A unit that runs by itself, after everything before it.
        Alone(u32),
    }

    impl Plan {
        /// The plan for units given in order, each with whether it runs alone and the objects it runs:
        /// units that share an object go in one task.
        pub fn of(units: impl Iterator<Item = (bool, Vec<StableId>)>) -> Self {
            let mut stages = Vec::new();
            // The stage being made: its tasks, and which task each object's units are in.
            let mut tasks: Vec<Vec<u32>> = Vec::new();
            let mut task_of: std::collections::HashMap<StableId, usize> = std::collections::HashMap::new();
            for (index, (alone, objects)) in units.enumerate() {
                let index = index as u32;
                if alone {
                    if !tasks.is_empty() {
                        stages.push(Stage::Together(std::mem::take(&mut tasks)));
                    }
                    task_of.clear();
                    stages.push(Stage::Alone(index));
                    continue;
                }
                // Every task holding one of its objects becomes one, with this unit.
                let mut joined: Vec<usize> = objects.iter().filter_map(|o| task_of.get(o).copied()).collect();
                joined.sort_unstable();
                joined.dedup();
                let task = match joined.split_first() {
                    None => {
                        tasks.push(Vec::new());
                        tasks.len() - 1
                    }
                    Some((&first, rest)) => {
                        for &other in rest {
                            let moved = std::mem::take(&mut tasks[other]);
                            tasks[first].extend(moved);
                        }
                        if !rest.is_empty() {
                            tasks[first].sort_unstable();
                            for at in task_of.values_mut() {
                                if rest.contains(at) {
                                    *at = first;
                                }
                            }
                        }
                        first
                    }
                };
                tasks[task].push(index);
                for object in objects {
                    task_of.insert(object, task);
                }
            }
            if !tasks.is_empty() {
                stages.push(Stage::Together(tasks));
            }
            // Tasks merged into others are left empty.
            for stage in &mut stages {
                if let Stage::Together(tasks) = stage {
                    tasks.retain(|t| !t.is_empty());
                }
            }
            Self { stages }
        }
    }

    /// One unit's call: the runner, the unit's index, the poses, its task's own puts, whether shared
    /// writes wait, and where its outcome goes.
    pub(super) type Unit<'u> = dyn Fn(&Run<'_>, usize, &super::Poses, &Local, bool, &mut Outcome) + Sync + 'u;

    /// Runs `count` units: in turn on this thread, each applied as it returns; or by `plan` on several.
    pub(super) fn run_plan(run: &Run<'_>, done: &mut Done<'_>, plan: &Plan, count: usize, parallel: bool, unit: &Unit<'_>) {
        let mut out = Outcome::default();
        let none = Local::default();
        if !parallel {
            for index in 0..count {
                unit(run, index, done.poses, &none, false, &mut out);
                done.apply(&mut out);
            }
            return;
        }
        for stage in &plan.stages {
            match stage {
                Stage::Alone(index) => {
                    unit(run, *index as usize, done.poses, &none, false, &mut out);
                    done.apply(&mut out);
                }
                Stage::Together(tasks) => {
                    let poses: &super::Poses = done.poses;
                    let mut outcomes = together(tasks, |task| {
                        let mut local = Local::default();
                        let mut outs = Vec::with_capacity(task.len());
                        for &index in task {
                            let mut out = Outcome::default();
                            unit(run, index as usize, poses, &local, true, &mut out);
                            if task.len() > 1 {
                                local.extend(out.poses.iter().map(|(index, values, position)| (*index, (*values, *position))));
                            }
                            outs.push((index, out));
                        }
                        outs
                    });
                    outcomes.sort_unstable_by_key(|(index, _)| *index);
                    for (_, mut out) in outcomes {
                        done.apply(&mut out);
                    }
                }
            }
        }
    }

    /// Runs `f` on every task, on the thread pool when this build has one, and gives back every
    /// outcome (in no fixed order).
    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    fn together(tasks: &[Vec<u32>], f: impl Fn(&[u32]) -> Vec<(u32, Outcome)> + Send + Sync) -> Vec<(u32, Outcome)> {
        use rayon::prelude::{IntoParallelRefIterator, ParallelIterator};
        tasks.par_iter().flat_map_iter(|task| f(task)).collect()
    }

    #[cfg(not(all(feature = "parallel", not(target_arch = "wasm32"))))]
    fn together(tasks: &[Vec<u32>], f: impl Fn(&[u32]) -> Vec<(u32, Outcome)> + Send + Sync) -> Vec<(u32, Outcome)> {
        tasks.iter().flat_map(|task| f(task)).collect()
    }
}

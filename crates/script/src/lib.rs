//! L4: WebAssembly script host. Implements the ABI in `docs/script-abi.md`.
//!
//! Each `script` component gets its own WebAssembly instance: interpreted by wasmi (everywhere, the
//! web build included) or, with the `compiled` feature, compiled to machine code by wasmtime. The
//! host (`host.rs`) is the same code for both. Every call is metered with fuel and memory is capped,
//! so a broken script stops itself, not the editor.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bayleaf_core::StableId;
use bayleaf_core::math::{DMat4, DVec3};
use bayleaf_scene::Scene;
use bayleaf_scene::components::Transform;
use bayleaf_scene::components::{DeclaredProperty, PropertyShape, PropertyType, PropertyValue};

pub mod actions;
pub mod drawing;
mod native;
pub use native::NativeScript;
pub mod touch;
pub mod visual;

/// File extension of visual scripts, which compile to modules when loaded.
pub const VISUAL_EXTENSION: &str = "bscript";

/// The first bytes of every WebAssembly module.
pub const WASM_MAGIC: &[u8] = b"\0asm";

/// The WebAssembly module of a script file: a `.wasm` file as it is, a visual script compiled (or
/// as it is, when an export already compiled it).
pub fn module_bytes(path: &Path) -> Result<Vec<u8>, ScriptError> {
    module_bytes_with(path, false)
}

/// As [`module_bytes`]; with `traced`, a visual script compiles with trace points
/// (`visual::compile_traced`), which a debugging host turns on for the files it watches.
pub fn module_bytes_with(path: &Path, traced: bool) -> Result<Vec<u8>, ScriptError> {
    let read_error = |e: std::io::Error| ScriptError::Read { path: path.display().to_string(), message: e.to_string() };
    if path.extension().is_some_and(|e| e == VISUAL_EXTENSION) {
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        let bytes = bayleaf_core::files::read(path).map_err(read_error)?;
        // An exported game keeps its visual scripts already compiled.
        if bytes.starts_with(WASM_MAGIC) {
            return Ok(bytes);
        }
        let text = String::from_utf8(bytes).map_err(|e| ScriptError::Invalid(name.clone(), e.to_string()))?;
        let graph = bayleaf_graph::Graph::from_json(&text, visual::catalog()).map_err(|e| ScriptError::Invalid(name.clone(), e.to_string()))?;
        let compiled = if traced { visual::compile_traced(&graph) } else { visual::compile(&graph) };
        return compiled.map_err(|p| ScriptError::Invalid(name, bayleaf_graph::summary(&p)));
    }
    bayleaf_core::files::read(path).map_err(read_error)
}

/// ABI version the host implements.
pub const ABI_VERSION: i32 = 1;
/// Instructions one call may run before it is stopped, unless the game sets another limit
/// ([`ScriptHost::set_fuel_per_call`]).
pub const FUEL_PER_CALL: u64 = 10_000_000;
/// The least and the most a game may let one call run.
pub const MIN_FUEL_PER_CALL: u64 = 100_000;
pub const MAX_FUEL_PER_CALL: u64 = 1_000_000_000;
/// Largest linear memory a script may grow to.
pub const MEMORY_LIMIT: usize = 64 << 20;
/// Longest text a single `log` call may pass.
const MAX_LOG_BYTES: usize = 4096;
/// Log lines kept; older ones are dropped.
const MAX_LOG_LINES: usize = 1000;

/// Why a script could not load or stopped running. Messages are shown to the user.
#[derive(Clone, Debug, thiserror::Error, PartialEq)]
pub enum ScriptError {
    #[error("cannot read {path}: {message}")]
    Read { path: String, message: String },
    #[error("{0} is not a valid script: {1}")]
    Invalid(String, String),
    #[error("{module}: {message}")]
    Trapped { module: String, message: String },
    #[error("{module} uses script ABI {found}, but this engine needs {expected}")]
    AbiMismatch { module: String, found: i32, expected: i32 },
    /// Scripts cannot run the way asked here (a runtime this build lacks).
    #[error("{0}")]
    Unavailable(String),
}

/// Each object's named interface elements as they show: their value and their text, by object and
/// element name. The engine fills it before scripts run.
pub type InterfaceValues = std::collections::HashMap<(StableId, String), (f64, String)>;

/// What a script changes in an Interface element while the game plays.
#[derive(Clone, Debug, PartialEq)]
pub enum InterfaceChange {
    Text(String),
    Value(f64),
    Visible(bool),
    /// A new element named as the request's element, into the element named `parent` ("" for the
    /// root): `what` is a kind (`button`) or a layout file (`.bui`) used as a part.
    Add {
        parent: String,
        what: String,
    },
    /// The element goes, with what it holds.
    Remove,
    /// One style property of the element set over what its files say (an empty value puts back
    /// what they say).
    Style {
        property: String,
        value: String,
    },
    /// A class added to the element, taken off it, or made its only one (none when empty).
    Class {
        class: String,
        change: ClassChange,
    },
    /// The keyboard and gamepad focus moved to the element; its scripts hear `focused:<name>`.
    Focus,
}

/// How [`InterfaceChange::Class`] changes an element's classes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassChange {
    Add,
    Remove,
    /// The element has this class only (none when the class is empty).
    Only,
}

/// What a script asks of a Cutscene Player (`cutscene_*` host functions), done after the step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CutsceneAction {
    /// Play its cutscene from the start.
    Play,
    /// Stop it where it is; the scene's own camera shows again.
    Stop,
    /// Pause it where it is (`true`), or go on (`false`).
    Pause(bool),
    /// Move it to this many seconds from its start.
    Seek(f32),
}

/// What a script asks of an object's animation (`animation_*` host functions), done after the step
/// as the `animation.*` commands do it.
#[derive(Clone, Debug, PartialEq)]
pub enum AnimationAction {
    /// Play a clip on the whole skeleton, fading from what played over `fade` seconds.
    Play {
        clip: String,
        fade: f32,
        looping: bool,
    },
    /// Fade to the rest pose over `fade` seconds.
    Stop {
        fade: f32,
    },
    Number {
        name: String,
        value: f32,
    },
    Flag {
        name: String,
        value: bool,
    },
    Trigger {
        name: String,
    },
    /// Hold a morph target of the object's model at `weight`, or (`None`) give it back to its
    /// animations and the file.
    Morph {
        name: String,
        weight: Option<f32>,
    },
    /// Set how much the limb of the object's Inverse Kinematics that ends at `joint` reaches, from
    /// 0 to 1.
    LimbWeight {
        joint: String,
        weight: f32,
    },
    /// Set the object that limb reaches for (`None` for none).
    LimbTarget {
        joint: String,
        target: Option<StableId>,
    },
    /// Turn the object's skeleton bodies limp, or back to following its animation.
    Limp {
        limp: bool,
    },
}

/// What scripts read of the animated objects: each one's animation state, and its joints' places in
/// the world (position, rotation in degrees, scale), as the engine posed them after the last step.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AnimationView {
    pub objects: HashMap<StableId, AnimatedView>,
}

/// One animated object, as scripts read it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AnimatedView {
    /// The animation state it is in, when it runs animation states.
    pub state: Option<String>,
    /// Its model's joints' names, by node.
    pub names: Arc<[String]>,
    /// Each joint's place in the world: position, rotation (Euler degrees, X then Y then Z), scale.
    pub joints: Vec<[f32; 9]>,
}

/// A behaviour tree value as scripts read and set it: whole numbers and true or false read as
/// numbers (true is 1), and a number set on them is rounded or tested against zero. Text and lists
/// are shared, so handing them to scripts each step copies nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum TreeValue {
    Number(f64),
    Vector([f32; 3]),
    /// An object, or none.
    Object(Option<StableId>),
    /// Text, or a file of the project by its path (empty for none).
    Text(Arc<str>),
    /// A list: its items as `tree_list_get` gives them, each of the list's type (never a list).
    List(Arc<[EventArg]>),
    /// A map by text: its keys in order, each with its value as `tree_map_get` gives it (never a
    /// list or map).
    Map(Arc<[(String, EventArg)]>),
}

/// How a script changes a map tree value (`tree_map_put`, `tree_map_remove`, `tree_map_clear`).
#[derive(Clone, Debug, PartialEq)]
pub enum TreeMapChange {
    /// The value under the key, in place of what was there.
    Set(String, EventArg),
    /// The key and its value out.
    Remove(String),
    Clear,
}

/// How a script changes a list tree value (`tree_list_put`, `tree_list_remove`, `tree_list_clear`).
#[derive(Clone, Debug, PartialEq)]
pub enum TreeListChange {
    /// At the end.
    Add(EventArg),
    /// At the index, the items from there on moving along.
    Insert(usize, EventArg),
    /// In place of the item at the index.
    Replace(usize, EventArg),
    /// The item at the index out.
    Remove(usize),
    Clear,
}

/// What a script asks of an object's behaviour tree (`tree_*` host functions), done after the step.
#[derive(Clone, Debug, PartialEq)]
pub enum BehaviourRequest {
    /// Set a tree value.
    Set { name: String, value: TreeValue },
    /// Change a list tree value.
    List { name: String, change: TreeListChange },
    /// Change a map tree value.
    Map { name: String, change: TreeMapChange },
    /// Finish the Run Function task the tree waits on, as succeeded or failed.
    Finish { succeeded: bool },
}

/// What scripts read of the objects running behaviour trees: each one's tree values, as the last
/// step left them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BehaviourView {
    pub objects: HashMap<StableId, Vec<(String, TreeValue)>>,
}

impl BehaviourView {
    /// The value `name` of the tree on `object`, when it has one.
    pub fn value(&self, object: StableId, name: &str) -> Option<&TreeValue> {
        self.objects.get(&object)?.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }
}

/// What a script asks of a Particle Emitter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleAction {
    Play,
    Stop,
    /// Start this many particles at once.
    Burst(u32),
}

/// One problem with one of an object's scripts.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptFault {
    pub object: StableId,
    /// Display name of the script, e.g. `Spinner`.
    pub script: String,
    pub error: ScriptError,
}

/// A line written by a script.
#[derive(Clone, Debug, PartialEq)]
pub struct LogLine {
    pub object: StableId,
    /// Display name of the script, e.g. `Spinner`.
    pub script: String,
    pub text: String,
}

/// What a visual script with trace points did while the host watched its file (see
/// [`ScriptHost::set_debug`] and `visual::compile_traced`).
#[derive(Clone, Debug, PartialEq)]
pub struct DebugEvent {
    /// The object whose script it was.
    pub object: StableId,
    /// The script's module file, as it was loaded.
    pub path: PathBuf,
    pub kind: DebugKind,
}

/// One thing a watched visual script did, in the order it did them.
#[derive(Clone, Debug, PartialEq)]
pub enum DebugKind {
    /// A node with a breakpoint is about to run on this object; what the object's script does next
    /// in the step is recorded from here on, watched or not.
    Hit(u32),
    /// A node ran, its flow coming from node `from` (`None`: an event or a function begins there).
    Ran { node: u32, from: Option<u32> },
    /// An input of `node` read this value through its link.
    Value { node: u32, pin: String, value: DebugValue },
}

/// A value a link carried, as the script had it.
#[derive(Clone, Debug, PartialEq)]
pub enum DebugValue {
    Number(f32),
    /// Part 0, 1 or 2 (X, Y, Z, or red, green, blue) of three numbers.
    Part(usize, f32),
    Whole(i32),
    Bool(bool),
    /// An object, or none (also one gone since).
    Object(Option<StableId>),
    Text(String),
}

/// What the host watches of one module file: the object whose every node and value is recorded,
/// and the nodes whose running stops play.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DebugWatch {
    pub object: Option<StableId>,
    pub breakpoints: Vec<u32>,
}

/// Events one store keeps between two takes; more are dropped.
const MAX_DEBUG_EVENTS: usize = 10_000;
/// Longest text value a trace keeps, in bytes.
const MAX_DEBUG_TEXT: usize = 200;

/// What a store of a watched file records ([`HostState::debug`]).
struct DebugRecord {
    path: PathBuf,
    watch: DebugWatch,
    /// Objects that ran a breakpoint since the last take: from then on they are followed too.
    hit: Vec<StableId>,
    events: Vec<DebugEvent>,
}

impl DebugRecord {
    fn new(path: PathBuf, watch: DebugWatch) -> Self {
        Self { path, watch, hit: Vec::new(), events: Vec::new() }
    }

    /// Whether what `object`'s script does is recorded.
    fn follows(&self, object: StableId) -> bool {
        self.watch.object == Some(object) || self.hit.contains(&object)
    }

    fn push(&mut self, object: StableId, kind: DebugKind) {
        if self.events.len() < MAX_DEBUG_EVENTS {
            self.events.push(DebugEvent { object, path: self.path.clone(), kind });
        }
    }

    /// Node `node` runs on `object`, its flow from `from` (negative: none).
    fn ran(&mut self, object: StableId, node: i32, from: i32) {
        let Ok(node) = u32::try_from(node) else { return };
        if self.watch.breakpoints.contains(&node) && !self.hit.contains(&object) {
            self.hit.push(object);
            self.push(object, DebugKind::Hit(node));
        }
        if self.follows(object) {
            self.push(object, DebugKind::Ran { node, from: u32::try_from(from).ok() });
        }
    }
}

/// Largest description text a script may return from `bayleaf_describe`.
const MAX_DESCRIPTION_BYTES: u32 = 64 * 1024;

/// Per-frame input the host passes to scripts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Input {
    /// Names of the keys held down, as in `docs/script-abi.md`.
    pub keys: HashSet<String>,
    /// The pointer over the game view, from (-1, -1) at the bottom left to (1, 1) at the top right;
    /// `None` when it is outside the view.
    pub pointer: Option<[f32; 2]>,
    /// Mouse buttons held: bit 0 left, bit 1 right, bit 2 middle. None while the pointer is over
    /// an interface element that takes it.
    pub buttons: u8,
    /// The pointer is over an interface element that takes it (so its clicks are the interface's).
    pub over_interface: bool,
    /// The first connected gamepad, if any.
    pub pad: Option<Pad>,
    /// How far the pointer moved over the game view since the last step, in the units of
    /// `pointer` (+Y up); 0 while it is outside the view.
    pub motion: [f32; 2],
    /// Mouse wheel notches this step, +up (away from the player); 0 while the pointer is outside
    /// the view.
    pub wheel: f32,
    /// How far the mouse itself moved since the last step, in about pixels (+Y up), unclamped and
    /// also while the pointer is held: 0 while the pointer is outside the view and not locked.
    pub motion_raw: [f32; 2],
    /// The pointer is locked to the game: hidden and held, with only `motion_raw` moving.
    pub pointer_locked: bool,
    /// The fingers on the game view, in the order they went down.
    pub touches: Vec<touch::Touch>,
    /// What the fingers did in this step.
    pub gestures: touch::Gestures,
    /// The on-screen controls (interface sticks and buttons) by element name, as the player holds
    /// them now.
    pub screen: BTreeMap<String, ScreenControl>,
    /// The connected gamepad can vibrate here (the system and the gamepad allow it).
    pub pad_vibrates: bool,
}

/// Longest a gamepad vibrates for one ask, in seconds.
pub const MAX_VIBRATION_SECONDS: f32 = 10.0;

/// An on-screen control as the player holds it: a stick's lean (x right, y up, each -1 to 1, at
/// most 1 long) and whether it, or a button, is pressed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScreenControl {
    pub value: [f32; 2],
    pub pressed: bool,
}

/// A gamepad: sticks and triggers (by [`PAD_AXES`]) and the buttons held (bit i: [`PAD_BUTTONS`][i]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pad {
    /// Sticks from -1 to 1 (x right, y up), triggers from 0 to 1.
    pub axes: [f32; 6],
    pub buttons: u32,
}

/// Names of a gamepad's axes, by index.
pub const PAD_AXES: [&str; 6] = ["LeftX", "LeftY", "RightX", "RightY", "LeftTrigger", "RightTrigger"];
/// Names of a gamepad's buttons, by bit. South is the bottom face button, North the top one.
pub const PAD_BUTTONS: [&str; 16] = [
    "South",
    "East",
    "West",
    "North",
    "LeftBumper",
    "RightBumper",
    "LeftTrigger",
    "RightTrigger",
    "Select",
    "Start",
    "LeftStick",
    "RightStick",
    "Up",
    "Down",
    "Left",
    "Right",
];

/// Something a script asked for that changes which objects exist. The play loop does these
/// after the step, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Place a copy of a prefab file at a world position. `by` is the asking script's object.
    Spawn { by: StableId, prefab: String, position: [f32; 3] },
    /// Delete an object and its children.
    Destroy(StableId),
    /// Push a physics body by an impulse (world space). `by` is the asking script's object.
    Push { by: StableId, object: StableId, impulse: [f32; 3] },
    /// Lock the pointer to the game (hide and hold it) or free it.
    PointerLock { by: StableId, on: bool },
    /// Make the gamepad vibrate: its strong (low) and weak (high) motors, each 0 to 1, for a time.
    Vibrate { by: StableId, strong: f32, weak: f32, seconds: f32 },
    /// Set a physics body's velocity (world units per second).
    SetVelocity { by: StableId, object: StableId, velocity: [f32; 3] },
    /// Set a character's walking velocity (world units per second).
    Walk { by: StableId, object: StableId, velocity: [f32; 3] },
    /// Make a character on the ground jump with an upward speed.
    Jump { by: StableId, object: StableId, speed: f32 },
    /// Let a 2D character drop through the one-way colliders under it, for some seconds.
    DropThrough { by: StableId, object: StableId, seconds: f32 },
    /// Set a character's carried velocity (jumps, falls, pushes), or add to it.
    CharacterVelocity { by: StableId, object: StableId, velocity: [f32; 3], add: bool },
    /// Send the object's Navigation Agent to a point (world space) along a path.
    MoveTo { by: StableId, object: StableId, to: [f32; 3] },
    /// Stop the object's Navigation Agent where it is.
    StopMoving { by: StableId, object: StableId },
    /// Start, stop or burst the object's Particle Emitter.
    Particles { by: StableId, object: StableId, action: ParticleAction },
    /// Play, fade or stop a clip, or set a parameter, of the object's animation.
    Animation { by: StableId, object: StableId, action: AnimationAction },
    /// Set a value of the object's behaviour tree, or finish the task it waits on.
    Behaviour { by: StableId, object: StableId, request: BehaviourRequest },
    /// Change an element of the object's Interface (an empty `element`: the whole interface).
    Interface { by: StableId, object: StableId, element: String, change: InterfaceChange },
    /// Play the object's Audio Source.
    PlaySound { by: StableId, object: StableId },
    /// Stop the sounds the object plays.
    StopSound { by: StableId, object: StableId },
    /// Play the object's Keyframe Animation from its start, or stop it where it is.
    KeyframeAnimation { by: StableId, object: StableId, play: bool },
    /// Play, stop, pause or move the cutscene of the object's Cutscene Player.
    Cutscene { by: StableId, object: StableId, action: CutsceneAction },
    /// Play a sound file once (relative to the project folder) from a world position, at a volume.
    PlaySoundAt { by: StableId, path: String, position: [f32; 3], volume: f32 },
    /// Load a scene file (relative to the project folder): in place of the playing one, or added to it.
    LoadScene { by: StableId, path: String, additive: bool },
    /// Remove the scenes added from this file while playing.
    UnloadScene { by: StableId, path: String },
    /// Load a content pack ahead (and those it builds on), held until `UnloadPack`.
    LoadPack { by: StableId, name: String },
    /// Let go of a content pack loaded by hand.
    UnloadPack { by: StableId, name: String },
    /// Set a field of a component (`pointLight`, `intensity`): a number takes `value[0]`, true/false
    /// whether it is not 0, a vector or colour its first parts from `value`.
    SetField { by: StableId, object: StableId, component: &'static str, field: String, value: [f32; 3] },
    /// Put an object on a layer, 0 to 31.
    SetLayer { by: StableId, object: StableId, layer: u8 },
    /// Switch an object on or off (its Active component).
    SetActive { by: StableId, object: StableId, active: bool },
    /// Show another image (relative to the project folder; `/` between folders; empty for none) on
    /// the object's Sprite, all of it; an exported game's packed image shows from its sheet.
    SpriteImage { by: StableId, object: StableId, image: String },
    /// Ask the camera on the object, whose Camera Picture is on, to draw its picture again at the
    /// next frame drawn, as `picture.refresh` does (for a picture drawn When Asked).
    RefreshPicture { by: StableId, object: StableId },
    /// Set a value of the scene's lighting (one of [`LIGHTING_FIELDS`]), the way `SetField` sets a
    /// component's field.
    SetLighting { by: StableId, field: String, value: [f32; 3] },
    /// Save the game to a slot: the playing scene's kept objects, with the game's label and, when
    /// `picture`, a small picture of the game.
    SaveSlot { by: StableId, name: String, label: String, picture: bool },
    /// Load a slot: its scene again, and the state it kept.
    LoadSlot { by: StableId, name: String },
    /// Delete a slot.
    DeleteSlot { by: StableId, name: String },
}

/// Finds a path on the baked navigation from one world point to another: its corners, the first
/// where it starts; `None` when there is no way.
pub type PathFinder = Box<dyn Fn([f64; 3], [f64; 3]) -> Option<Vec<[f64; 3]>> + Send + Sync>;

/// What navigation tells scripts as a step begins: each Navigation Agent's status (1 moving, 2
/// arrived, 3 no path; idle agents are left out), and paths on the baked ground.
#[derive(Default)]
pub struct NavigationView {
    pub status: HashMap<StableId, i32>,
    pub paths: Option<PathFinder>,
}

/// A place on a Spline, in world space, and how long the whole spline is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplineSample {
    pub position: [f64; 3],
    /// Along the spline, unit length.
    pub direction: [f32; 3],
    /// Square to the direction, as near to world +Y as that allows.
    pub up: [f32; 3],
    pub length: f64,
}

/// Samples the Spline of an object at a distance along it in world units (round again on a closed
/// one, held at the ends of an open one); `None` when the object has no Spline.
pub type SplineSampler = Box<dyn Fn(StableId, f64) -> Option<SplineSample> + Send + Sync>;

/// What the splines module tells scripts as a step begins: a way to sample the scene's Splines.
/// Without the module (or with it turned off) there is none, and every object reads as having no
/// Spline.
#[derive(Default)]
pub struct SplineView {
    pub sample: Option<SplineSampler>,
}

/// The values of the scene's lighting scripts read and set (`lighting_get`, `lighting_set`), by
/// their names: colours, numbers, true/false, and the sun's rotation in degrees.
pub const LIGHTING_FIELDS: &[&str] =
    &["skyColor", "horizonColor", "groundColor", "ambient", "fogDistance", "showSky", "sun", "sunColor", "sunIntensity", "sunRotation"];

/// Named numbers the game keeps while it plays: the game's own, each player's (a player is an
/// object with Player Control), the saved ones that last from one play to the next, and how the
/// game ended. Everything starts empty, except saved values the project kept; reading a name that
/// was never set gives nothing, not an error.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameState {
    pub game: BTreeMap<String, f64>,
    pub players: BTreeMap<StableId, BTreeMap<String, f64>>,
    /// Kept between plays (the engine loads and writes them), such as a best score.
    pub saved: BTreeMap<String, f64>,
    /// `Some(true)` won, `Some(false)` lost; the first ending counts.
    pub outcome: Option<bool>,
}

/// Whose value: the game's, a player's, or a saved one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Game,
    Player(StableId),
    Saved,
}

/// Most values in the game's state, in each player's, and saved.
pub const MAX_STATE_VALUES: usize = 1024;

/// Whether a name and number may be kept: a name of 1 to 64 bytes and a finite number.
pub fn valid_value(name: &str, value: f64) -> bool {
    !name.is_empty() && name.len() <= 64 && value.is_finite()
}

impl GameState {
    /// Sets a value; false when the name is not 1 to 64 bytes, the number is not finite, or the
    /// state is full.
    pub fn set(&mut self, scope: Scope, name: &str, value: f64) -> bool {
        if !valid_value(name, value) {
            return false;
        }
        let map = match scope {
            Scope::Game => &mut self.game,
            Scope::Player(id) => self.players.entry(id).or_default(),
            Scope::Saved => &mut self.saved,
        };
        if map.len() >= MAX_STATE_VALUES && !map.contains_key(name) {
            return false;
        }
        map.insert(name.to_owned(), value);
        true
    }

    pub fn get(&self, scope: Scope, name: &str) -> Option<f64> {
        match scope {
            Scope::Game => self.game.get(name).copied(),
            Scope::Player(id) => self.players.get(&id)?.get(name).copied(),
            Scope::Saved => self.saved.get(name).copied(),
        }
    }

    /// Ends the game, unless it already ended. Returns true when this call ended it.
    pub fn end(&mut self, won: bool) -> bool {
        if self.outcome.is_some() {
            return false;
        }
        self.outcome = Some(won);
        true
    }
}

/// One data file's fields as scripts read them (`data_*` imports): each field's type, shape and
/// value, the shape's default where the file sets none.
pub type DataValues = BTreeMap<String, (PropertyType, PropertyShape, PropertyValue)>;

/// The project's data files by their path relative to the project folder (with `/`), read once
/// when play starts: scripts see them as they were saved, and play never writes them.
pub type SharedData = Arc<HashMap<String, DataValues>>;

/// A data file's path as scripts give it and the host keeps it: `/` between folders, no leading `./`.
pub fn data_key(path: &str) -> String {
    let path = path.replace('\\', "/");
    path.trim_start_matches("./").to_owned()
}

/// The game's text in its languages (`text_get`) and the language it plays in now, which scripts
/// read and change (`language_get`, `language_set`); shared by every script of a play session.
#[derive(Debug, Default)]
pub struct GameText {
    texts: bayleaf_scene::text::GameTexts,
    language: std::sync::Mutex<String>,
    /// A script changed the language since the engine last asked ([`GameText::take_changed`]).
    changed: std::sync::atomic::AtomicBool,
}

impl GameText {
    /// The texts of every table, in `language` to start with.
    pub fn new(texts: bayleaf_scene::text::GameTexts, language: String) -> Self {
        Self { texts, language: std::sync::Mutex::new(language), changed: std::sync::atomic::AtomicBool::new(false) }
    }

    pub fn texts(&self) -> &bayleaf_scene::text::GameTexts {
        &self.texts
    }

    /// The language the game plays in now.
    pub fn language(&self) -> String {
        self.language.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Plays in `code` from now on, written as the project writes it; false (and no change) when
    /// the project does not offer it.
    pub fn set_language(&self, code: &str) -> bool {
        let Some(offered) = self.texts.offered(code) else { return false };
        let mut language = self.language.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if *language != offered {
            offered.clone_into(&mut language);
            self.changed.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        true
    }

    /// Whether the language changed since the last call.
    pub fn take_changed(&self) -> bool {
        self.changed.swap(false, std::sync::atomic::Ordering::Relaxed)
    }

    /// `key`'s text in the language now (else the default language's, else the key).
    pub fn text(&self, key: &str) -> String {
        self.texts.text(key, &self.language())
    }

    /// Counted text `key`'s form for `count` in the language now, `{count}` filled in
    /// ([`bayleaf_scene::text::GameTexts::text_count`]).
    pub fn text_count(&self, key: &str, count: i64) -> String {
        self.texts.text_count(key, &self.language(), count)
    }
}

/// The game's text, shared by every script of a play session.
pub type SharedText = Arc<GameText>;

/// Longest sound group name a script may give, in bytes; a longer one is a fault.
pub const MAX_GROUP_NAME_BYTES: usize = 128;

/// The volumes of the project's sound groups as the game's settings set them while it plays
/// (`sound_group_volume`, `sound_group_set_volume`); shared by every script of a play session.
#[derive(Debug, Default)]
pub struct SoundVolumes {
    volumes: std::sync::Mutex<Vec<(String, f32)>>,
    /// A script changed a volume since the engine last asked ([`SoundVolumes::take_changed`]).
    changed: std::sync::atomic::AtomicBool,
}

impl SoundVolumes {
    /// The project's groups, by name, with the volumes they start at.
    pub fn new(volumes: Vec<(String, f32)>) -> Self {
        Self { volumes: std::sync::Mutex::new(volumes), changed: std::sync::atomic::AtomicBool::new(false) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<(String, f32)>> {
        self.volumes.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The group's volume, 0 to 1, when the project has a group of that name.
    pub fn volume(&self, group: &str) -> Option<f32> {
        self.lock().iter().find(|(name, _)| name == group).map(|(_, volume)| *volume)
    }

    /// Sets the group's volume (kept between 0 and 1); false when the project has no such group.
    pub fn set(&self, group: &str, volume: f32) -> bool {
        let mut volumes = self.lock();
        let Some((_, now)) = volumes.iter_mut().find(|(name, _)| name == group) else { return false };
        let volume = volume.clamp(0.0, 1.0);
        if *now != volume {
            *now = volume;
            self.changed.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        true
    }

    /// Every group and its volume now.
    pub fn all(&self) -> Vec<(String, f32)> {
        self.lock().clone()
    }

    /// Whether a volume changed since the last call.
    pub fn take_changed(&self) -> bool {
        self.changed.swap(false, std::sync::atomic::Ordering::Relaxed)
    }
}

/// The sound groups' volumes, shared by every script of a play session.
pub type SharedVolumes = Arc<SoundVolumes>;

/// A save slot as scripts list it (`list_slots`): its name, the game's label and when it was saved
/// (RFC 3339, UTC).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SlotInfo {
    pub name: String,
    pub label: String,
    pub saved_at: String,
}

/// The game's save slots as scripts see them, newest first. The engine sets them when play starts
/// and again after each save or delete, so a slot saved in a step is listed from the next.
#[derive(Debug, Default)]
pub struct SaveSlots {
    list: std::sync::Mutex<Vec<SlotInfo>>,
}

impl SaveSlots {
    pub fn set(&self, list: Vec<SlotInfo>) {
        *self.list.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = list;
    }

    pub fn list(&self) -> Vec<SlotInfo> {
        self.list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// The slot at `index`, newest first.
    pub fn get(&self, index: usize) -> Option<SlotInfo> {
        self.list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()
    }

    /// Whether there is a slot of this name, in any letter case (as file names on Windows and
    /// macOS are).
    pub fn has(&self, name: &str) -> bool {
        self.list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(|slot| slot.name.to_lowercase() == name.to_lowercase())
    }
}

/// The game's save slots, shared by every script of a play session.
pub type SharedSlots = Arc<SaveSlots>;

/// Longest pack name the host reads, in bytes (a pack's name is at most 64 characters).
pub const MAX_PACK_NAME_BYTES: usize = 256;

/// A content pack as scripts see it: how far it is loaded, from 0 to 1 (1 once it is).
#[derive(Clone, Debug, PartialEq)]
pub struct PackInfo {
    pub name: String,
    pub progress: f32,
    pub loaded: bool,
}

/// A scene of a content pack installed after the game (added, or a newer version of one it was
/// exported with), as scripts list them (`added_scene`): the scene, relative to the game, and its
/// pack.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AddedScene {
    pub scene: String,
    pub pack: String,
}

/// The game's content packs as scripts see them, as of the step's start, and how far a scene
/// load that waits for its packs is (`None` while none waits). The engine sets them before each
/// step; the scenes of the packs installed after the game, as play starts.
#[derive(Debug, Default)]
pub struct GamePacks {
    now: std::sync::Mutex<(Vec<PackInfo>, Option<f32>)>,
    added: std::sync::Mutex<Vec<AddedScene>>,
}

impl GamePacks {
    pub fn set(&self, packs: Vec<PackInfo>, scene: Option<f32>) {
        *self.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = (packs, scene);
    }

    /// The pack named so (letter case counts).
    pub fn get(&self, name: &str) -> Option<PackInfo> {
        self.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner).0.iter().find(|p| p.name == name).cloned()
    }

    pub fn list(&self) -> Vec<PackInfo> {
        self.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner).0.clone()
    }

    /// How far the scene load waiting for its packs is, from 0 to 1; `None` while none waits.
    pub fn scene(&self) -> Option<f32> {
        self.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner).1
    }

    /// The scenes of the packs installed after the game, in the order the game found them.
    pub fn set_added(&self, scenes: Vec<AddedScene>) {
        *self.added.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = scenes;
    }

    pub fn added(&self) -> Vec<AddedScene> {
        self.added.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// The scene at `index` of those [`GamePacks::added`] lists.
    pub fn added_at(&self, index: usize) -> Option<AddedScene> {
        self.added.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()
    }
}

/// The game's content packs, shared by every script of a play session.
pub type SharedPacks = Arc<GamePacks>;

/// The message every script gets when a content pack has arrived (value 0); `pack_progress`
/// then says which.
pub const PACK_LOADED_MESSAGE: &str = "packLoaded";

/// The message every script gets after a save is loaded (value 0).
pub const LOADED_MESSAGE: &str = "gameLoaded";

/// The message an object's scripts get when the object comes on in the world during play (it, or
/// an object above it, was switched on), before its next update (value 0). Scripts of an object
/// that is off when play starts wait: they run their init and start when it first comes on, then
/// get this.
pub const ACTIVATED_MESSAGE: &str = "activated";

/// The message an object's scripts get when the object goes off in the world during play, at the
/// start of the next step (value 0): the last call they get until it comes on again.
pub const DEACTIVATED_MESSAGE: &str = "deactivated";

/// The state shared by every script of a play session.
pub type SharedState = Arc<std::sync::Mutex<GameState>>;

fn lock(state: &SharedState) -> std::sync::MutexGuard<'_, GameState> {
    state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Physics bodies' velocities, as scripts see them during a step.
pub type Velocities = std::collections::HashMap<StableId, [f32; 3]>;

/// Most requests one script call may make.
const MAX_REQUESTS_PER_CALL: usize = 64;
/// Most messages one script call may send.
const MAX_MESSAGES_PER_CALL: usize = 64;
/// Longest message name, in bytes.
pub const MAX_MESSAGE_NAME: usize = 64;
/// How deep calls of other scripts' functions (`call_function`) may nest: a call made while this
/// many are running faults, and the console names the chain.
pub const MAX_CALL_DEPTH: usize = 16;
/// Most calls of other scripts' functions one call the host makes into a script (an update, a
/// message, a start) may make, nested ones included, so a loop of calls cannot hold up the step.
pub const MAX_CALLS_PER_CALL: u32 = 1024;
/// What `call_function` answers: the function ran and its outputs were written.
pub const CALL_DONE: i32 = 1;
/// The component is none, its object is gone, or its script does not run (or not yet).
pub const CALL_NO_COMPONENT: i32 = 0;
/// The component's script declares no function of that name that others may call.
pub const CALL_NO_FUNCTION: i32 = -1;
/// The script declares the function, but its module takes no calls (built before `bayleaf_call`).
pub const CALL_NOT_CALLABLE: i32 = -2;
/// Calls do not run here: a drawing event changes nothing.
pub const CALL_NOT_HERE: i32 = -3;
/// Most objects one script keeps with `object_ref`.
pub const MAX_OBJECT_REFS: usize = 4096;
/// `send`'s handle for every object.
pub const EVERY_OBJECT: i32 = -1;

/// One value an event brings (`event_send`; a visual script's Trigger Event). An object is kept by
/// its id, so it outlasts the step it was sent in; it reads as none once it is gone.
#[derive(Clone, Debug, PartialEq)]
pub enum EventArg {
    Number(f32),
    Whole(i32),
    Flag(bool),
    Vector([f32; 3]),
    Text(String),
    Object(Option<StableId>),
    /// A visual script's list, copied as it was when the event was triggered (its items are never
    /// lists or maps themselves).
    List(Vec<EventArg>),
    /// A visual script's map, copied as a list is.
    Map(std::collections::BTreeMap<MapKey, EventArg>),
}

/// A key of a visual script's map: one value of the map's key type, in an order of its own, so a
/// walk through the map goes the same way every time (numbers by size, text by its characters,
/// objects by their ids).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MapKey {
    Flag(bool),
    Whole(i32),
    Number(Ordered),
    Vector([Ordered; 3]),
    Text(String),
    Object(StableId),
}

/// A finite number that can be a map key: ordered by size, and 0 and -0 one key.
#[derive(Clone, Copy, Debug)]
pub struct Ordered(f32);

impl Ordered {
    pub fn new(value: f32) -> Self {
        Self(if value == 0.0 { 0.0 } else { value })
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

impl PartialEq for Ordered {
    fn eq(&self, other: &Self) -> bool {
        self.0.total_cmp(&other.0).is_eq()
    }
}

impl Eq for Ordered {}

impl PartialOrd for Ordered {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Ordered {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&other.0)
    }
}

impl MapKey {
    /// The key a value is; `None` for an object that is none, or a list or map.
    pub fn of(value: &EventArg) -> Option<MapKey> {
        Some(match value {
            EventArg::Number(v) => MapKey::Number(Ordered::new(*v)),
            EventArg::Whole(v) => MapKey::Whole(*v),
            EventArg::Flag(v) => MapKey::Flag(*v),
            EventArg::Vector(v) => MapKey::Vector(v.map(Ordered::new)),
            EventArg::Text(t) => MapKey::Text(t.clone()),
            EventArg::Object(id) => MapKey::Object((*id)?),
            EventArg::List(_) | EventArg::Map(_) => return None,
        })
    }

    /// The key as the value it is.
    pub fn arg(&self) -> EventArg {
        match self {
            MapKey::Number(v) => EventArg::Number(v.get()),
            MapKey::Whole(v) => EventArg::Whole(*v),
            MapKey::Flag(v) => EventArg::Flag(*v),
            MapKey::Vector(v) => EventArg::Vector(v.map(Ordered::get)),
            MapKey::Text(t) => EventArg::Text(t.clone()),
            MapKey::Object(id) => EventArg::Object(Some(*id)),
        }
    }
}

/// A list or map a visual script keeps, by name, for the whole of play.
#[derive(Clone, Debug, PartialEq)]
enum Stored {
    List(Vec<EventArg>),
    /// In key order, so For Each in Map goes the same way every time.
    Map(std::collections::BTreeMap<MapKey, EventArg>),
}

/// Most items one list or map holds, and most lists and maps one script keeps.
pub const MAX_COLLECTION_ITEMS: usize = 65_536;
pub const MAX_STORED_COLLECTIONS: usize = 64;

/// Most values one event brings, and the longest text among them, in bytes.
pub const MAX_EVENT_ARGS: usize = 16;
pub const MAX_EVENT_TEXT: usize = 4096;

/// A message one script sent, delivered after the step to the scripts of `to` (`None`: every
/// object) that export `bayleaf_message`.
#[derive(Clone, Debug, PartialEq)]
struct Message {
    to: Option<StableId>,
    name: String,
    value: f32,
    /// What an event brings; empty for a plain message.
    args: Arc<[EventArg]>,
    /// Only this script of the object (its place in the object's scripts), when the event was
    /// triggered on one component.
    script: Option<usize>,
    /// The component an event happened on, when this is a subscriber's copy of it.
    from: Option<(StableId, usize)>,
    /// It reaches the object's scripts also while the object is off in the world: the
    /// [`DEACTIVATED_MESSAGE`] it gets as it goes off.
    to_off: bool,
}

/// A script's subscription to an event of another component: when `event` happens on `publisher`
/// (an object and the place of its script), `subscriber` hears it as `<publisher's script>/<event>`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Subscription {
    publisher: (StableId, usize),
    event: String,
    subscriber: (StableId, usize),
}

/// Most subscriptions one game keeps.
pub const MAX_SUBSCRIPTIONS: usize = 65_536;

/// What scripts see of one object that comes from its own name and components alone: read from
/// the scene when the object comes or changes, and otherwise kept.
#[derive(Clone)]
struct Seen {
    /// Where the scene keeps the object, to write its transform back without a lookup.
    key: Option<bayleaf_scene::ObjectKey>,
    name: Arc<str>,
    /// Whether it is a placed copy of a prefab (it has a [`Prefab`](bayleaf_scene::components::Prefab) link).
    prefab_copy: bool,
    /// What it is for searches (`kind_key`s of its components, tags and scripts).
    kinds: Arc<[String]>,
    /// Its scripts' names, as search keys.
    script_names: Arc<[String]>,
    /// What rays and areas can meet on it, while it is on in the world.
    shape: Option<ShapeSpec>,
    layer: u8,
    /// Whether it is switched on itself (its Active component).
    active: bool,
    /// Whether it has Player Control.
    control: bool,
}

impl Seen {
    fn read(scene: &Scene, id: StableId, files: &ShapeFiles) -> Self {
        Self {
            key: scene.key(id),
            name: Arc::from(scene.name(id).unwrap_or_default()),
            prefab_copy: scene.get::<bayleaf_scene::components::Prefab>(id).is_some(),
            kinds: object_kinds(scene, id).into(),
            script_names: scene
                .get::<bayleaf_scene::components::Scripts>(id)
                .map(|s| s.0.iter().map(|script| kind_key(&script.display_name())).collect())
                .unwrap_or_default(),
            shape: shape_spec(scene, id, files),
            layer: bayleaf_scene::components::Layer::of(scene, id),
            active: scene.is_active_self(id),
            control: scene.get::<bayleaf_scene::components::PlayerControl>(id).is_some(),
        }
    }
}

/// What scripts see of the scene that changes only with its structure (`Scene::structure`): each
/// object's id, name, parent, what it is for searches, its scripts' names, whether it is a player
/// and what rays can hit on it, by its place in hierarchy order. Kept from step to step while the
/// structure stays, and brought up to date by the objects that changed when it does not
/// ([`Layout::current`]).
#[derive(Clone)]
struct Layout {
    structure: u64,
    /// Where the scene's log of changed objects stood when this was made or last brought up to
    /// date, and the scene's order then.
    mark: bayleaf_scene::ChangeMark,
    order: u64,
    ids: Vec<StableId>,
    /// What each object's own components say.
    objects: Vec<Seen>,
    /// Each object's parent's place; parents come before their children.
    parents: Vec<Option<usize>>,
    /// Each object's children's places, in hierarchy order.
    children: Vec<Vec<usize>>,
    /// Each object's place, by id.
    index: bayleaf_core::hash::IdMap<StableId, usize>,
    /// The first object of each name, in hierarchy order.
    by_name: bayleaf_core::hash::IdMap<Arc<str>, usize>,
    /// Every object of each name more than one object has, in hierarchy order.
    shared_names: bayleaf_core::hash::IdMap<Arc<str>, Vec<usize>>,
    players: Vec<StableId>,
    /// Whether each object is on in the world: it and every object above it switched on. Only
    /// objects on in the world run their scripts and meet rays and areas.
    on: Vec<bool>,
}

/// What changed in a layout brought up to date ([`Layout::current`]).
enum Refreshed {
    /// The same objects in the same places: these places were read again, or went on or off.
    Places(Vec<usize>),
    /// Objects came, went or moved in the hierarchy: each place's object's place before, if it was
    /// there, and the places read again (objects that came or changed).
    Order(Vec<Option<usize>>, Vec<usize>),
}

impl Layout {
    /// The layout `kept` holds while the scene's structure is the same; else one brought up to date
    /// from it by the objects that changed since, when the scene still says which; else a new one
    /// (kept too). Each gives what [`Layout::of`] would. With it, what changed, when it was brought
    /// up to date rather than made anew or kept.
    fn current(scene: &Scene, kept: &mut Option<Arc<Layout>>, files: &ShapeFiles) -> (Arc<Layout>, Option<Refreshed>) {
        match kept {
            Some(layout) if layout.structure == scene.structure() && layout.ids.len() == scene.object_count() => (Arc::clone(layout), None),
            Some(layout) if scene.changed_since(layout.mark).is_some() => {
                let changed = scene.changed_since(layout.mark).unwrap_or_default();
                let refreshed = if layout.order == scene.order() && layout.ids.len() == scene.object_count() {
                    // Changed in place: the kept one is copied only if something else still holds it.
                    let places = Arc::make_mut(layout).refresh(scene, changed, files);
                    Refreshed::Places(places)
                } else {
                    let (fresh, from, read) = layout.reordered(scene, changed, files);
                    *layout = Arc::new(fresh);
                    Refreshed::Order(from, read)
                };
                (Arc::clone(layout), Some(refreshed))
            }
            _ => {
                let ids = scene.ids_in_order();
                let layout = Arc::new(Layout::of(scene, ids, files));
                *kept = Some(Arc::clone(&layout));
                (layout, None)
            }
        }
    }

    fn of(scene: &Scene, ids: Vec<StableId>, files: &ShapeFiles) -> Self {
        let objects = ids.iter().map(|id| Seen::read(scene, *id, files)).collect();
        Self::assemble(scene, ids, objects)
    }

    /// The layout of the objects `ids`, in hierarchy order, with what their own components say.
    fn assemble(scene: &Scene, ids: Vec<StableId>, objects: Vec<Seen>) -> Self {
        let index: bayleaf_core::hash::IdMap<StableId, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        let parents: Vec<Option<usize>> = ids.iter().map(|id| scene.parent(*id).and_then(|p| index.get(&p).copied())).collect();
        // Objects come in hierarchy order, so each parent's children come in theirs.
        let mut children = vec![Vec::new(); ids.len()];
        for (child, parent) in parents.iter().enumerate() {
            if let Some(list) = parent.and_then(|p| children.get_mut(p)) {
                list.push(child);
            }
        }
        let mut layout = Self {
            structure: scene.structure(),
            mark: scene.change_mark(),
            order: scene.order(),
            index,
            parents,
            children,
            by_name: Default::default(),
            shared_names: Default::default(),
            players: Vec::new(),
            on: Vec::new(),
            ids,
            objects,
        };
        layout.find_names();
        layout.find_on();
        layout.find_players();
        layout
    }

    /// The first object of each name, and every object of names more than one has.
    fn find_names(&mut self) {
        let mut by_name = bayleaf_core::hash::IdMap::with_capacity_and_hasher(self.objects.len(), Default::default());
        let mut shared_names: bayleaf_core::hash::IdMap<Arc<str>, Vec<usize>> = Default::default();
        for (i, object) in self.objects.iter().enumerate() {
            match by_name.entry(Arc::clone(&object.name)) {
                std::collections::hash_map::Entry::Vacant(free) => {
                    free.insert(i);
                }
                std::collections::hash_map::Entry::Occupied(first) => {
                    shared_names.entry(Arc::clone(&object.name)).or_insert_with(|| vec![*first.get()]).push(i);
                }
            }
        }
        (self.by_name, self.shared_names) = (by_name, shared_names);
    }

    /// Which objects are on in the world. Parents come before their children, so each parent's
    /// answer is there first.
    fn find_on(&mut self) {
        let mut on: Vec<bool> = Vec::with_capacity(self.objects.len());
        for (i, object) in self.objects.iter().enumerate() {
            let above = self.parents.get(i).copied().flatten().and_then(|p| on.get(p).copied()).unwrap_or(true);
            on.push(object.active && above);
        }
        self.on = on;
    }

    /// The players: objects on in the world with Player Control, in hierarchy order.
    fn find_players(&mut self) {
        self.players = self.objects.iter().zip(&self.on).zip(&self.ids).filter(|((object, on), _)| **on && object.control).map(|(_, id)| *id).collect();
    }

    /// Reads again the objects `changed` (the scene has the same objects in the same places as when
    /// this was made). Gives the places read again, and those that went on or off with them.
    fn refresh(&mut self, scene: &Scene, changed: &[StableId], files: &ShapeFiles) -> Vec<usize> {
        let mut places: Vec<usize> = changed.iter().filter_map(|id| self.index.get(id).copied()).collect();
        places.sort_unstable();
        places.dedup();
        let (mut names, mut switched, mut controls) = (false, false, false);
        for &place in &places {
            let Some(id) = self.ids.get(place).copied() else { continue };
            let own = Seen::read(scene, id, files);
            let Some(slot) = self.objects.get_mut(place) else { continue };
            names |= slot.name != own.name;
            switched |= slot.active != own.active;
            controls |= slot.control != own.control;
            *slot = own;
        }
        if names {
            self.find_names();
        }
        if switched {
            let before = std::mem::take(&mut self.on);
            self.find_on();
            places.extend(before.iter().zip(&self.on).enumerate().filter(|(_, (was, now))| was != now).map(|(place, _)| place));
            places.sort_unstable();
            places.dedup();
        }
        if switched || controls {
            self.find_players();
        }
        self.structure = scene.structure();
        self.mark = scene.change_mark();
        places
    }

    /// The layout of the scene after objects came, went or moved in the hierarchy: what this one
    /// has of each object still there and not in `changed` is kept, the others are read. With it,
    /// each place's object's place in this one, if it was there, and the places read.
    fn reordered(&self, scene: &Scene, changed: &[StableId], files: &ShapeFiles) -> (Self, Vec<Option<usize>>, Vec<usize>) {
        let changed: HashSet<StableId> = changed.iter().copied().collect();
        let ids = scene.ids_in_order();
        let from: Vec<Option<usize>> = ids.iter().map(|id| self.index.get(id).copied()).collect();
        let mut read = Vec::new();
        let objects = ids
            .iter()
            .zip(&from)
            .enumerate()
            .map(|(place, (id, before))| match before.and_then(|b| self.objects.get(b)) {
                Some(own) if !changed.contains(id) => own.clone(),
                _ => {
                    read.push(place);
                    Seen::read(scene, *id, files)
                }
            })
            .collect();
        (Self::assemble(scene, ids, objects), from, read)
    }

    fn name(&self, index: usize) -> Option<&Arc<str>> {
        self.objects.get(index).map(|o| &o.name)
    }
}

/// The objects scripts can see during one step: their transforms as the step began, by their place
/// in [`Layout`]. A handle is an object's place plus one; 0 means none. The host keeps one from step
/// to step and changes only what moved.
#[derive(Clone, Default)]
struct WorldView {
    /// Each object's transform as scripts read it (`transform_get`).
    transforms: Vec<[f32; 9]>,
    /// Each object's position in double precision.
    positions: Vec<[f64; 3]>,
    /// Each object's world matrix, made from the transforms the first time a ray or an area needs
    /// them, and the tree of boxes around the colliders; then kept up to date.
    spatial: std::sync::OnceLock<spatial::Spatial>,
    /// The places whose transforms or shapes changed since `spatial` was last brought up to date.
    stale: Vec<usize>,
    /// The fields of each object's readable components (`visual::COMPONENTS`), by the same index;
    /// empty unless a loaded script reads or sets component fields.
    fields: Vec<Vec<(&'static str, serde_json::Value)>>,
    /// The scripts on each object with their properties as the step began, by object; empty unless a
    /// loaded script reads or sets component fields.
    scripts: HashMap<StableId, Vec<ScriptValues>>,
    /// What changes only with the scene's structure.
    layout: Option<Arc<Layout>>,
    /// The project's layer names, by number (empty for a layer without one).
    layer_names: Arc<[String]>,
    /// The scene's lighting as the step began, by the names in [`LIGHTING_FIELDS`].
    lighting: Arc<serde_json::Value>,
    /// The gravity physics uses, in world units per second squared; zeros when no physics world runs.
    gravity: [f32; 3],
    /// The script each loaded script derives from, by their search keys.
    bases: Arc<HashMap<String, String>>,
}

impl WorldView {
    /// `scripts` is `Some` when scripts read or set component fields: then their values come along.
    /// `kept` is the layout of an earlier step, used again while the scene's structure is the same,
    /// and replaced when it is not.
    fn of(scene: &Scene, scripts: Option<HashMap<StableId, Vec<ScriptValues>>>, kept: &mut Option<Arc<Layout>>, files: &ShapeFiles) -> Self {
        let (layout, _) = Layout::current(scene, kept, files);
        let mut view = Self {
            transforms: vec![[0.0; 9]; layout.ids.len()],
            positions: vec![[0.0; 3]; layout.ids.len()],
            // Each object's are read with its transform, below.
            fields: if scripts.is_some() { vec![Vec::new(); layout.ids.len()] } else { Vec::new() },
            scripts: scripts.unwrap_or_default(),
            layout: Some(layout),
            ..Self::default()
        };
        for index in 0..view.transforms.len() {
            view.read(scene, index);
        }
        view
    }

    /// Reads the transform of the object at `index` from the scene again, with its fields when the
    /// view keeps them.
    fn read(&mut self, scene: &Scene, index: usize) {
        let Some(id) = self.layout().and_then(|l| l.ids.get(index)).copied() else { return };
        let t = scene.get::<Transform>(id).cloned().unwrap_or_default();
        self.set(index, abi_transform(&t), t.position);
        self.read_fields(scene, index);
    }

    /// Reads the fields of the object at `index` from the scene again, when the view keeps them:
    /// its transform's are among them.
    fn read_fields(&mut self, scene: &Scene, index: usize) {
        let Some(id) = self.layout().and_then(|l| l.ids.get(index)).copied() else { return };
        if let Some(fields) = self.fields.get_mut(index) {
            *fields = object_fields(scene, id);
        }
    }

    /// Whether it keeps every object's component fields (scripts read them).
    fn has_fields(&self) -> bool {
        self.layout().is_some_and(|l| self.fields.len() == l.ids.len())
    }

    /// Gives the object at `index` this transform.
    fn set(&mut self, index: usize, values: [f32; 9], position: [f64; 3]) {
        if let (Some(v), Some(p)) = (self.transforms.get_mut(index), self.positions.get_mut(index)) {
            (*v, *p) = (values, position);
            self.touched(index);
        }
    }

    /// Notes that the world matrix or the shape of the object at `index` may have changed.
    fn touched(&mut self, index: usize) {
        if self.spatial.get().is_some() {
            self.stale.push(index);
        }
    }

    /// Brings the world matrices and the colliders' boxes up to date with what changed, or lets
    /// them go to be made again when a ray or an area next needs them.
    fn settle(&mut self) {
        let (Some(layout), Some(spatial)) = (self.layout.clone(), self.spatial.get_mut()) else {
            self.stale.clear();
            return;
        };
        if !spatial.settle(&layout, &self.transforms, &self.positions, &mut self.stale) {
            self.spatial.take();
        }
        self.stale.clear();
    }

    /// The objects came, went or moved in the hierarchy: `from` gives each place's object's place
    /// before, if it was there. What was kept of each goes to its new place; the others are empty,
    /// to be read.
    fn reorder(&mut self, layout: Arc<Layout>, from: &[Option<usize>]) {
        self.settle();
        self.transforms = from.iter().map(|b| b.and_then(|b| self.transforms.get(b)).copied().unwrap_or_default()).collect();
        self.positions = from.iter().map(|b| b.and_then(|b| self.positions.get(b)).copied().unwrap_or_default()).collect();
        if !self.fields.is_empty() {
            let mut old = std::mem::take(&mut self.fields);
            self.fields = from.iter().map(|b| b.and_then(|b| old.get_mut(b)).map(std::mem::take).unwrap_or_default()).collect();
        }
        if let Some(spatial) = self.spatial.get_mut() {
            spatial.reorder(from);
        }
        self.layout = Some(layout);
    }

    /// The world matrices and the colliders' tree.
    fn spatial(&self) -> &spatial::Spatial {
        self.spatial.get_or_init(|| match self.layout() {
            Some(layout) => spatial::Spatial::of(layout, &self.transforms, &self.positions),
            None => spatial::Spatial::default(),
        })
    }

    fn layout(&self) -> Option<&Layout> {
        self.layout.as_deref()
    }

    /// The players, in hierarchy order.
    fn players(&self) -> &[StableId] {
        self.layout().map_or(&[], |l| l.players.as_slice())
    }

    /// The handle of the first object named `name`, in hierarchy order; 0 for none.
    fn find(&self, name: &str) -> i32 {
        self.layout().and_then(|l| l.by_name.get(name)).map_or(0, |i| *i as i32 + 1)
    }

    /// The handle of the object named `name` nearest `owner`, as an object property names one: the
    /// first among `owner` and its descendants, else among the copy of a prefab `owner` is part of
    /// (the nearest copy first, for a copy inside another), else the first in the whole scene; 0 for
    /// none. So each copy of a prefab points at its own objects.
    fn find_near(&self, owner: StableId, name: &str) -> i32 {
        let Some(layout) = self.layout() else { return 0 };
        let Some(first) = layout.by_name.get(name).copied() else { return 0 };
        let (Some(all), Some(&at)) = (layout.shared_names.get(name), layout.index.get(&owner)) else { return first as i32 + 1 };
        let within = |mut place: usize, root: usize| loop {
            if place == root {
                break true;
            }
            match layout.parents.get(place).copied().flatten() {
                Some(parent) => place = parent,
                None => break false,
            }
        };
        let scopes = std::iter::successors(Some(at), |place| layout.parents.get(*place).copied().flatten())
            .enumerate()
            .filter(|(depth, place)| *depth == 0 || layout.objects.get(*place).is_some_and(|o| o.prefab_copy))
            .map(|(_, place)| place);
        for scope in scopes {
            if let Some(found) = all.iter().copied().find(|place| within(*place, scope)) {
                return found as i32 + 1;
            }
        }
        first as i32 + 1
    }

    /// The nearest collider a ray hits within `max`, other than `skip`: its index and the distance.
    /// Rays meet colliders only (a character's capsule, a collider's shape, a Tile Map's solid
    /// tiles), not a mesh or sprite without one, as physics does.
    fn raycast(&self, origin: DVec3, direction: DVec3, max: f64, skip: StableId) -> Option<(usize, f64)> {
        self.hits(origin, direction, 0.0, max, skip, u32::MAX).first().map(|(index, t, _)| (*index, *t))
    }

    /// The nearest collider a ball of `radius` hits when it moves from `origin` along `direction`
    /// (unit length) up to `max`, other than `skip`: its index, the distance the ball's centre went
    /// and where it touched. A ball that starts touching a shape hits it at 0. 2D shapes, endless
    /// along Z, meet it as a circle. A ball of radius 0 is a ray.
    fn sweep(&self, origin: DVec3, direction: DVec3, radius: f64, max: f64, skip: StableId) -> Option<(usize, f64, DVec3)> {
        self.hits(origin, direction, radius.max(0.0), max, skip, u32::MAX).first().copied()
    }

    /// The collider (a character's capsule, a collider's shape, a Tile Map's solid tiles) of the
    /// object at `index`, if it has one, is on in the world, is not `skip` and is on one of the
    /// layers `layers` has bits for: in a pose that only moves and turns, its index, the pose's
    /// inverse, the pose and the shape.
    fn collider(&self, index: usize, skip: StableId, layers: u32) -> Option<(usize, DMat4, DMat4, RayShape)> {
        let layout = self.layout()?;
        // What is off in the world has no shape for rays and areas to meet.
        if !layout.on.get(index).copied().unwrap_or(false) {
            return None;
        }
        let object = layout.objects.get(index)?;
        let spec = object.shape.as_ref()?;
        let on = 1u32.checked_shl(u32::from(object.layer)).unwrap_or(0);
        if layout.ids.get(index) == Some(&skip) || on & layers == 0 {
            return None;
        }
        let (pose, shape) = spec.placed(*self.spatial().worlds().get(index)?);
        (pose.determinant().abs() >= 1e-12).then(|| (index, pose.inverse(), pose, shape))
    }

    /// The colliders (not triggers) that `area` touches or holds,
    /// other than `skip`'s, on the layers `layers` has bits for: their indices, in hierarchy order.
    fn overlap(&self, area: &Area, skip: StableId, layers: u32) -> Vec<usize> {
        // Areas meet shapes within a little of them (`Area::meets`).
        let (lo, hi) = area.bounds();
        let Some(layout) = self.layout() else { return Vec::new() };
        let mut near = self.spatial().within(layout, lo - DVec3::splat(1e-3), hi + DVec3::splat(1e-3));
        near.sort_unstable();
        near.into_iter()
            .filter_map(|index| self.collider(index, skip, layers))
            .filter(|(_, inverse, _, shape)| {
                let area = area.moved(*inverse);
                match shape {
                    RayShape::Pieces(pieces) => pieces.iter().any(|piece| area.meets(piece)),
                    shape => area.meets(shape),
                }
            })
            .map(|(index, ..)| index)
            .collect()
    }

    /// Every collider (not a trigger) a ray, or a ball of `radius`
    /// along it, meets within `max`, other than `skip`'s: its index, the distance and where it
    /// first touched, nearest first. Only colliders on the layers `layers` has bits for count.
    fn hits(&self, origin: DVec3, direction: DVec3, radius: f64, max: f64, skip: StableId, layers: u32) -> Vec<(usize, f64, DVec3)> {
        let Some(layout) = self.layout() else { return Vec::new() };
        let mut hits: Vec<(usize, f64, DVec3)> = self
            .spatial()
            .along(layout, origin, direction, radius, max)
            .into_iter()
            .filter_map(|index| self.collider(index, skip, layers))
            .filter_map(|(index, inverse, pose, shape)| {
                let (o, d) = (inverse.transform_point3(origin), inverse.transform_vector3(direction));
                let t = if radius > 0.0 { shape.swept_hit(o, d, radius) } else { shape.hit(o, d) }.filter(|t| *t <= max)?;
                let point = if radius > 0.0 { pose.transform_point3(shape.closest(o + d * t)) } else { origin + direction * t };
                Some((index, t, point))
            })
            .collect();
        hits.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        hits
    }

    /// Whether the object at `index` is switched on itself (`own`), or on in the world: it and every
    /// object above it switched on.
    fn active(&self, index: usize, own: bool) -> bool {
        self.layout().and_then(|l| if own { l.objects.get(index).map(|o| &o.active) } else { l.on.get(index) }).copied().unwrap_or(true)
    }

    /// The layer of the object at `index`.
    fn layer(&self, index: usize) -> u8 {
        self.layout().and_then(|l| l.objects.get(index)).map_or(0, |o| o.layer)
    }

    /// The number of the layer named `name` (letter case aside).
    fn layer_named(&self, name: &str) -> Option<u8> {
        let name = name.trim();
        let found = self.layer_names.iter().position(|n| !n.is_empty() && n.eq_ignore_ascii_case(name))?;
        u8::try_from(found).ok()
    }

    /// The handles of the objects that are `kind` (a component or a script, see `kind_key`), in
    /// hierarchy order.
    fn with_kind(&self, kind: &str) -> impl Iterator<Item = i32> + '_ {
        let key = kind_key(kind);
        self.layout()
            .into_iter()
            .flat_map(|l| l.objects.iter().enumerate())
            .filter(move |(_, object)| !key.is_empty() && object.kinds.contains(&key))
            .map(|(i, _)| i as i32 + 1)
    }

    /// Whether the object `id` is on in the world (as the step began); an object the view does not
    /// hold counts as on.
    fn is_on(&self, id: StableId) -> bool {
        self.layout().and_then(|l| l.on.get(*l.index.get(&id)?).copied()).unwrap_or(true)
    }

    fn handle_of(&self, id: StableId) -> i32 {
        self.layout().and_then(|l| l.index.get(&id)).map_or(0, |i| *i as i32 + 1)
    }

    /// The object a handle names and its index.
    fn object(&self, handle: i32) -> Option<(StableId, usize)> {
        let index = usize::try_from(handle).ok()?.checked_sub(1)?;
        Some((*self.layout()?.ids.get(index)?, index))
    }

    /// Whether the script at `place` (plus one) on the object with `handle` is the script named `name`
    /// or derives from it.
    fn script_is(&self, handle: i32, place: i32, name: &str) -> bool {
        let Some((_, index)) = self.object(handle) else { return false };
        let Some(place) = usize::try_from(place).ok().and_then(|p| p.checked_sub(1)) else { return false };
        let Some(key) = self.layout().and_then(|l| l.objects.get(index)?.script_names.get(place).cloned()) else { return false };
        is_or_derives(&self.bases, &key, &kind_key(name))
    }

    /// How many scripts the object with `handle` has; 0 for none.
    fn script_count(&self, handle: i32) -> i32 {
        self.object(handle).and_then(|(_, index)| self.layout()?.objects.get(index)).map_or(0, |o| i32::try_from(o.script_names.len()).unwrap_or(0))
    }

    /// The place (plus one) of the first script named `name` on the object with `handle`; 0 for none.
    fn script_on(&self, handle: i32, name: &str) -> i32 {
        let key = kind_key(name);
        self.object(handle)
            .and_then(|(_, index)| {
                let names = &self.layout()?.objects.get(index)?.script_names;
                // The script of that name, else the first deriving from it.
                names.iter().position(|k| *k == key).or_else(|| names.iter().position(|k| is_or_derives(&self.bases, k, &key)))
            })
            .map_or(0, |place| i32::try_from(place + 1).unwrap_or(0))
    }

    /// The id and name of the object a handle names.
    fn get(&self, handle: i32) -> Option<(StableId, &Arc<str>)> {
        let index = usize::try_from(handle).ok()?.checked_sub(1)?;
        let layout = self.layout()?;
        Some((*layout.ids.get(index)?, layout.name(index)?))
    }
}

/// One script on an object, as a component other scripts read: its names as search keys (the name
/// the Inspector shows and its file name without the extension) and its properties.
#[derive(Clone, Debug)]
struct ScriptValues {
    keys: [String; 2],
    properties: Properties,
}

/// A script's properties as it runs: each with its declared type and current value.
type Properties = BTreeMap<String, (PropertyType, PropertyValue)>;

/// A property of a script on an object, set by another script after the step.
#[derive(Clone, Debug)]
struct PropertyWrite {
    object: StableId,
    key: String,
    name: String,
    /// The value as three numbers; a property of one number takes the first.
    value: [f32; 3],
}

/// The search keys of a script: its shown name and its file name without the extension.
/// Whether the script kind `key` is `goal` or derives from it, through the bases scripts declare
/// (`bases`, by kind key), at most [`bayleaf_graph::MAX_TYPE_DEPTH`] deep.
fn is_or_derives(bases: &HashMap<String, String>, key: &str, goal: &str) -> bool {
    let mut at = key;
    for _ in 0..bayleaf_graph::MAX_TYPE_DEPTH {
        if at == goal {
            return true;
        }
        match bases.get(at) {
            Some(base) => at = base,
            None => return false,
        }
    }
    false
}

impl ScriptValues {
    /// Whether it is the script `key` names, or derives from it.
    fn answers(&self, bases: &HashMap<String, String>, key: &str) -> bool {
        self.keys.iter().any(|k| is_or_derives(bases, k, key))
    }
}

fn script_keys(name: &str, path: &Path) -> [String; 2] {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    [kind_key(name), kind_key(&stem)]
}

/// The readable components an object has, with their values.
fn object_fields(scene: &Scene, id: StableId) -> Vec<(&'static str, serde_json::Value)> {
    visual::COMPONENTS.iter().filter_map(|c| scene.component(id, c.name).ok().map(|value| (c.name, value))).collect()
}

/// The readable component a name or label means (`pointLight`, `Point Light`).
fn readable_component(text: &str) -> Option<&'static str> {
    let key = kind_key(text);
    visual::COMPONENTS.iter().find(|c| kind_key(c.name) == key || kind_key(c.label) == key).map(|c| c.name)
}

/// A field's value as up to three numbers: a number, true/false as 1 or 0, or the first parts of a
/// vector or colour. `None` for other fields.
fn field_numbers(value: &serde_json::Value) -> Option<[f32; 3]> {
    match value {
        serde_json::Value::Number(n) => Some([n.as_f64()? as f32, 0.0, 0.0]),
        serde_json::Value::Bool(b) => Some([f32::from(u8::from(*b)), 0.0, 0.0]),
        serde_json::Value::Array(parts) if (2..=4).contains(&parts.len()) => {
            let mut out = [0.0; 3];
            for (slot, part) in out.iter_mut().zip(parts) {
                *slot = part.as_f64()? as f32;
            }
            Some(out)
        }
        _ => None,
    }
}

/// The fields of readable components that hold one of a few names: scripts read and set each as
/// its name's place in the list, from 0.
pub const CHOICE_FIELDS: &[(&str, &str, &[&str])] = &[("cameraPicture", "refresh", bayleaf_scene::components::PictureRefresh::NAMES)];

/// The names field `field` of component `component` chooses from, when it is a choice.
pub fn field_choices(component: &str, field: &str) -> Option<&'static [&'static str]> {
    CHOICE_FIELDS.iter().find(|(c, f, _)| *c == component && *f == field).map(|(_, _, names)| *names)
}

/// A component's field as up to three numbers, as [`field_numbers`] reads it; a choice is its
/// name's place.
fn component_field_numbers(component: &str, field: &str, value: &serde_json::Value) -> Option<[f32; 3]> {
    match (field_choices(component, field), value) {
        (Some(names), serde_json::Value::String(name)) => names.iter().position(|n| n == name).map(|place| [place as f32, 0.0, 0.0]),
        _ => field_numbers(value),
    }
}

/// A component's field set to `numbers`, as [`with_field`] sets it; a choice takes the name at the
/// place `numbers[0]` rounds to, and is `None` past the last.
pub fn with_component_field(component: &str, field: &str, value: &serde_json::Value, numbers: [f32; 3]) -> Option<serde_json::Value> {
    match (field_choices(component, field), value) {
        (Some(names), serde_json::Value::String(_)) => {
            let place = numbers[0].round();
            (place >= 0.0).then(|| names.get(place as usize)).flatten().map(|name| serde_json::json!(name))
        }
        _ => with_field(value, numbers),
    }
}

/// A field set to `numbers` the way `field_numbers` reads it, keeping its shape (a colour keeps its
/// alpha, a whole number stays whole). `None` for a field that is not a number, true/false, vector
/// or colour.
pub fn with_field(value: &serde_json::Value, numbers: [f32; 3]) -> Option<serde_json::Value> {
    field_numbers(value)?;
    Some(match value {
        serde_json::Value::Bool(_) => serde_json::json!(numbers[0] != 0.0),
        serde_json::Value::Number(n) if n.is_i64() || n.is_u64() => serde_json::json!(numbers[0].round() as i64),
        serde_json::Value::Array(parts) => {
            serde_json::Value::Array(parts.iter().enumerate().map(|(i, part)| numbers.get(i).map_or_else(|| part.clone(), |n| serde_json::json!(n))).collect())
        }
        _ => serde_json::json!(numbers[0]),
    })
}

/// A search key for a kind of object: lowercase, without spaces, `_` or `-`, so `pointLight`, `Point
/// Light` and `point_light` all match.
pub fn kind_key(text: &str) -> String {
    text.chars().filter(|c| !matches!(c, ' ' | '_' | '-')).flat_map(char::to_lowercase).collect()
}

/// What an object is, for searches: its components' names and labels, its tags and its scripts' names
/// (the name the Inspector shows and the file name without its extension).
fn object_kinds(scene: &Scene, id: StableId) -> Vec<String> {
    let mut kinds: Vec<String> = scene.component_kinds(id).into_iter().flat_map(|(name, label)| [kind_key(name), kind_key(label)]).collect();
    if let Some(tags) = scene.get::<bayleaf_scene::components::Tags>(id) {
        kinds.extend(tags.0.iter().map(|tag| kind_key(tag)));
    }
    if let Some(scripts) = scene.get::<bayleaf_scene::components::Scripts>(id) {
        for script in &scripts.0 {
            let file = script.module.rsplit(['/', '\\']).next().unwrap_or(&script.module);
            let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
            kinds.push(kind_key(stem));
            kinds.push(kind_key(&script.display_name()));
        }
    }
    kinds.sort_unstable();
    kinds.dedup();
    kinds
}

/// State one instance's host functions can see.
struct HostState<L> {
    /// The object this instance belongs to.
    object: StableId,
    /// Instructions each of its calls may run (`ScriptHost::set_fuel_per_call`).
    fuel: u64,
    world: Arc<WorldView>,
    /// Transforms of other objects this call set, applied after it.
    writes: Vec<(StableId, [f32; 9], [f64; 3])>,
    /// This object's position in double precision.
    position: [f64; 3],
    requests: Vec<Request>,
    /// Messages this call sent.
    outbox: Vec<Message>,
    /// Script properties this call set on other objects.
    property_writes: Vec<PropertyWrite>,
    /// Objects this script keeps in Object variables, by `object_ref` number (index + 1). They outlast
    /// the step, unlike handles.
    refs: Vec<StableId>,
    /// The name of the message being delivered, during `bayleaf_message`.
    message: Option<String>,
    /// What the message being delivered brings, when it is an event.
    message_args: Arc<[EventArg]>,
    /// The component the event being delivered happened on, for a subscriber.
    message_from: Option<(StableId, usize)>,
    /// This script's place in its object's scripts.
    index: usize,
    /// Subscriptions this call asked for (true) or cancelled (false): the publisher and the event.
    subscribing: Vec<(bool, (StableId, usize), String)>,
    /// The lists and maps this script keeps, by name.
    collections: HashMap<String, Stored>,
    /// The lists and maps of its properties and variables not used yet, with what they start with.
    seeds: HashMap<String, DeclaredProperty>,
    velocities: Arc<Velocities>,
    grounded: Arc<HashSet<StableId>>,
    /// The Cutscene Players whose cutscene plays, for `cutscene_playing`.
    cutscenes: Arc<HashSet<StableId>>,
    /// Characters' carried velocities, for `character_velocity`.
    carried: Arc<Velocities>,
    /// Agents' statuses and paths, for `nav_status` and `nav_path`.
    navigation: Arc<NavigationView>,
    /// The scene's Splines in world space, for `spline_sample`.
    splines: Arc<SplineView>,
    animation: Arc<AnimationView>,
    behaviour: Arc<BehaviourView>,
    /// Interface elements as they show, for `ui_value` and `ui_text`.
    interface: Arc<InterfaceValues>,
    input_maps: actions::SharedInput,
    state: SharedState,
    /// The project's data files as play read them when it started.
    data: SharedData,
    /// The game's text and the language it plays in, for `text_get` and `language_*`.
    text: SharedText,
    /// The sound groups' volumes, for `sound_group_*`.
    volumes: SharedVolumes,
    /// The save slots, for `list_slots`, `load_slot` and `delete_slot`.
    slots: SharedSlots,
    /// The content packs, for `pack_*`.
    packs: SharedPacks,
    transform: [f32; 9],
    transform_changed: bool,
    properties: Properties,
    time: f64,
    input: Arc<Input>,
    logs: Vec<String>,
    /// The calls that did nothing this script was already told about, once each.
    told: HashSet<String>,
    /// Set by a host function that detected a guest error, so the trap message says why.
    fault: Option<String>,
    /// This object's value of a native script, when the module is one built into the game.
    native: Option<Box<dyn bayleaf_script_sdk::native::NativeObject>>,
    /// Whether this object's script runs (see [`Own::running`]).
    running: bool,
    /// Whether its properties changed since its script last read them.
    properties_changed: bool,
    /// What this store keeps for each object it runs, by slot; the selected object's place holds
    /// nothing while its values are in the fields above. One slot unless the module runs many.
    parked: Vec<Own>,
    /// The slot of the object the host functions work on.
    current: usize,
    /// Where the frame of the last `frame_get` is in the module's memory, and how many objects.
    frame_at: Option<(i32, usize)>,
    /// Each slot's object's handle in the view of this step, for the frame (0: not known).
    slot_handles: Vec<i32>,
    /// The frame of the update of all that is running, and which slots it selected.
    step: StepFrame,
    /// Slots whose properties changed since their script last read them, for the next frame (a slot
    /// may be listed after it was told; its own flag says).
    properties_pending: Vec<usize>,
    /// The runtime's memory and instance limits for this store.
    limits: L,
    /// Set while the step's updates run on several threads: writes to what every script shares (the
    /// game's state, Input Maps) wait in `deferred` until every update ended, so what a script reads
    /// never depends on which thread ran first. It reads its own waiting writes.
    defer: bool,
    deferred: Vec<Deferred>,
    /// What this store's objects drew since the host last swept it (see [`drawing`]).
    draw: drawing::Pad,
    /// What this store records for a watched file (one whose module has trace points); `None`
    /// while it is not watched.
    debug: Option<Box<DebugRecord>>,
    /// The scripts whose functions `call_function` can run now, as the host last listed them
    /// (each runtime's own list, see `host::Callees`).
    callees: Option<Arc<dyn std::any::Any + Send + Sync>>,
    /// Which store this is, so a call into a store already running is refused.
    store_key: usize,
    /// While this store answers a call from another script: the calls running above it, the first
    /// the host's (empty otherwise).
    chain: Vec<CallLink>,
    /// Calls of other scripts' functions this call may still make (see [`MAX_CALLS_PER_CALL`]).
    calls_left: u32,
    /// What the function this store answers gave back (`call_return`).
    call_outputs: Option<Vec<EventArg>>,
    /// What the last `call_function` of this store gave back, as written, for `call_text`.
    call_results: Vec<EventArg>,
    /// Log lines of the scripts this store's calls called, and its own written before them, in order.
    nested_logs: Vec<LogLine>,
}

/// One call running above a nested one: the store it runs in, and how the console names it.
#[derive(Clone, Debug)]
struct CallLink {
    store: usize,
    label: String,
}

/// Bytes of one object's entry in a frame (`frame_get`, `frame_set`): its transform (nine `f32`),
/// a word of flags with its handle, and its position in double precision.
const FRAME_ENTRY: usize = 64;
/// Frame flags: the object runs; its properties changed since last asked; (from the script) its
/// transform changed.
const FRAME_RUNNING: u32 = 1;
const FRAME_PROPERTIES: u32 = 2;
const FRAME_CHANGED: u32 = 4;
/// (From the script) the object being updated, so an error is reported on it.
const FRAME_CURRENT: u32 = 8;
/// The flags take the low bits of their word; the object's handle is the rest.
const FRAME_HANDLE_SHIFT: u32 = 4;

/// What an update of all keeps for its module's slots in one place, so the host does no work per
/// object: the frame as the module gets it, the frame it gave back, and the slots the call selected
/// (only those can have logs, or a transform set through the host).
#[derive(Default)]
struct StepFrame {
    /// An update of all is running.
    active: bool,
    /// 64 bytes per slot, as `frame_get` writes them.
    entries: Vec<u8>,
    /// Where in the module's memory the frame `frame_set` gave back is, and how many entries: read
    /// there when the call ends.
    returned_at: Option<(usize, usize)>,
    touched: Vec<usize>,
    touched_flag: Vec<bool>,
}

impl StepFrame {
    /// Starts an update of all of `slots` slots: an empty frame, nothing selected.
    fn begin(&mut self, slots: usize) {
        self.active = true;
        self.entries.clear();
        self.entries.resize(slots * FRAME_ENTRY, 0);
        self.returned_at = None;
        self.touched.clear();
        self.touched_flag.clear();
        self.touched_flag.resize(slots, false);
    }

    /// The transform and position in the entry of `slot`, and its word of flags.
    fn entry(bytes: &[u8], slot: usize) -> Option<([f32; 9], [f64; 3], u32)> {
        let entry = bytes.as_chunks::<FRAME_ENTRY>().0.get(slot)?;
        let word = |at: usize| [entry[at], entry[at + 1], entry[at + 2], entry[at + 3]];
        let transform = std::array::from_fn(|i| f32::from_le_bytes(word(i * 4)));
        let position = std::array::from_fn(|i| f64::from_le_bytes(std::array::from_fn(|b| entry[40 + i * 8 + b])));
        Some((transform, position, u32::from_le_bytes(word(36))))
    }

    /// Writes the entry of `slot`.
    fn set_entry(&mut self, slot: usize, transform: &[f32; 9], position: &[f64; 3], flags: u32) {
        let Some(entry) = self.entries.as_chunks_mut::<FRAME_ENTRY>().0.get_mut(slot) else { return };
        for (i, v) in transform.iter().enumerate() {
            entry[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        entry[36..40].copy_from_slice(&flags.to_le_bytes());
        for (i, v) in position.iter().enumerate() {
            entry[40 + i * 8..48 + i * 8].copy_from_slice(&v.to_le_bytes());
        }
    }
}

/// One slot's transform and flags, borrowed from where they are (see [`HostState::slot_view`]).
struct SlotView<'a> {
    transform: &'a mut [f32; 9],
    position: &'a mut [f64; 3],
    changed: &'a mut bool,
    running: &'a mut bool,
    properties_changed: &'a mut bool,
    logs: &'a mut Vec<String>,
}

/// What a store keeps for each object it runs, while another object of the same module is the one
/// the host functions work on (a module that runs many objects; see [`HostState::select`]).
struct Own {
    object: StableId,
    index: usize,
    position: [f64; 3],
    transform: [f32; 9],
    transform_changed: bool,
    properties: Properties,
    refs: Vec<StableId>,
    collections: HashMap<String, Stored>,
    seeds: HashMap<String, DeclaredProperty>,
    logs: Vec<String>,
    subscribing: Vec<(bool, (StableId, usize), String)>,
    /// Whether this object's script runs (it stops after an error, or when its object goes).
    running: bool,
    /// Whether its properties changed since its script last read them (another script set one).
    properties_changed: bool,
}

impl Default for Own {
    fn default() -> Self {
        Self {
            object: StableId::from_u128(0),
            index: 0,
            position: [0.0; 3],
            transform: [0.0; 9],
            transform_changed: false,
            properties: Properties::new(),
            refs: Vec::new(),
            collections: HashMap::new(),
            seeds: HashMap::new(),
            logs: Vec::new(),
            subscribing: Vec::new(),
            running: true,
            properties_changed: false,
        }
    }
}

impl<L> HostState<L> {
    /// Swaps every per-object field with `own`.
    fn swap_own(&mut self, own: &mut Own) {
        std::mem::swap(&mut self.object, &mut own.object);
        std::mem::swap(&mut self.index, &mut own.index);
        std::mem::swap(&mut self.position, &mut own.position);
        std::mem::swap(&mut self.transform, &mut own.transform);
        std::mem::swap(&mut self.transform_changed, &mut own.transform_changed);
        std::mem::swap(&mut self.properties, &mut own.properties);
        std::mem::swap(&mut self.refs, &mut own.refs);
        std::mem::swap(&mut self.collections, &mut own.collections);
        std::mem::swap(&mut self.seeds, &mut own.seeds);
        std::mem::swap(&mut self.logs, &mut own.logs);
        std::mem::swap(&mut self.subscribing, &mut own.subscribing);
        std::mem::swap(&mut self.running, &mut own.running);
        std::mem::swap(&mut self.properties_changed, &mut own.properties_changed);
    }

    /// Makes `slot` the object the host functions work on: what this store keeps for the one
    /// selected so far goes aside, and that object's comes in. False when there is no such slot.
    fn select(&mut self, slot: usize) -> bool {
        if slot != self.current {
            if slot >= self.parked.len() {
                return false;
            }
            self.swap_in(slot);
        }
        self.touch();
        true
    }

    fn swap_in(&mut self, slot: usize) {
        // The selected object's own values are in the fields; its parked place holds nothing.
        let mut here = std::mem::take(&mut self.parked[self.current]);
        self.swap_own(&mut here);
        self.parked[self.current] = here;
        let mut there = std::mem::take(&mut self.parked[slot]);
        self.swap_own(&mut there);
        self.parked[slot] = there;
        self.current = slot;
    }

    /// During an update of all, the first time the call has the selected object: its transform is
    /// the frame's, and it is listed among the slots the call selected.
    fn touch(&mut self) {
        if !self.step.active {
            return;
        }
        let slot = self.current;
        match self.step.touched_flag.get_mut(slot) {
            Some(flag) if !*flag => *flag = true,
            _ => return,
        }
        self.step.touched.push(slot);
        if let Some((transform, position, flags)) = StepFrame::entry(&self.step.entries, slot)
            && flags & FRAME_RUNNING != 0
        {
            self.transform = transform;
            self.position = position;
            self.transform_changed = false;
        }
    }

    /// Sets the frame's flag for each slot whose properties changed and whose script was not told
    /// yet; the list keeps only those.
    fn flag_changed_properties(&mut self) {
        let mut pending = std::mem::take(&mut self.properties_pending);
        pending.sort_unstable();
        pending.dedup();
        pending.retain(|slot| self.slot_view(*slot).is_some_and(|view| *view.properties_changed));
        for slot in &pending {
            if let Some(entry) = self.step.entries.as_chunks_mut::<FRAME_ENTRY>().0.get_mut(*slot) {
                entry[36] |= FRAME_PROPERTIES as u8;
            }
        }
        self.properties_pending = pending;
    }

    /// The selected object's properties changed: its script is told at its next frame or select.
    fn mark_properties_changed(&mut self) {
        self.properties_changed = true;
        self.properties_pending.push(self.current);
    }

    /// One slot's transform, position and flags, wherever they are now (in the fields for the
    /// selected object, else parked).
    fn slot_view(&mut self, slot: usize) -> Option<SlotView<'_>> {
        if slot == self.current {
            return Some(SlotView {
                transform: &mut self.transform,
                position: &mut self.position,
                changed: &mut self.transform_changed,
                running: &mut self.running,
                properties_changed: &mut self.properties_changed,
                logs: &mut self.logs,
            });
        }
        let own = self.parked.get_mut(slot)?;
        Some(SlotView {
            transform: &mut own.transform,
            position: &mut own.position,
            changed: &mut own.transform_changed,
            running: &mut own.running,
            properties_changed: &mut own.properties_changed,
            logs: &mut own.logs,
        })
    }

    /// Adds an object for this store to run, with what it keeps; its slot.
    fn add_slot(&mut self, own: Own) -> usize {
        self.parked.push(own);
        self.parked.len() - 1
    }
}

impl<L> HostState<L> {
    fn new(object: StableId, transform: [f32; 9], properties: Properties, time: f64, input: &Arc<Input>, limits: L) -> Self {
        Self {
            object,
            fuel: FUEL_PER_CALL,
            world: Arc::new(WorldView::default()),
            writes: Vec::new(),
            position: [transform[0], transform[1], transform[2]].map(f64::from),
            requests: Vec::new(),
            outbox: Vec::new(),
            property_writes: Vec::new(),
            refs: Vec::new(),
            message: None,
            message_args: Arc::from([]),
            message_from: None,
            index: 0,
            subscribing: Vec::new(),
            collections: HashMap::new(),
            seeds: HashMap::new(),
            velocities: Arc::new(Velocities::new()),
            grounded: Arc::new(HashSet::new()),
            cutscenes: Arc::new(HashSet::new()),
            carried: Arc::new(Velocities::new()),
            navigation: Arc::default(),
            splines: Arc::default(),
            animation: Arc::new(AnimationView::default()),
            behaviour: Arc::new(BehaviourView::default()),
            interface: Arc::new(InterfaceValues::new()),
            input_maps: actions::SharedInput::default(),
            state: SharedState::default(),
            data: SharedData::default(),
            text: crate::SharedText::default(),
            volumes: crate::SharedVolumes::default(),
            slots: crate::SharedSlots::default(),
            packs: crate::SharedPacks::default(),
            transform,
            transform_changed: false,
            properties,
            time,
            input: Arc::clone(input),
            logs: Vec::new(),
            told: HashSet::new(),
            fault: None,
            native: None,
            limits,
            running: true,
            properties_changed: false,
            parked: vec![Own::default()],
            current: 0,
            frame_at: None,
            slot_handles: Vec::new(),
            step: StepFrame::default(),
            properties_pending: Vec::new(),
            defer: false,
            deferred: Vec::new(),
            draw: drawing::Pad::default(),
            debug: None,
            callees: None,
            store_key: 0,
            chain: Vec::new(),
            calls_left: MAX_CALLS_PER_CALL,
            call_outputs: None,
            call_results: Vec::new(),
            nested_logs: Vec::new(),
        }
    }

    /// A value of the game's state as this call sees it: what it set itself while its writes wait
    /// (see [`HostState::defer`]), else the shared state.
    fn state_value(&self, scope: Scope, name: &str) -> Option<f64> {
        let own = self.deferred.iter().rev().find_map(|d| match d {
            Deferred::State(s, n, v) if *s == scope && n == name => Some(*v),
            _ => None,
        });
        own.or_else(|| lock(&self.state).get(scope, name))
    }

    /// Sets a value of the game's state, or keeps the write for the step's end while writes wait.
    fn set_state_value(&mut self, scope: Scope, name: &str, value: f64) -> bool {
        if !self.defer {
            return lock(&self.state).set(scope, name, value);
        }
        // Refused as the shared state would refuse it now; a full state is known only at the end.
        if !valid_value(name, value) {
            return false;
        }
        self.deferred.push(Deferred::State(scope, name.to_owned(), value));
        true
    }

    /// Ends the game, or keeps the ending for the step's end while writes wait. True when this call
    /// ended it (while writes wait: when it had not ended as the step began and this call had not
    /// already asked).
    fn end_game(&mut self, won: bool) -> bool {
        if !self.defer {
            return lock(&self.state).end(won);
        }
        let asked = self.deferred.iter().any(|d| matches!(d, Deferred::End(_)));
        if asked || lock(&self.state).outcome.is_some() {
            return false;
        }
        self.deferred.push(Deferred::End(won));
        true
    }

    /// Makes `map` the active Input Map of `object` (the project's for `None`), or keeps the switch
    /// for the step's end while writes wait. False when there is no such map.
    /// Asks rebinding of the Input Map the script's object reads (its own, else the project's): at
    /// once, or after the step's updates when they run on several threads. False when it cannot be
    /// done.
    fn rebind(&mut self, ask: actions::RebindAsk) -> bool {
        let mut maps = actions::lock(&self.input_maps);
        let owner = maps.owner(self.object);
        let Some(state) = maps.get_mut(owner) else { return false };
        if !self.defer {
            return state.rebind(&ask);
        }
        let would = state.clone().rebind(&ask);
        drop(maps);
        if would {
            self.deferred.push(Deferred::Rebind(owner, ask));
        }
        would
    }

    fn switch_input_map(&mut self, object: Option<StableId>, map: &str) -> bool {
        let mut maps = actions::lock(&self.input_maps);
        if !self.defer {
            return maps.get_mut(object).is_some_and(|state| state.set_active(map));
        }
        let known = maps.get_mut(object).is_some_and(|state| state.maps().maps().iter().any(|m| m == map));
        drop(maps);
        if known {
            self.deferred.push(Deferred::InputMap(object, map.to_owned()));
        }
        known
    }
}

/// A write to what every script shares, kept while a step's updates run on several threads and
/// applied when they all ended, in the order the step lists its scripts.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Deferred {
    /// `state_set`: a value of the game's state.
    State(Scope, String, f64),
    /// `game_end`: won or lost.
    End(bool),
    /// `input_map_set`: an object's Input Map (`None` for the project's) and the map to make active.
    InputMap(Option<StableId>, String),
    /// `binding_*`: rebinding an object's own Input Map (`None` for the project's).
    Rebind(Option<StableId>, actions::RebindAsk),
}

/// Applies deferred writes to the shared state and Input Maps, in their order.
pub(crate) fn apply_deferred(deferred: Vec<Deferred>, state: &SharedState, input_maps: &actions::SharedInput) {
    for write in deferred {
        match write {
            Deferred::State(scope, name, value) => {
                lock(state).set(scope, &name, value);
            }
            Deferred::End(won) => {
                lock(state).end(won);
            }
            Deferred::InputMap(object, map) => {
                if let Some(maps) = actions::lock(input_maps).get_mut(object) {
                    maps.set_active(&map);
                }
            }
            Deferred::Rebind(owner, ask) => {
                if let Some(maps) = actions::lock(input_maps).get_mut(owner) {
                    maps.rebind(&ask);
                }
            }
        }
    }
}

impl<L> HostState<L> {
    /// The single-precision transform and precise position of `object` (index `index` in the
    /// world view) as this call last set them, else as the step began.
    fn current(&self, object: StableId, index: usize) -> ([f32; 9], [f64; 3]) {
        if object == self.object {
            return (self.transform, self.position);
        }
        self.writes
            .iter()
            .rev()
            .find(|(o, _, _)| *o == object)
            .map(|(_, v, p)| (*v, *p))
            .unwrap_or_else(|| (self.world.transforms[index], self.world.positions[index]))
    }

    /// The world matrix of the object at `index`, from its own and its parents' transforms as this
    /// call reads them (`current`).
    fn world_matrix(&self, index: usize) -> DMat4 {
        let Some(layout) = self.world.layout() else { return DMat4::IDENTITY };
        let mut matrix = DMat4::IDENTITY;
        let mut at = Some(index);
        // Parents come before their children, so the walk up ends.
        while let Some(place) = at {
            let Some(id) = layout.ids.get(place).copied() else { break };
            let (values, position) = self.current(id, place);
            matrix = transform_from(&values, position).matrix() * matrix;
            at = layout.parents.get(place).copied().flatten().filter(|p| *p < place);
        }
        matrix
    }

    /// The world matrix of the parent of the object at `index`; none for a root object.
    fn parent_matrix(&self, index: usize) -> DMat4 {
        match self.world.layout().and_then(|l| l.parents.get(index).copied().flatten()) {
            Some(parent) if parent < index => self.world_matrix(parent),
            _ => DMat4::IDENTITY,
        }
    }

    /// Records a new transform for `object`: this script's own, or another object's, applied after the call.
    fn set(&mut self, object: StableId, values: [f32; 9], position: [f64; 3]) {
        if object == self.object {
            self.transform = values;
            self.position = position;
            self.transform_changed = true;
        } else {
            self.writes.push((object, values, position));
        }
    }
}

/// What a script says about itself (`bayleaf_describe`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Description {
    /// Properties the editor shows, with their types and defaults.
    pub properties: Vec<DeclaredProperty>,
    /// Where Add Component lists it: folders, then its name (`Light/Flicker`).
    pub menu: Option<String>,
    /// How its properties show in the Inspector; empty for one row each, in declaration order.
    pub inspector: Vec<bayleaf_scene::inspector::InspectorItem>,
    /// Events it declares, which other scripts and the interface can trigger on its object.
    pub events: Vec<DeclaredEvent>,
    /// The lists and maps a visual script's variables start with (as properties, by name).
    pub kept: Vec<DeclaredProperty>,
    /// The script runs alone: when updates run on several threads, after every update before it and
    /// by itself, seeing what they set (`"alone": true`).
    pub alone: bool,
    /// It draws each time the Scene view does (`"draw": true`; `bayleaf_draw`).
    pub draw: bool,
    /// It draws while its object is selected (`"drawSelected": true`; `bayleaf_draw_selected`).
    pub draw_selected: bool,
    /// The script it derives from, by name (`"base": "Mover"`): its components are of that script's
    /// type too, so they go wherever a component of that type goes.
    pub base: Option<String>,
    /// The functions it lets other scripts and behaviour trees call.
    pub functions: Vec<DeclaredFunction>,
}

/// Most characters a declared base script's name has.
pub const MAX_BASE_NAME: usize = 64;

/// A base script's name as a description declares it: 1 to [`MAX_BASE_NAME`] characters, none of
/// them `<`, `:`, `,`, `/` or a control character (so it can be a component type).
pub fn declared_base(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_BASE_NAME || name.chars().any(|c| c.is_control() || matches!(c, '<' | ':' | ',' | '/')) {
        return Err(format!("base {name:?} must be a script's name of 1 to {MAX_BASE_NAME} characters, without < : , or /"));
    }
    Ok(name.to_owned())
}

/// An event a script declares: its name and its values, each `name:type` (`amount:number`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeclaredEvent {
    pub name: String,
    pub params: Vec<String>,
}

/// A function a script lets others call (`"functions"` in its description): its name, inputs and
/// outputs as `name:type`, whether another script calls it through its component (`invoke`: the
/// host runs it at once through `bayleaf_call`, see `call_function`) and whether a behaviour
/// tree's Run Function does (the message `call:` and the name).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeclaredFunction {
    pub name: String,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub invoke: bool,
    pub tree: bool,
}

/// Most functions a description lists.
pub const MAX_DECLARED_FUNCTIONS: usize = 64;

/// Most events a description lists.
pub const MAX_DECLARED_EVENTS: usize = 64;

/// A menu path as written: see [`bayleaf_core::menu_path`].
pub use bayleaf_core::menu_path;

/// The corners of a 2D polygon collider, counter-clockwise.
type Outline = Arc<[[f64; 2]]>;

/// What a ray can hit on one object, in the space of its pose.
#[derive(Clone, Debug)]
enum RayShape {
    Box(DVec3, DVec3),
    Sphere(f64),
    /// Upright: half the straight part's height, and the radius.
    Capsule(f64, f64),
    /// 2D shapes, endless along Z as 2D bodies meet at any Z: a circle's centre and radius.
    Disc(DVec3, f64),
    /// An upright 2D capsule's centre, half its straight part's height and its radius.
    Stadium(DVec3, f64, f64),
    /// A 2D polygon's outline.
    Polygon(Outline),
    /// Several shapes: a Tile Map's solid tiles.
    Pieces(Arc<[RayShape]>),
    /// A model's shape, at the scale given. Rays meet its triangles (or its convex shape); swept
    /// balls and areas meet the box around it.
    Model(Arc<bayleaf_assets::collision::ColliderMesh>, DVec3),
}

/// The smallest `t >= 0` where the ray `o + t d` is inside the box from `lo` to `hi`.
fn box_hit(o: DVec3, d: DVec3, lo: DVec3, hi: DVec3) -> Option<f64> {
    let (mut near, mut far) = (0.0f64, f64::INFINITY);
    for axis in 0..3 {
        if d[axis].abs() < 1e-12 {
            if o[axis] < lo[axis] || o[axis] > hi[axis] {
                return None;
            }
        } else {
            let (a, b) = ((lo[axis] - o[axis]) / d[axis], (hi[axis] - o[axis]) / d[axis]);
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
    }
    (near <= far).then_some(near)
}

/// The smallest `t >= 0` where the ray's path across X and Y is inside a circle there.
fn disc_hit(o: DVec3, d: DVec3, center: DVec3, r: f64) -> Option<f64> {
    sphere_hit(o.with_z(0.0), d.with_z(0.0), center.with_z(0.0), r)
}

/// The smallest `t >= 0` where the ray's path across X and Y is inside a counter-clockwise outline
/// that does not bend inward: past every edge it enters by, before every edge it leaves by.
fn polygon_hit(o: DVec3, d: DVec3, corners: &[[f64; 2]]) -> Option<f64> {
    let (mut near, mut far) = (0.0f64, f64::INFINITY);
    for (i, a) in corners.iter().enumerate() {
        let b = corners[(i + 1) % corners.len()];
        // Outward, for a counter-clockwise outline.
        let normal = [b[1] - a[1], a[0] - b[0]];
        let room = normal[0] * (a[0] - o.x) + normal[1] * (a[1] - o.y);
        let closing = normal[0] * d.x + normal[1] * d.y;
        if closing.abs() < 1e-12 {
            if room < 0.0 {
                return None;
            }
        } else if closing < 0.0 {
            near = near.max(room / closing);
        } else {
            far = far.min(room / closing);
        }
    }
    (near <= far).then_some(near)
}

impl RayShape {
    /// The smallest parameter `t >= 0` where the ray `o + t d` meets the shape.
    fn hit(&self, o: DVec3, d: DVec3) -> Option<f64> {
        match *self {
            RayShape::Box(lo, hi) => box_hit(o, d, lo, hi),
            RayShape::Pieces(ref pieces) => pieces.iter().filter_map(|piece| piece.hit(o, d)).reduce(f64::min),
            RayShape::Disc(center, r) => disc_hit(o, d, center, r),
            RayShape::Stadium(center, half, r) => {
                let ends = [disc_hit(o, d, center + DVec3::Y * half, r), disc_hit(o, d, center - DVec3::Y * half, r)];
                let side = box_hit(o, d, center + DVec3::new(-r, -half, f64::NEG_INFINITY), center + DVec3::new(r, half, f64::INFINITY));
                ends.into_iter().chain([side]).flatten().reduce(f64::min)
            }
            RayShape::Polygon(ref corners) => polygon_hit(o, d, corners),
            RayShape::Model(ref model, scale) => {
                // In the model's own space the ray's parameter stays the same.
                if scale.min_element() < 1e-12 {
                    return None;
                }
                model.ray((o / scale).to_array(), (d / scale).to_array())
            }
            RayShape::Sphere(r) => sphere_hit(o, d, DVec3::ZERO, r),
            RayShape::Capsule(half, r) => {
                // The side (an upright cylinder between the ends), then the two end spheres.
                let mut best = [sphere_hit(o, d, DVec3::Y * half, r), sphere_hit(o, d, -DVec3::Y * half, r)]
                    .into_iter()
                    .flatten()
                    .fold(None, |a: Option<f64>, t| Some(a.map_or(t, |a| a.min(t))));
                let (a, b, c) = (d.x * d.x + d.z * d.z, o.x * d.x + o.z * d.z, o.x * o.x + o.z * o.z - r * r);
                if a > 1e-12 && b * b - a * c >= 0.0 {
                    let s = (b * b - a * c).sqrt();
                    for t in [(-b - s) / a, (-b + s) / a] {
                        if t >= 0.0 && (o.y + t * d.y).abs() <= half {
                            best = Some(best.map_or(t, |x| x.min(t)));
                            break;
                        }
                    }
                } else if c <= 0.0 && o.y.abs() <= half {
                    best = Some(0.0);
                }
                best
            }
        }
    }
}

impl RayShape {
    /// The smallest `t >= 0` where a ball of radius `r` at `o + t d` touches the shape: where the
    /// ray meets the shape grown by `r` all round.
    fn swept_hit(&self, o: DVec3, d: DVec3, r: f64) -> Option<f64> {
        match *self {
            RayShape::Box(lo, hi) => rounded_box_hit(o, d, lo, hi, r),
            RayShape::Pieces(ref pieces) => pieces.iter().filter_map(|piece| piece.swept_hit(o, d, r)).reduce(f64::min),
            RayShape::Model(ref model, scale) => {
                let (lo, hi) = model_box(model, scale);
                rounded_box_hit(o, d, lo, hi, r)
            }
            RayShape::Sphere(s) => sphere_hit(o, d, DVec3::ZERO, s + r),
            RayShape::Capsule(half, s) => RayShape::Capsule(half, s + r).hit(o, d),
            RayShape::Disc(center, s) => disc_hit(o, d, center, s + r),
            RayShape::Stadium(center, half, s) => RayShape::Stadium(center, half, s + r).hit(o, d),
            RayShape::Polygon(ref corners) => {
                // The outline grown by r: itself, a band r wide on each side of each edge, and a
                // circle at each corner.
                let mut best = polygon_hit(o, d, corners);
                for (i, a) in corners.iter().enumerate() {
                    let b = corners[(i + 1) % corners.len()];
                    best = nearer(best, disc_hit(o, d, DVec3::new(a[0], a[1], 0.0), r));
                    let length = (b[0] - a[0]).hypot(b[1] - a[1]);
                    if length < 1e-12 {
                        continue;
                    }
                    // Outward, for a counter-clockwise outline, r long.
                    let n = [(b[1] - a[1]) / length * r, (a[0] - b[0]) / length * r];
                    let band = [[a[0] + n[0], a[1] + n[1]], [b[0] + n[0], b[1] + n[1]], [b[0] - n[0], b[1] - n[1]], [a[0] - n[0], a[1] - n[1]]];
                    best = nearer(best, polygon_hit(o, d, &band));
                }
                best
            }
        }
    }

    /// The point of the shape nearest to `p`: `p` itself when it is inside. 2D shapes give it at
    /// `p`'s Z.
    fn closest(&self, p: DVec3) -> DVec3 {
        /// The point within `r` of `q` nearest to `p`.
        fn toward(q: DVec3, p: DVec3, r: f64) -> DVec3 {
            let off = p - q;
            if off.length() <= r { p } else { q + off.normalize() * r }
        }
        match *self {
            RayShape::Box(lo, hi) => p.clamp(lo, hi),
            RayShape::Model(ref model, scale) => {
                let (lo, hi) = model_box(model, scale);
                p.clamp(lo, hi)
            }
            RayShape::Pieces(ref pieces) => {
                pieces.iter().map(|piece| piece.closest(p)).min_by(|a, b| a.distance_squared(p).total_cmp(&b.distance_squared(p))).unwrap_or(p)
            }
            RayShape::Sphere(r) => toward(DVec3::ZERO, p, r),
            RayShape::Capsule(half, r) => toward(DVec3::new(0.0, p.y.clamp(-half, half), 0.0), p, r),
            RayShape::Disc(center, r) => toward(DVec3::new(center.x, center.y, p.z), p, r),
            RayShape::Stadium(center, half, r) => toward(DVec3::new(center.x, p.y.clamp(center.y - half, center.y + half), p.z), p, r),
            RayShape::Polygon(ref corners) => {
                if polygon_hit(p, DVec3::ZERO, corners).is_some() {
                    return p;
                }
                let mut best = (f64::INFINITY, p);
                for (i, a) in corners.iter().enumerate() {
                    let b = corners[(i + 1) % corners.len()];
                    let (a, b) = (DVec3::new(a[0], a[1], p.z), DVec3::new(b[0], b[1], p.z));
                    let edge = b - a;
                    let along = if edge.length_squared() < 1e-24 { 0.0 } else { ((p - a).dot(edge) / edge.length_squared()).clamp(0.0, 1.0) };
                    let q = a + edge * along;
                    if q.distance_squared(p) < best.0 {
                        best = (q.distance_squared(p), q);
                    }
                }
                best.1
            }
        }
    }
}

/// An area scripts ask about: a ball, a box or an upright capsule, where it stands.
#[derive(Clone, Copy, Debug)]
struct Area {
    kind: AreaKind,
    /// Where its centre is and how it is turned (only moves and turns).
    pose: DMat4,
}

#[derive(Clone, Copy, Debug)]
enum AreaKind {
    Ball(f64),
    /// Half its size.
    Box(DVec3),
    /// Half its straight part's height, and its radius.
    Capsule(f64, f64),
}

impl Area {
    /// The box around the area in the space of its pose's parent.
    fn bounds(&self) -> (DVec3, DVec3) {
        let half = match self.kind {
            AreaKind::Ball(r) => DVec3::splat(r),
            AreaKind::Box(half) => half,
            AreaKind::Capsule(half, r) => DVec3::new(r, half + r, r),
        }
        .abs();
        let center = self.pose.w_axis.truncate();
        let reach = DVec3::from_array(std::array::from_fn(|j| (0..3).map(|k| self.pose.col(k)[j].abs() * half[k]).sum()));
        (center - reach, center + reach)
    }

    /// The same area in the space `to` takes it into (a pose that only moves and turns).
    fn moved(&self, to: DMat4) -> Area {
        Area { kind: self.kind, pose: to * self.pose }
    }

    /// The point of the area nearest to `p`: `p` itself when it is inside.
    fn closest(&self, p: DVec3) -> DVec3 {
        let local = self.pose.inverse().transform_point3(p);
        let near = match self.kind {
            AreaKind::Ball(r) => RayShape::Sphere(r).closest(local),
            AreaKind::Box(half) => local.clamp(-half, half),
            AreaKind::Capsule(half, r) => RayShape::Capsule(half, r).closest(local),
        };
        self.pose.transform_point3(near)
    }

    /// True when the area and a convex shape (in the same space) touch or overlap. Steps back and
    /// forth between the nearest points of each, which closes in on a point of both when they
    /// meet, and stops still apart when they do not.
    fn meets(&self, shape: &RayShape) -> bool {
        const NEAR: f64 = 1e-4;
        let mut p = self.pose.transform_point3(DVec3::ZERO);
        for _ in 0..128 {
            let on_shape = shape.closest(p);
            let on_area = self.closest(on_shape);
            let gap = on_shape.distance(on_area);
            if gap <= NEAR {
                return true;
            }
            if on_area.distance(p) < 1e-9 {
                return false;
            }
            p = on_area;
        }
        false
    }
}

/// The box around a model's shape at `scale`.
fn model_box(model: &bayleaf_assets::collision::ColliderMesh, scale: DVec3) -> (DVec3, DVec3) {
    let (lo, hi) = (DVec3::from(model.min.map(f64::from)) * scale, DVec3::from(model.max.map(f64::from)) * scale);
    (lo.min(hi), lo.max(hi))
}

/// The nearer of two hits.
fn nearer(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        _ => a.or(b),
    }
}

/// The smallest `t >= 0` where the ray is within `r` of the box from `lo` to `hi` (whose Z may be
/// endless): inside the box grown along one axis, or within `r` of one of its edges.
fn rounded_box_hit(o: DVec3, d: DVec3, lo: DVec3, hi: DVec3, r: f64) -> Option<f64> {
    let mut best = None;
    for axis in 0..3 {
        let mut grow = DVec3::ZERO;
        grow[axis] = r;
        best = nearer(best, box_hit(o, d, lo - grow, hi + grow));
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        for cu in [lo[u], hi[u]] {
            for cv in [lo[v], hi[v]] {
                if cu.is_finite() && cv.is_finite() {
                    best = nearer(best, edge_hit(o, d, axis, [(u, cu), (v, cv)], [lo[axis], hi[axis]], r));
                }
            }
        }
    }
    best
}

/// The smallest `t >= 0` where the ray is within `r` of the segment along `axis` that runs where
/// the other two axes are at `at`, between `ends` along it (either end may be endless).
fn edge_hit(o: DVec3, d: DVec3, axis: usize, at: [(usize, f64); 2], ends: [f64; 2], r: f64) -> Option<f64> {
    let [(u, cu), (v, cv)] = at;
    let (ou, ov) = (o[u] - cu, o[v] - cv);
    let within = |t: f64| (ends[0]..=ends[1]).contains(&(o[axis] + t * d[axis]));
    let (a, b, c) = (d[u] * d[u] + d[v] * d[v], ou * d[u] + ov * d[v], ou * ou + ov * ov - r * r);
    if c <= 0.0 && within(0.0) {
        return Some(0.0);
    }
    let mut best = None;
    if a > 1e-12 && b * b - a * c >= 0.0 {
        let t = (-b - (b * b - a * c).sqrt()) / a;
        if t >= 0.0 && within(t) {
            best = Some(t);
        }
    }
    for end in ends.into_iter().filter(|e| e.is_finite()) {
        let mut center = DVec3::ZERO;
        (center[axis], center[u], center[v]) = (end, cu, cv);
        best = nearer(best, sphere_hit(o, d, center, r));
    }
    best
}

fn sphere_hit(o: DVec3, d: DVec3, center: DVec3, r: f64) -> Option<f64> {
    let oc = o - center;
    let (a, b, c) = (d.length_squared(), oc.dot(d), oc.length_squared() - r * r);
    if c <= 0.0 {
        return Some(0.0);
    }
    let disc = b * b - a * c;
    if disc < 0.0 || a < 1e-12 {
        return None;
    }
    let t = (-b - disc.sqrt()) / a;
    (t >= 0.0).then_some(t)
}

/// What a ray hits on an object apart from where it is (that comes from its world matrix each step):
/// a character's capsule or a collider's shape. Triggers are left out, as physics leaves them out,
/// and so are meshes and sprites without a collider.
#[derive(Clone)]
enum ShapeSpec {
    /// A character's capsule: its height and radius, unscaled.
    Character(f64, f64),
    /// A collider's shape, size and offset, scaled by the object's world scale as physics scales it.
    Collider(bayleaf_scene::components::ColliderShape, DVec3, DVec3),
    /// A 2D collider's shape, size and offset (X and Y), and a polygon's outline before its scale
    /// and offset.
    Collider2d(bayleaf_scene::components::ColliderShape2d, DVec3, DVec3, Outline),
    /// A Mesh or Convex collider's model shape and offset, scaled by the object's world scale.
    Model(Arc<bayleaf_assets::collision::ColliderMesh>, DVec3),
    /// A Tile Map's solid tiles in the object's own space, endless along Z as 2D bodies are: on a
    /// square grid boxes (each a row's run of them), on the others each cell's outline.
    Tiles(Arc<[bayleaf_scene::tile_grid::SolidPiece]>),
}

/// Tile sets by the path Tile Maps give them ([`ScriptHost::set_tile_sets`]).
pub type TileSets = HashMap<String, Arc<bayleaf_scene::tiles::TileSet>>;

pub use bayleaf_assets::collision::ColliderModels;

/// What colliders' shapes are read from besides the scene: Tile Maps' tile sets and the models
/// Mesh and Convex Colliders take their shapes from.
#[derive(Clone, Default)]
struct ShapeFiles {
    tile_sets: TileSets,
    models: ColliderModels,
}

/// A Tile Map's solid tiles on its layers that collide, in the map's own space; `None` when it has
/// none (or its tile set is not known).
fn solid_tiles(scene: &Scene, id: StableId, tile_sets: &TileSets) -> Option<ShapeSpec> {
    let map = scene.get::<bayleaf_scene::components::TileMap>(id)?;
    let pieces = bayleaf_scene::tile_grid::solid_pieces(map, tile_sets.get(&map.tile_set)?);
    (!pieces.is_empty()).then(|| ShapeSpec::Tiles(pieces.into()))
}

fn shape_spec(scene: &Scene, id: StableId, files: &ShapeFiles) -> Option<ShapeSpec> {
    use bayleaf_scene::components::{CharacterBody, Collider, Collider2d, ColliderShape, Mesh, convex_outline};
    if let Some(c) = scene.get::<CharacterBody>(id) {
        return Some(ShapeSpec::Character(f64::from(c.height), f64::from(c.radius)));
    }
    if let Some(c) = scene.get::<Collider>(id) {
        let offset = DVec3::from(c.offset.map(f64::from));
        // A model collider whose model is missing is a box of its size, as physics makes it.
        let model = c.model_key(scene.get::<Mesh>(id)).and_then(|key| files.models.get(&key));
        return (!c.trigger).then(|| match model {
            Some(model) => ShapeSpec::Model(Arc::clone(model), offset),
            None if c.shape.from_model() => ShapeSpec::Collider(ColliderShape::Box, DVec3::from(c.size.map(f64::from)), offset),
            None => ShapeSpec::Collider(c.shape, DVec3::from(c.extent().map(f64::from)), offset),
        });
    }
    if let Some(c) = scene.get::<Collider2d>(id) {
        let outline: Outline = convex_outline(&c.points).unwrap_or_default().into();
        let flat = |v: [f32; 2]| DVec3::new(f64::from(v[0]), f64::from(v[1]), 0.0);
        return (!c.trigger).then(|| ShapeSpec::Collider2d(c.shape, flat(c.size), flat(c.offset), outline));
    }
    scene.get::<bayleaf_scene::components::TileMap>(id).is_some().then(|| solid_tiles(scene, id, &files.tile_sets)).flatten()
}

impl ShapeSpec {
    /// The shape where the object's world matrix puts it, in a pose that only moves and turns (so a
    /// ball keeps its shape against it and distances stay the world's). Colliders are sized as
    /// physics sizes them: by the object's world scale, without skewing.
    fn placed(&self, world: DMat4) -> (DMat4, RayShape) {
        use bayleaf_scene::components::ColliderShape;
        let unscaled = || {
            let (scale, rotation, translation) = world.to_scale_rotation_translation();
            // Under a parent scaled unevenly the matrix skews, and the rotation read from it is only
            // close to a turn: made one, so distances and a ball's size stay the world's.
            (DMat4::from_rotation_translation(rotation.normalize(), translation), scale.abs())
        };
        match *self {
            ShapeSpec::Character(height, r) => (unscaled().0, RayShape::Capsule((height * 0.5 - r).max(0.0), r)),
            ShapeSpec::Collider(shape, size, offset) => {
                let (pose, scale) = unscaled();
                let (size, pose) = (size * scale, pose * DMat4::from_translation(offset * scale));
                match shape {
                    ColliderShape::Box | ColliderShape::Mesh | ColliderShape::Convex | ColliderShape::Plane => (pose, RayShape::Box(-size * 0.5, size * 0.5)),
                    ColliderShape::Sphere => (pose, RayShape::Sphere(size.max_element() * 0.5)),
                    ColliderShape::Capsule => {
                        let r = size.x.max(size.z) * 0.5;
                        (pose, RayShape::Capsule((size.y * 0.5 - r).max(0.0), r))
                    }
                }
            }
            ShapeSpec::Collider2d(shape, size, offset, ref outline) => {
                use bayleaf_scene::components::ColliderShape2d;
                let (pose, scale) = unscaled();
                let scale = scale.with_z(1.0);
                let (size, center) = (size * scale, offset * scale);
                let shape = match shape {
                    ColliderShape2d::Box => {
                        let half = (size * 0.5).with_z(f64::INFINITY);
                        RayShape::Box(center - half, center + half)
                    }
                    ColliderShape2d::Circle => RayShape::Disc(center, size.x * 0.5),
                    ColliderShape2d::Capsule => {
                        let r = size.x * 0.5;
                        RayShape::Stadium(center, (size.y * 0.5 - r).max(0.0), r)
                    }
                    ColliderShape2d::Polygon => RayShape::Polygon(outline.iter().map(|c| [c[0] * scale.x + center.x, c[1] * scale.y + center.y]).collect()),
                };
                (pose, shape)
            }
            ShapeSpec::Model(ref model, offset) => {
                let (pose, scale) = unscaled();
                (pose * DMat4::from_translation(offset * scale), RayShape::Model(Arc::clone(model), scale))
            }
            ShapeSpec::Tiles(ref pieces) => {
                use bayleaf_scene::tile_grid::SolidPiece;
                let (pose, scale) = unscaled();
                let scaled: Arc<[RayShape]> = pieces
                    .iter()
                    .map(|piece| match piece {
                        SolidPiece::Box(lo, hi) => {
                            let (lo, hi) = (DVec3::new(lo[0] * scale.x, lo[1] * scale.y, 0.0), DVec3::new(hi[0] * scale.x, hi[1] * scale.y, 0.0));
                            RayShape::Box(lo.min(hi).with_z(f64::NEG_INFINITY), lo.max(hi).with_z(f64::INFINITY))
                        }
                        SolidPiece::Outline(corners) => RayShape::Polygon(corners.iter().map(|c| [c[0] * scale.x, c[1] * scale.y]).collect()),
                    })
                    .collect();
                (pose, RayShape::Pieces(scaled))
            }
        }
    }
}
/// The transform as the 9 numbers of the ABI (the position narrowed to single precision).
fn read_transform(scene: &Scene, object: StableId) -> [f32; 9] {
    let t = scene.get::<Transform>(object).cloned().unwrap_or_default();
    abi_transform(&t)
}

/// A transform as the 9 numbers of the ABI.
fn abi_transform(t: &Transform) -> [f32; 9] {
    let p = t.position.map(|v| v as f32);
    [p[0], p[1], p[2], t.rotation[0], t.rotation[1], t.rotation[2], t.scale[0], t.scale[1], t.scale[2]]
}

fn read_position(scene: &Scene, object: StableId) -> [f64; 3] {
    scene.get::<Transform>(object).map_or([0.0; 3], |t| t.position)
}

/// The precise position after a script set the single-precision transform `v`: unchanged when the
/// script left the position as it read it, so far-away objects do not snap to the nearest `f32`.
fn merged_position(v: &[f32; 9], precise: [f64; 3]) -> [f64; 3] {
    let given = [v[0], v[1], v[2]];
    if given == precise.map(|p| p as f32) { precise } else { given.map(f64::from) }
}

fn transform_from(v: &[f32; 9], position: [f64; 3]) -> Transform {
    Transform { position, rotation: [v[3], v[4], v[5]], scale: [v[6], v[7], v[8]] }
}

#[cfg(feature = "compiled")]
mod compiled;
mod interpreted;
#[cfg(test)]
mod parity_tests;
mod runtime;
mod spatial;
pub use runtime::{Runtime, ScriptHost};

//! L5: editing session, command registry, undo history and play mode.
//!
//! Every action is a [`CommandSpec`] in the [`CommandRegistry`]. The editor, `bayleaf-cli`, the
//! JSON control channel and the MCP server all dispatch the same command ids (AA 14).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod active;
pub mod animation;
pub mod asset_cmds;
pub mod asset_info;
pub mod bake_cmds;
mod behaviour;
mod builtin;
pub mod code_scripts;
pub mod component_types;
pub mod confine;
pub mod cutscene_cmds;
mod cutscene_play;
mod data_cmds;
pub mod disk_changes;
pub mod drawings;
mod enum_cmds;
pub mod export;
pub mod folder_styles;
pub mod font_cmds;
mod frame_target;
pub mod game_text;
mod graph_cmds;
pub mod graph_drop;
pub mod import;
pub mod input_cmds;
pub mod installed;
pub mod interface;
pub mod language_files;
pub mod layers;
mod lighting_cmds;
mod limbs;
pub mod material_props;
pub mod merge_cmds;
mod model_material;
mod model_objects;
pub mod modules;
pub mod native_export;
pub mod navigation;
pub mod outside_files;
pub mod pack;
pub mod pack_play;
pub mod packs;
mod picture_cmds;
mod placing;
mod play;
mod play_lighting;
pub mod plugins;
mod reflection_cmds;
pub use placing::view_camera;
pub mod player;
pub mod prefab_cmds;
pub mod prefab_variants;
pub mod profiler;
pub mod project_cmds;
mod save_games;
pub mod saved;
mod scene_cmds;
mod scene_view_hidden;
pub mod script_debug;
pub mod sequence_cmds;
pub mod sheets;
mod sound;
pub mod sound_groups;
#[cfg(feature = "splines")]
mod spline_bend;
pub mod spline_cmds;
mod spline_nodes;
mod spline_play;
mod stream;
pub mod terrain_cmds;
mod tile_cmds;
pub mod timeline_cmds;
mod timeline_play;
pub mod usages;
pub mod uses;
pub mod web_export;

/// Optional world streaming, present only with the `streaming` feature.
#[cfg(feature = "streaming")]
pub use bayleaf_streaming as streaming;

/// Optional navigation, present only with the `navigation` feature.
#[cfg(feature = "navigation")]
pub use bayleaf_navigation as nav;

pub use bayleaf_animation as anim;
pub use bayleaf_behaviour as behaviour_tree;
pub use bayleaf_graph as graph;
pub use bayleaf_particles as particles;
pub use bayleaf_render as render;

/// A drawing path this build has, and the module that turns it on.
#[derive(Clone, Copy, Debug)]
pub struct DrawPathModule {
    pub module: &'static str,
    pub make: render::path::PathMaker,
}

/// The renderer's drawing paths this build has, in the order they draw within a stage: 3D shapes,
/// then sprites. Previews of assets (thumbnails, material graphs) draw with every one of them;
/// views of the project draw with [`draw_paths`].
pub const DRAW_PATHS: &[DrawPathModule] = &[
    #[cfg(feature = "render3d")]
    DrawPathModule { module: "render3d", make: bayleaf_render3d::path },
    #[cfg(feature = "render2d")]
    DrawPathModule { module: "render2d", make: bayleaf_render2d::path },
];

/// Every drawing path this build has.
pub fn all_draw_paths() -> Vec<render::path::PathMaker> {
    DRAW_PATHS.iter().map(|p| p.make).collect()
}

/// The drawing paths a project's views draw with: those of its modules that are on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DrawPaths {
    /// The modules whose paths draw, in drawing order.
    pub modules: Vec<&'static str>,
}

impl DrawPaths {
    /// The paths, to make a renderer with.
    pub fn makers(&self) -> Vec<render::path::PathMaker> {
        DRAW_PATHS.iter().filter(|p| self.modules.contains(&p.module)).map(|p| p.make).collect()
    }

    /// Whether particles draw with the sprites, at their emitters' layers: without the 3D path,
    /// nothing else draws them.
    pub fn particles_as_sprites(&self) -> bool {
        !self.modules.contains(&"render3d")
    }
}

/// The drawing paths of the open project's modules that are on (every one this build has outside a
/// project). The Scene and Game views, the player and `scene.render` draw with them, so a project
/// without 3D Drawing draws no meshes, and one without 2D Drawing no sprites.
pub fn draw_paths(session: &Session) -> DrawPaths {
    DrawPaths { modules: DRAW_PATHS.iter().map(|p| p.module).filter(|m| modules::is_on(session, m)).collect() }
}
pub use bayleaf_core::message::Message;
pub(crate) use bayleaf_core::msg;
pub use bayleaf_plugin_api as plugin_api;
pub use bayleaf_scene as scene;
pub use bayleaf_script as script;
pub use bayleaf_script::NativeScript;
pub use graph_cmds::{GraphDoc, catalog_for_domain, catalog_for_path, catalogs, graph_problems, module_kinds, problems, register_kinds};
pub use scene_cmds::CLIPBOARD_FORMAT;

use std::path::{Path, PathBuf};

use bayleaf_scene::Scene;
use bayleaf_scene::changes::Changes;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// Errors returned when running a command.
#[derive(Debug, thiserror::Error)]
pub enum CommandError {
    #[error("unknown command: {0}")]
    Unknown(String),
    #[error("command {id} is disabled: {reason}")]
    Disabled { id: String, reason: Message },
    #[error("params must be a JSON object, null or omitted")]
    ParamsNotObject,
    #[error("invalid params: {0}")]
    BadParams(String),
    #[error("{0}")]
    Failed(String),
    /// A failure the engine words itself, which a front end can show in its own language.
    #[error("{0}")]
    Said(bayleaf_core::message::Message),
    /// A save refused because another program changed the file since it was opened or last saved
    /// (`docs/automation.md`, "Files changed on disk"): the front end asks whether to write over
    /// it (the save again with `force`) or read it again (`edit.reloadFromDisk`).
    #[error("{0}")]
    ChangedOnDisk(bayleaf_core::message::Message),
}

impl From<bayleaf_scene::SceneError> for CommandError {
    fn from(error: bayleaf_scene::SceneError) -> Self {
        Self::Failed(error.to_string())
    }
}

/// What an undo step restores. A scene step keeps only what its commands changed (see
/// [`bayleaf_scene::changes`]), so its size follows the edit, not the scene; the others keep their
/// whole document as compact JSON bytes: a parsed document takes several times more memory than
/// its text.
enum Snapshot {
    /// What the scene's edits changed, oldest first: going back puts the newest back first.
    Scene(Vec<Changes>),
    /// A graph, by its id among the open graphs.
    Graph(u64, Vec<u8>),
    /// The open timeline.
    Timeline(Vec<u8>),
    /// Terrains' height maps, each by its full path, as they were (see [`terrain_cmds`]): one, or a
    /// tile and those beside it that a brush reached.
    #[cfg(feature = "terrain")]
    Terrain(Vec<(PathBuf, Vec<u8>)>),
    /// Project files a command wrote at once (a material variant's), each by its full path as it
    /// was before (`None`: there was none).
    Files(Vec<(PathBuf, Option<Vec<u8>>)>),
}

/// Undo and redo together keep at most this many bytes of steps; the oldest steps go first.
pub const UNDO_BUDGET_BYTES: usize = 256 << 20;
/// Most undo steps kept.
pub const MAX_UNDO_STEPS: usize = 500;

impl Snapshot {
    fn graph(id: u64, graph: &bayleaf_graph::Graph) -> Self {
        Self::Graph(id, serde_json::to_vec(graph).unwrap_or_default())
    }

    /// Whether two snapshots hold the same document.
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Timeline(a), Self::Timeline(b)) => a == b,
            (Self::Graph(x, a), Self::Graph(y, b)) => x == y && a == b,
            #[cfg(feature = "terrain")]
            (Self::Terrain(a), Self::Terrain(b)) => a == b,
            _ => false,
        }
    }

    fn len(&self) -> usize {
        match self {
            Self::Scene(changes) => changes.iter().map(Changes::bytes).sum(),
            Self::Graph(_, bytes) | Self::Timeline(bytes) => bytes.len(),
            #[cfg(feature = "terrain")]
            Self::Terrain(maps) => maps.iter().map(|(_, bytes)| bytes.len()).sum(),
            Self::Files(files) => files.iter().map(|(_, bytes)| bytes.as_ref().map_or(0, Vec::len)).sum(),
        }
    }

    /// Changes the pack names a scene step's settings list with `change`.
    fn change_listed_packs(&mut self, change: &dyn Fn(&mut Vec<String>)) {
        let Self::Scene(steps) = self else { return };
        for changes in steps {
            changes.change_settings(&mut |settings| change(&mut settings.packs));
        }
    }

    /// The document the step changes; a Terrain's height maps are saved with the scene.
    fn doc(&self) -> Doc {
        match self {
            Self::Scene(_) => Doc::Scene,
            Self::Graph(id, _) => Doc::Graph(*id),
            Self::Timeline(_) => Doc::Timeline,
            #[cfg(feature = "terrain")]
            Self::Terrain(_) => Doc::Scene,
            Self::Files(_) => Doc::Files,
        }
    }

    /// What kind of document the step restores, as `edit.history` names it.
    fn kind(&self) -> &'static str {
        match self {
            Self::Scene(_) => "scene",
            Self::Graph(..) => "graph",
            Self::Timeline(_) => "timeline",
            #[cfg(feature = "terrain")]
            Self::Terrain(_) => "terrain",
            Self::Files(_) => "file",
        }
    }

    fn to_graph(&self) -> Result<bayleaf_graph::Graph, CommandError> {
        let Self::Graph(_, bytes) = self else { return Err(CommandError::Said(crate::msg!("this undo step is not a graph"))) };
        serde_json::from_slice(bytes).map_err(|e| CommandError::Said(crate::msg!("the undo step cannot be read: {e}", e = e)))
    }
}

/// A scene's settings with the pack names it lists changed by `change`; `None` when they stay.
fn changed_packs(scene: &Scene, change: &dyn Fn(&mut Vec<String>)) -> Option<bayleaf_scene::lighting::SceneSettings> {
    let mut settings = scene.settings().clone();
    change(&mut settings.packs);
    (settings.packs != scene.settings().packs).then_some(settings)
}

/// Adds `changes` to a scene step as the newest, unless the step's newest already covers every
/// object and setting they touched: putting that back takes the scene back past both.
fn add_changes(step: &mut Vec<Changes>, changes: Changes) {
    if !step.last().is_some_and(|last| changes.within(last)) {
        step.push(changes);
    }
}

struct HistoryStep {
    command: String,
    before: Snapshot,
    merge_key: Option<String>,
    /// Given anew each time the step is made or changes (a merged edit), never reused: a document
    /// is as it was saved when the newest of its steps still applied is the one it was saved at.
    serial: u64,
    /// Project files a plugin's command wrote, each by its full path as it was before the step
    /// (`None`: there was none); put back with the step, after its document.
    files: Vec<(PathBuf, Option<Vec<u8>>)>,
    /// Files a plugin's command kept until the scene is saved (`plugins::held`), each as it was
    /// before the step, kept or on disk (`None`: there was none); put back kept, with the step.
    kept: Vec<(PathBuf, Option<Vec<u8>>)>,
}

impl HistoryStep {
    fn new(command: &str, before: Snapshot, merge_key: Option<&str>, serial: u64) -> Self {
        Self { command: command.to_owned(), before, merge_key: merge_key.map(str::to_owned), serial, files: Vec::new(), kept: Vec::new() }
    }

    /// Bytes the step keeps.
    fn len(&self) -> usize {
        let files = |list: &[(PathBuf, Option<Vec<u8>>)]| list.iter().map(|(_, bytes)| bytes.as_ref().map_or(0, Vec::len)).sum::<usize>();
        self.before.len() + files(&self.files) + files(&self.kept)
    }
}

/// A document the undo history changes, for knowing when undo or redo takes it back to the
/// state it was saved in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Doc {
    /// The scene, or the prefab open on its own.
    Scene,
    /// A graph, by its id among the open graphs.
    Graph(u64),
    /// The open timeline.
    Timeline,
    /// Project files written at once: never unsaved.
    Files,
}

/// Which document a command changes, and so what its undo step restores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mutates {
    /// Changes nothing that undo covers (reads, files, play mode).
    No,
    /// Changes the scene; one undo step, and the scene file is marked modified.
    Scene,
    /// Changes the open graph; one undo step, and the graph file is marked modified.
    Graph,
    /// Changes the open timeline; one undo step, and the timeline file is marked modified.
    Timeline,
    /// Changes the height map of the Terrain on the object `id` names (and of the tiles beside it
    /// that a brush reaches); one undo step, and the
    /// scene is marked modified (saving it writes the map).
    Terrain,
    /// Writes project files at once (a material variant's), each noted with [`Session::wrote_file`];
    /// one undo step puts them back as they were. Outside play mode only, like every undo step.
    File,
}

/// Frames between trims of the images and models a view keeps ([`Session::keep_within_budgets`]).
const TRIM_EVERY_FRAMES: u64 = 30;

/// State that commands read and change: the open scene, its file, the undo history and play mode.
#[derive(Default)]
pub struct Session {
    scene: Scene,
    scene_path: Option<PathBuf>,
    /// What the scene's file held when it was opened or last saved, to tell another program's
    /// writes from the editor's own ([`disk_changes`]).
    scene_disk: Option<bayleaf_core::files::OnDisk>,
    dirty: bool,
    undo: Vec<HistoryStep>,
    redo: Vec<HistoryStep>,
    /// The last serial an undo step was given.
    serials: u64,
    /// For each document, the serial of the newest step that applied when it was last saved or
    /// opened; one missing counts as 0, before any step.
    saved: std::collections::HashMap<Doc, u64>,
    /// For each document, the serial of the newest of its steps no longer in the history that
    /// still applies (trimmed for the budget), or a fresh serial when its steps were dropped.
    floors: std::collections::HashMap<Doc, u64>,
    play: Option<play::Play>,
    /// What the Scene view last drew of navigation, kept until the baked files change.
    #[cfg(feature = "navigation")]
    navigation_overlay: navigation::OverlayCache,
    input: std::sync::Arc<bayleaf_script::Input>,
    /// Mouse wheel notches since the last step, for the next step's input.
    wheel: f32,
    /// The mouse's own motion since the last step, for the next step's input: in about pixels, and
    /// in the pointer's units across the view (what a locked pointer moves the movement bindings by).
    mouse_moved: ([f32; 2], [f32; 2]),
    /// Fingers reported since the last step, for the next step's gestures, and the game view's
    /// size in points they were reported over.
    touch_events: Vec<bayleaf_script::touch::TouchEvent>,
    touch_view: [f32; 2],
    /// The fingers down as reported (by the window's number for each), where they are in points.
    touch_down: std::collections::BTreeMap<u64, [f32; 2]>,
    /// A finger has touched the game in this session, or the system says it has a touch screen:
    /// on-screen controls shown on touch devices show.
    touch_device: bool,
    console: Vec<ConsoleLine>,
    /// Set while an automation request runs: the folders it may read and write.
    confinement: Option<confine::Confinement>,
    /// The graph the `graph.*` commands work on: the open graph last used.
    graph: Option<GraphDoc>,
    /// The other open graphs, each in a tab of its own.
    other_graphs: Vec<GraphDoc>,
    /// The id the next graph opened gets.
    next_graph_id: u64,
    /// The project folder the open scene belongs to, if any.
    project_dir: Option<PathBuf>,
    /// The modules that project uses, as its file lists them; `None` for every module.
    modules: Option<Vec<String>>,
    /// Sounds are heard in play mode (the editor and the player); otherwise they play silently.
    sound: bool,
    /// Scripts built into the game (native mode), by the module path they stand for; play mode runs
    /// them instead of those modules.
    native_scripts: Vec<(PathBuf, bayleaf_script::NativeScript)>,
    /// Prefabs open on their own, the innermost last, each with the scene it stands in front of.
    prefab_edits: Vec<prefab_cmds::PrefabEdit>,
    /// Play steps' times by part, while it records.
    profiler: profiler::Profiler,
    /// The keyframe animation the `timeline.*` commands work on.
    timeline: Option<timeline_cmds::TimelineDoc>,
    /// Animation players and the poses the views draw.
    animation: animation::Animation,
    /// Paints the game's interfaces into `scene.render`'s pictures, where the program has one.
    interface_painter: Option<Box<dyn InterfacePainter>>,
    /// The Terrains' height maps while they are sculpted, and what the views drew of them.
    terrain: terrain_cmds::Terrains,
    /// What the views drew of Spread Along Splines and Bend Along Splines.
    #[cfg(feature = "splines")]
    splines: spline_play::Splines,
    /// Project Settings > Game Text as last read, for the fonts game text draws in.
    text_settings: font_cmds::TextSettingsCache,
    /// The game's text tables as the editor shows Text Labels' keys outside play mode.
    editor_text: font_cmds::EditorTextCache,
    /// Which project files name which (`asset.usages`), looked at again by each command that reads it.
    usages: usages::UsageIndex,
    /// Whether scripts draw, and the editor's scripts that draw outside play.
    drawings: drawings::Drawings,
    /// Visual scripts watched and stopped at in play mode, and this user's breakpoints.
    script_debug: script_debug::ScriptDebug,
    /// Play mode loads visual scripts without trace points: a program that only runs games.
    plain_scripts: bool,
    /// Play reads only what the content packs loaded hold, as the exported game does.
    pub(crate) packs_as_exported: bool,
    /// The project's plugins (`docs/plugins.md`): what each adds and whether it runs.
    plugins: plugins::Plugins,
    /// The objects hidden in the Scene view themselves (Hidden in Scene View): the editor's, for
    /// this session, not the scene's ([`scene_view_hidden`]).
    scene_view_hidden: std::collections::BTreeSet<bayleaf_core::StableId>,
    /// The files a [`Mutates::File`] command wrote, each by its full path as it was before, for
    /// its undo step.
    file_writes: Vec<(PathBuf, Option<Vec<u8>>)>,
}

/// Paints the game's interfaces for `scene.render`. They are drawn by the editor's layer, which
/// the engine does not reach, so a program that renders pictures with them installs one
/// ([`Session::set_interface_painter`]); without it a picture leaves them out and says so.
pub trait InterfacePainter: Send {
    /// The screen's interfaces over a picture `width` by `height` pixels: rows of premultiplied
    /// RGBA, or `None` when the scene shows none. Images showing a Camera Picture show the one of
    /// `pictures` (its file as the camera names it, and its pixels) the frame drew.
    fn screen(&mut self, session: &mut Session, width: u32, height: u32, pictures: &[(String, bayleaf_render::Image)]) -> Option<Vec<u8>>;
    /// The interfaces standing in the world, each a panel showing its picture, for the frame
    /// `camera` sees. Images showing a Camera Picture show the one of `pictures`, as on the screen,
    /// and black without it.
    fn world(
        &mut self,
        session: &mut Session,
        camera: &bayleaf_render::CameraView,
        pictures: &[(String, bayleaf_render::Image)],
    ) -> Vec<bayleaf_render::DrawItem>;
    /// Whether a panel [`Self::world`] last gave has an image naming a Camera Picture, so it is asked
    /// for again once the pictures are drawn.
    fn world_names_pictures(&self) -> bool {
        false
    }
}

/// How important a console line is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    Info,
    Error,
}

/// One line in the editor console: script output and play-mode messages.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ConsoleLine {
    pub level: Level,
    /// The line in English, as agents and the command line read it.
    pub text: String,
    /// The line as the engine worded it, for a front end to show in its own language; `None` for
    /// what others wrote (scripts, the physics library).
    #[serde(skip)]
    pub message: Option<bayleaf_core::message::Message>,
}

/// Console lines kept; older ones are dropped.
const CONSOLE_LIMIT: usize = 2000;

impl Session {
    /// True while play mode runs (also when paused).
    pub fn is_playing(&self) -> bool {
        self.play.is_some()
    }

    pub fn is_paused(&self) -> bool {
        self.play.as_ref().is_some_and(|p| p.paused)
    }

    /// Seconds of simulated time since play mode started.
    pub fn play_time(&self) -> f64 {
        self.play.as_ref().map_or(0.0, |p| p.time)
    }

    /// Keys held down this frame, by name (see `docs/script-abi.md`).
    pub fn set_keys(&mut self, keys: std::collections::HashSet<String>) {
        if self.input.keys != keys {
            self.input = std::sync::Arc::new(bayleaf_script::Input { keys, ..(*self.input).clone() });
        }
    }

    /// The pointer over the game view (-1..1, +Y up; `None` outside it) and the mouse buttons held
    /// (bit 0 left, 1 right, 2 middle), as scripts see them.
    pub fn set_pointer(&mut self, pointer: Option<[f32; 2]>, buttons: u8) {
        if self.input.pointer != pointer || self.input.buttons != buttons {
            self.input = std::sync::Arc::new(bayleaf_script::Input { pointer, buttons, ..(*self.input).clone() });
        }
    }

    /// Adds mouse wheel notches turned over the game view (+up), for the next step: each step takes
    /// what was turned since the one before.
    pub fn add_wheel(&mut self, notches: f32) {
        if notches.is_finite() {
            self.wheel = (self.wheel + notches).clamp(-100.0, 100.0);
        }
    }

    /// Adds the mouse's own motion (about pixels, +Y up) over a game view `view` points wide and
    /// high, for the next step: each step takes what moved since the one before. Give it while the
    /// pointer is over the view or locked.
    pub fn add_mouse_motion(&mut self, moved: [f32; 2], view: [f32; 2]) {
        if !(moved.iter().chain(&view).all(|v| v.is_finite()) && view.iter().all(|v| *v >= 1.0)) {
            return;
        }
        let (raw, across) = &mut self.mouse_moved;
        for axis in 0..2 {
            raw[axis] = (raw[axis] + moved[axis]).clamp(-100_000.0, 100_000.0);
            across[axis] = (across[axis] + moved[axis] * 2.0 / view[axis]).clamp(-1_000.0, 1_000.0);
        }
    }

    /// Whether the game asked to lock the pointer (hide and hold it) and has not been freed since.
    /// The editor and the player hold it while their game view may; Esc frees it.
    pub fn pointer_lock_wanted(&self) -> bool {
        self.play.as_ref().is_some_and(|p| p.pointer_lock)
    }

    /// Frees a pointer the game locked (Esc): the game reads it as free from the next step, and
    /// has to ask again to lock it.
    pub fn release_pointer_lock(&mut self) {
        if let Some(play) = self.play.as_mut() {
            play.pointer_lock = false;
        }
        self.set_pointer_locked(false);
    }

    /// Whether the pointer is locked to the game now, as scripts read it from the next step.
    pub fn set_pointer_locked(&mut self, locked: bool) {
        if self.input.pointer_locked != locked {
            self.input = std::sync::Arc::new(bayleaf_script::Input { pointer_locked: locked, ..(*self.input).clone() });
        }
    }

    /// Whether the pointer is over an interface element that takes it; its mouse buttons then
    /// reach the interface, not the scripts.
    pub fn set_pointer_over_interface(&mut self, over: bool) {
        if self.input.over_interface != over {
            self.input = std::sync::Arc::new(bayleaf_script::Input { over_interface: over, ..(*self.input).clone() });
        }
    }

    /// Plays sounds on the output device in play mode, from the next start. The editor and the
    /// player turn it on; the CLI, agents and tests leave it off, and sounds play silently, in time.
    pub fn set_sound(&mut self, on: bool) {
        self.sound = on;
    }

    /// Lets sound play where the system holds it back until the game is used: a browser plays a
    /// page's sound only after a click or a key, so the web player calls this on each.
    pub fn resume_sound(&mut self) {
        #[cfg(feature = "audio")]
        if let Some(audio) = self.play.as_ref().and_then(|p| p.audio.as_ref()) {
            audio.resume();
        }
    }

    /// Scripts built into this program (a game exported in native mode), each standing for the
    /// module at its path in the game (`scripts/mover.wasm`). Play mode runs them, from its next
    /// start, as machine code with no sandbox.
    pub fn set_native_scripts(&mut self, natives: Vec<(PathBuf, bayleaf_script::NativeScript)>) {
        self.native_scripts = natives;
    }

    /// Fingers on a game view `view` points wide and high (positions in points from its top left
    /// corner), for the next step: each step takes what was reported since the one before and
    /// tells the gestures. Reports beyond a few hundred a step are left out.
    pub fn add_touch_events(&mut self, events: &[bayleaf_script::touch::TouchEvent], view: [f32; 2]) {
        use bayleaf_script::touch::Phase;
        if view.iter().all(|v| v.is_finite() && *v >= 1.0) {
            self.touch_view = view;
        }
        for event in events {
            if self.touch_events.len() >= 512 || !event.position.iter().all(|v| v.is_finite()) {
                break;
            }
            match event.phase {
                Phase::Start | Phase::Move if self.touch_down.len() < bayleaf_script::touch::MAX_TOUCHES || self.touch_down.contains_key(&event.finger) => {
                    self.touch_down.insert(event.finger, event.position);
                }
                Phase::Start | Phase::Move => continue,
                Phase::End | Phase::Cancel => {
                    self.touch_down.remove(&event.finger);
                }
            }
            self.touch_device = true;
            // Gestures are told only while the game plays.
            if self.play.is_some() {
                self.touch_events.push(*event);
            }
        }
    }

    /// The fingers down on the game view as reported, by the window's number for each.
    pub fn touches_down(&self) -> &std::collections::BTreeMap<u64, [f32; 2]> {
        &self.touch_down
    }

    /// Whether the game runs on a touch device: a finger touched it in this session, or the
    /// program said so ([`Session::set_touch_device`]). On-screen controls shown on touch devices
    /// show then.
    pub fn touch_device(&self) -> bool {
        self.touch_device
    }

    /// Says the system has a touch screen (the web player asks the browser).
    pub fn set_touch_device(&mut self, touch: bool) {
        self.touch_device = touch;
    }

    /// How touch and the mouse stand in for each other: the project's Input Map's settings while
    /// the game plays, else the usual ones.
    pub fn touch_settings(&self) -> bayleaf_script::touch::TouchSettings {
        self.play.as_ref().and_then(|p| p.host.with_input(|set| set.project.as_ref().map(|s| s.maps().touch()))).unwrap_or_default()
    }

    /// The on-screen controls (interface sticks and buttons) as the player holds them, by element
    /// name, as scripts and `screen:` bindings read them.
    pub fn set_screen_controls(&mut self, screen: std::collections::BTreeMap<String, bayleaf_script::ScreenControl>) {
        if self.input.screen != screen {
            self.input = std::sync::Arc::new(bayleaf_script::Input { screen, ..(*self.input).clone() });
        }
    }

    /// The on-screen controls as last set, by element name.
    pub fn screen_controls(&self) -> &std::collections::BTreeMap<String, bayleaf_script::ScreenControl> {
        &self.input.screen
    }

    /// Whether the connected gamepad can vibrate here (the program asks the system).
    pub fn set_pad_vibrates(&mut self, vibrates: bool) {
        if self.input.pad_vibrates != vibrates {
            self.input = std::sync::Arc::new(bayleaf_script::Input { pad_vibrates: vibrates, ..(*self.input).clone() });
        }
    }

    /// The vibration the game asked for since this was last asked, for the program to play on the
    /// gamepad.
    pub fn take_vibration(&mut self) -> Option<play::Vibration> {
        self.play.as_mut().and_then(|p| p.vibration_wanted.take())
    }

    /// The gamepad scripts see (`None`: none connected). Axes are clamped to their ranges.
    pub fn set_pad(&mut self, pad: Option<bayleaf_script::Pad>) {
        let pad = pad.map(|mut p| {
            for (i, a) in p.axes.iter_mut().enumerate() {
                let low = if i < 4 { -1.0 } else { 0.0 };
                *a = if a.is_finite() { a.clamp(low, 1.0) } else { 0.0 };
            }
            p
        });
        if self.input.pad != pad {
            self.input = std::sync::Arc::new(bayleaf_script::Input { pad, ..(*self.input).clone() });
        }
    }

    /// Keys the scripts currently see as held.
    pub fn held_keys(&self) -> &std::collections::HashSet<String> {
        &self.input.keys
    }

    /// Whether play mode loads visual scripts with trace points, so the Graph panel and
    /// `script.debug.*` can watch them (on unless turned off). A program that only runs games
    /// (the player) turns it off, and its scripts then carry none.
    pub fn set_script_tracing(&mut self, on: bool) {
        self.plain_scripts = !on;
    }

    /// The images and models a view keeps in memory while the game plays, for the profiler and
    /// `pack.status`; the last view to say is the one counted. Does nothing outside play mode.
    pub fn report_kept(&mut self, kept: Vec<pack_play::Kept>) {
        if let Some(play) = self.play.as_mut() {
            play.kept = kept;
        }
    }

    /// After a view drew a frame of the playing game from `cache`: now and then lets go of the
    /// images and models past the project's memory budgets or whose pack is unloaded, and says
    /// what the cache keeps ([`Session::report_kept`]). What the frame just drew stays. Does nothing
    /// outside play mode.
    pub fn keep_within_budgets(&mut self, cache: &mut bayleaf_render::assets::AssetCache) {
        if self.play.is_none() {
            return;
        }
        // Checking every kept file each frame would cost more than it saves.
        if cache.frame().is_multiple_of(TRIM_EVERY_FRAMES) {
            self.trim_kept(cache);
        }
        cache.next_frame();
    }

    /// Lets go now of the images and models in `cache` past the project's memory budgets (those
    /// asked for longest ago first, but none the frame being drawn asked for) or whose pack is
    /// unloaded, and says what it keeps. Does nothing outside play mode.
    pub(crate) fn trim_kept(&mut self, cache: &mut bayleaf_render::assets::AssetCache) {
        let Some(budgets) = self.memory_budgets() else { return };
        let bytes = project_cmds::MemoryBudgets::bytes;
        cache.trim(bytes(budgets.images), bytes(budgets.models));
        let kept = cache.kept().into_iter().map(|k| pack_play::Kept { path: k.path, kind: k.kind, bytes: k.bytes }).collect();
        self.report_kept(kept);
    }

    /// What the playing game keeps in memory, by content pack; empty outside play mode.
    pub fn memory_by_pack(&self) -> Vec<pack_play::PackMemory> {
        pack_play::memory(self)
    }

    /// How much of the files it read the playing game keeps (`settings.game.memory`), while it plays.
    pub fn memory_budgets(&self) -> Option<project_cmds::MemoryBudgets> {
        self.play.as_ref().map(|p| p.memory)
    }

    /// Whether Play reads only what the content packs loaded hold, as the exported game does
    /// (`play.packsAsExported`).
    pub fn packs_as_exported(&self) -> bool {
        self.packs_as_exported
    }

    /// Advances play mode by `dt` seconds unless it is paused. Does nothing outside play mode.
    pub fn tick(&mut self, dt: f32) {
        if self.play.as_ref().is_some_and(|p| !p.paused) {
            play::step(self, dt);
        }
    }

    pub fn console(&self) -> &[ConsoleLine] {
        &self.console
    }

    pub fn clear_console(&mut self) {
        self.console.clear();
    }

    /// Adds a line to the console.
    pub fn log_line(&mut self, level: Level, text: String) {
        self.log(level, text);
    }

    fn log(&mut self, level: Level, text: String) {
        self.push_line(ConsoleLine { level, text, message: None });
    }

    /// Writes a line the engine words itself to the console (see [`ConsoleLine::message`]).
    pub(crate) fn say(&mut self, level: Level, message: bayleaf_core::message::Message) {
        self.push_line(ConsoleLine { level, text: message.to_string(), message: Some(message) });
    }

    fn push_line(&mut self, line: ConsoleLine) {
        self.console.push(line);
        if self.console.len() > CONSOLE_LIMIT {
            let excess = self.console.len() - CONSOLE_LIMIT;
            self.console.drain(..excess);
        }
    }

    /// Lets `scene.render` draw the game's interfaces (see [`InterfacePainter`]).
    pub fn set_interface_painter(&mut self, painter: Box<dyn InterfacePainter>) {
        self.interface_painter = Some(painter);
    }

    /// Limits file access to the given folders (automation), or lifts the limit with `None`.
    pub fn set_confinement(&mut self, confinement: Option<confine::Confinement>) {
        self.confinement = confinement;
    }

    /// The path a command may use for `access`: unchanged without confinement, resolved and checked with it.
    fn allowed(&self, path: &Path, access: confine::Access) -> Result<PathBuf, CommandError> {
        match &self.confinement {
            Some(confinement) => confinement.check(path, access).map_err(CommandError::Failed),
            None => Ok(path.to_path_buf()),
        }
    }

    /// The path a command's `path` param names for `access`: a relative one from the project folder
    /// (or the scene's, as [`Session::script_dir`] says), resolved and checked as [`Session::allowed`] does.
    fn allowed_in_project(&self, path: &Path, access: confine::Access) -> Result<PathBuf, CommandError> {
        self.allowed(&self.script_dir().join(path), access)
    }

    /// The folder that paths in the scene (script modules, materials) start from: the project
    /// folder, or the scene's own folder when it belongs to no project.
    pub fn script_dir(&self) -> PathBuf {
        if let Some(dir) = &self.project_dir {
            return dir.clone();
        }
        self.scene_path.as_deref().and_then(Path::parent).map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    }

    /// The project folder the open scene belongs to: the nearest folder above it with a `.bproject`
    /// file; for a new scene not saved yet, the project that was open.
    pub fn project_dir(&self) -> Option<&Path> {
        self.project_dir.as_deref()
    }

    /// The scene's file. A file gives the project (and its modules); a new scene without one stays
    /// in the project that was open, so its paths still start at the project folder.
    fn set_scene_path(&mut self, path: Option<PathBuf>) {
        let path = path.map(from_working_folder);
        if path.is_some() {
            self.project_dir = path.as_deref().and_then(project_cmds::project_dir_of);
            self.modules = modules::listed_in(self.project_dir.as_deref());
        }
        self.scene_path = path;
        plugins::follow(self);
    }
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// The open project's plugins.
    pub fn plugins(&self) -> &plugins::Plugins {
        &self.plugins
    }

    /// File the scene was opened from or last saved to.
    pub fn scene_path(&self) -> Option<&Path> {
        self.scene_path.as_deref()
    }

    /// True when the scene has changes that are not saved.
    pub fn profiler(&self) -> &profiler::Profiler {
        &self.profiler
    }

    /// What a view drew for the frame just stepped, while the game plays and the profiler records.
    pub fn profile_drawn(&mut self, stats: profiler::DrawnStats) {
        if self.is_playing() {
            self.profiler.add_drawn(stats);
        }
    }

    /// The Game view drew a frame at `at` (wall seconds): for the Frame Readout while it shows.
    pub fn profile_shown(&mut self, at: f64, stats: profiler::DrawnStats) {
        self.profiler.frame_shown(at, stats);
    }

    /// The prefabs open on their own (`prefab.open`), outermost first, by their paths in the
    /// project; empty while the scene itself is edited.
    pub fn open_prefabs(&self) -> Vec<String> {
        self.prefab_edits.iter().map(|e| e.source.clone()).collect()
    }

    /// The scenes the editor holds, each with whether it has unsaved changes and its undo and redo
    /// steps: the open one and those underneath open prefabs.
    fn scenes_held(&mut self) -> Vec<(&mut Scene, &mut bool, &mut Vec<HistoryStep>, &mut Vec<HistoryStep>)> {
        let mut held = vec![(&mut self.scene, &mut self.dirty, &mut self.undo, &mut self.redo)];
        held.extend(self.prefab_edits.iter_mut().map(prefab_cmds::PrefabEdit::underneath));
        held
    }

    /// Whether the pack names the scenes the editor holds list may change with `change` (to rename
    /// or drop a pack): each changed list is checked, and nothing changes.
    pub(crate) fn check_listed_packs(&self, change: &dyn Fn(&mut Vec<String>)) -> Result<(), CommandError> {
        let held = std::iter::once(&self.scene).chain(self.prefab_edits.iter().map(prefab_cmds::PrefabEdit::scene));
        for scene in held {
            if let Some(settings) = changed_packs(scene, change) {
                settings.validate().map_err(CommandError::BadParams)?;
            }
        }
        Ok(())
    }

    /// Changes the pack names the scenes the editor holds list with `change` (to rename or drop a
    /// pack): the open scene, those underneath open prefabs, and their undo and redo steps, so
    /// going back a step does not bring an old name back. A scene that changes has unsaved changes.
    pub(crate) fn change_listed_packs(&mut self, change: &dyn Fn(&mut Vec<String>)) -> Result<(), CommandError> {
        for (scene, dirty, undo, redo) in self.scenes_held() {
            if let Some(settings) = changed_packs(scene, change) {
                scene.set_settings(settings)?;
                *dirty = true;
            }
            scene.change_recorded_settings(&mut |settings| change(&mut settings.packs));
            for step in undo.iter_mut().chain(redo.iter_mut()) {
                step.before.change_listed_packs(change);
            }
        }
        Ok(())
    }

    /// Refuses a command that needs the scene itself while a prefab is open.
    fn no_prefab_open(&self, what: &str) -> Result<(), CommandError> {
        match self.prefab_edits.last() {
            Some(edit) => Err(CommandError::Said(crate::msg!(
                "{what}: the prefab {source} is open; save it and go back first (prefab.close)",
                what = what,
                source = edit.source
            ))),
            None => Ok(()),
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Ids of the commands that can be undone, oldest first.
    pub fn history(&self) -> Vec<&str> {
        self.undo.iter().map(|s| s.command.as_str()).collect()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Opens `scene` in place of the current one, read from `path` as `disk` says it held it.
    /// Prefab copies update from their files; the problems with files that cannot be read are
    /// returned.
    fn replace_scene(&mut self, scene: Scene, path: Option<PathBuf>, disk: Option<bayleaf_core::files::OnDisk>) -> Vec<String> {
        // Another scene, or a new one, starts with nothing hidden in the Scene view; the same file
        // read again keeps what is hidden.
        if path.is_none() || path != self.scene_path {
            self.take_hidden_in_scene_view();
        }
        self.scene = scene;
        self.scene_disk = disk;
        // Its height maps are read again from their files, as are the files plugins kept.
        self.terrain.clear();
        plugins::held::drop_all(self);
        #[cfg(feature = "terrain")]
        self.forget(|s| matches!(s, Snapshot::Terrain(..)));
        self.set_scene_path(path);
        let mut problems = prefab_cmds::refresh_all(self);
        self.dirty = false;
        // An older scene's Environment moves into a lighting asset; the scene is then changed.
        if let Some((level, message, changed)) = lighting_cmds::move_environment(self) {
            self.dirty = changed;
            self.log(level, message.clone());
            problems.push(message);
        }
        // An older bake named from the scene's folder is pointed at its file; the scene is then changed.
        for message in bake_cmds::mend_names(self) {
            self.dirty = true;
            problems.push(message.to_string());
            self.say(Level::Info, message);
        }
        self.forget(|s| matches!(s, Snapshot::Scene(_)));
        if !self.dirty {
            self.mark_saved(Doc::Scene);
        }
        problems
    }

    /// Drops the undo and redo steps `which` selects.
    fn forget(&mut self, which: impl Fn(&Snapshot) -> bool) {
        let gone: Vec<Doc> = self.undo.iter().chain(&self.redo).filter(|s| which(&s.before)).map(|s| s.before.doc()).collect();
        self.undo.retain(|s| !which(&s.before));
        self.redo.retain(|s| !which(&s.before));
        // What those steps did can no longer be taken back, so no undo reaches a saved state
        // before them.
        for doc in gone {
            let fresh = self.fresh_serial();
            self.floors.insert(doc, fresh);
        }
    }

    /// A serial no undo step had before.
    fn fresh_serial(&mut self) -> u64 {
        self.serials += 1;
        self.serials
    }

    /// Where `doc` stands in the history: the serial of the newest of its steps that applies
    /// (also those of the scene underneath an open prefab, for graphs and timelines).
    fn position(&self, doc: Doc) -> u64 {
        let underneath = self.prefab_edits.iter().rev().filter(|_| doc != Doc::Scene).flat_map(|e| e.undo_steps().iter().rev());
        self.undo
            .iter()
            .rev()
            .chain(underneath)
            .find(|s| s.before.doc() == doc)
            .map(|s| s.serial)
            .unwrap_or_else(|| self.floors.get(&doc).copied().unwrap_or(0))
    }

    /// `doc` was saved (or opened from its file) as it now is.
    pub(crate) fn mark_saved(&mut self, doc: Doc) {
        self.saved.insert(doc, self.position(doc));
    }

    /// After undo or redo of a step of `doc`: it has no unsaved changes when it is back where it
    /// was saved.
    fn settle(&mut self, doc: Doc) {
        if self.saved.get(&doc).copied().unwrap_or(0) != self.position(doc) {
            return;
        }
        match doc {
            Doc::Scene => self.dirty = false,
            Doc::Graph(id) => {
                if let Some(graph) = self.graph.as_mut().filter(|g| g.id == id) {
                    graph.dirty = false;
                }
            }
            Doc::Timeline => {
                if let Some(timeline) = self.timeline.as_mut() {
                    timeline.dirty = false;
                }
            }
            Doc::Files => {}
        }
    }

    /// A [`Mutates::File`] command is about to write the file at `path` (a full path the
    /// confinement allowed): what it holds now goes into the command's undo step. The first note
    /// of a file in a command counts.
    pub(crate) fn wrote_file(&mut self, path: &Path) {
        if self.file_writes.iter().any(|(p, _)| p == path) {
            return;
        }
        let before = if bayleaf_core::files::is_file(path) { bayleaf_core::files::read(path).ok() } else { None };
        self.file_writes.push((path.to_path_buf(), before));
    }

    /// The scene's saved point and floor, swapped with those of a prefab opened or closed on its
    /// own (`prefab.open`, `prefab.close`): its undo steps go with it.
    pub(crate) fn swap_scene_points(&mut self, points: (Option<u64>, Option<u64>)) -> (Option<u64>, Option<u64>) {
        let old = (self.saved.remove(&Doc::Scene), self.floors.remove(&Doc::Scene));
        if let Some(saved) = points.0 {
            self.saved.insert(Doc::Scene, saved);
        }
        if let Some(floor) = points.1 {
            self.floors.insert(Doc::Scene, floor);
        }
        old
    }

    /// Drops the oldest undo steps beyond [`MAX_UNDO_STEPS`] or [`UNDO_BUDGET_BYTES`]. The newest
    /// step always stays, so the last change can be undone however big the scene is.
    fn trim_history(&mut self) {
        let mut total: usize = self.undo.iter().chain(&self.redo).map(HistoryStep::len).sum();
        let mut drop = 0;
        while self.undo.len() - drop > 1 && (self.undo.len() - drop > MAX_UNDO_STEPS || total > UNDO_BUDGET_BYTES) {
            total -= self.undo[drop].len();
            drop += 1;
        }
        // The dropped steps stay done: each document's newest of them is where undo stops.
        for step in self.undo.drain(..drop) {
            self.floors.insert(step.before.doc(), step.serial);
        }
    }

    /// Bytes the undo and redo steps keep.
    pub fn history_bytes(&self) -> usize {
        self.undo.iter().chain(&self.redo).map(HistoryStep::len).sum()
    }

    /// Files what the scene changed since the last command (outside the history: prefab copies
    /// following their files, moved files mended, a pose shown) into the history: into the newest
    /// scene step to undo and the next to redo, so each scene step takes the scene from exactly the
    /// state the one before left. Changes that came to nothing are dropped. Then records afresh.
    fn file_scene_changes(&mut self) {
        if let Some(changes) = self.scene.take_changes()
            && !changes.is_empty()
            && !self.scene.unchanged_since(&changes)
        {
            for steps in [&mut self.undo, &mut self.redo] {
                if let Some(Snapshot::Scene(step)) = steps.iter_mut().rev().map(|s| &mut s.before).find(|b| matches!(b, Snapshot::Scene(_))) {
                    add_changes(step, changes.clone());
                }
            }
            self.trim_history();
        }
        self.follow_scene();
    }

    /// Makes what a scene command changed an undo step, or part of the step it merges into. A
    /// command that put another scene in place of the open one would leave nothing to undo it by,
    /// so the scene steps before it go; none does when it succeeds (two put the same scene back
    /// when they fail).
    fn record_scene_step(&mut self, id: &str, merges: bool, merge_key: Option<&str>) {
        let Some(changes) = self.scene.take_changes() else {
            self.forget(|s| matches!(s, Snapshot::Scene(_)));
            self.follow_scene();
            return;
        };
        let serial = self.fresh_serial();
        match self.undo.last_mut() {
            Some(HistoryStep { before: Snapshot::Scene(step), serial: at, .. }) if merges => {
                add_changes(step, changes);
                *at = serial;
            }
            // Merged into a step of another document: it goes back with the scene step before.
            _ if merges => {
                if let Some(HistoryStep { before: Snapshot::Scene(step), serial: at, .. }) =
                    self.undo.iter_mut().rev().find(|s| matches!(s.before, Snapshot::Scene(_)))
                {
                    add_changes(step, changes);
                    *at = serial;
                }
            }
            _ => self.undo.push(HistoryStep::new(id, Snapshot::Scene(vec![changes]), merge_key, serial)),
        }
        self.trim_history();
        self.follow_scene();
    }

    /// Joins the files the command's plugin wrote to the scene step its changes went into (a
    /// merged edit keeps the first copy of a file), so undo puts them back with it. A play-mode
    /// command keeps none.
    fn keep_written_files(&mut self) {
        let written = std::mem::take(&mut self.plugins.written);
        let kept = std::mem::take(&mut self.plugins.unsaved_before);
        if (written.is_empty() && kept.is_empty()) || self.is_playing() {
            return;
        }
        plugins::held::keep_for_prefab(self, &kept);
        let Some(step) = self.undo.iter_mut().rev().find(|s| matches!(s.before, Snapshot::Scene(_))) else { return };
        for (path, before) in written {
            if !step.files.iter().any(|(p, _)| *p == path) {
                step.files.push((path, before));
            }
        }
        // A stroke's later calls add only the files they keep for the first time.
        for (path, before, _) in kept {
            if !step.kept.iter().any(|(p, _)| *p == path) {
                step.kept.push((path, before));
            }
        }
        self.trim_history();
    }

    /// Makes the files a [`Mutates::File`] command wrote an undo step, or part of the step with
    /// the same `merge_key` before it (which keeps the first copy of each file). A failed command's
    /// files are put back as they were; files it left as they were, and play mode, make no step.
    fn record_file_step(&mut self, id: &str, succeeded: bool, merge_key: Option<&str>) {
        let written = std::mem::take(&mut self.file_writes);
        if !succeeded {
            for (path, before) in written.into_iter().rev() {
                if let Err(why) = put_file_back(&path, before.as_deref()) {
                    self.log(Level::Error, why);
                }
            }
            return;
        }
        let now = |path: &Path| if bayleaf_core::files::is_file(path) { bayleaf_core::files::read(path).ok() } else { None };
        let changed: Vec<(PathBuf, Option<Vec<u8>>)> = written.into_iter().filter(|(path, before)| now(path) != *before).collect();
        if changed.is_empty() || self.is_playing() {
            return;
        }
        self.redo.clear();
        let serial = self.fresh_serial();
        match self.undo.last_mut() {
            Some(HistoryStep { before: Snapshot::Files(files), merge_key: key, serial: at, .. }) if merge_key.is_some() && key.as_deref() == merge_key => {
                for (path, before) in changed {
                    if !files.iter().any(|(p, _)| *p == path) {
                        files.push((path, before));
                    }
                }
                *at = serial;
            }
            _ => self.undo.push(HistoryStep::new(id, Snapshot::Files(changed), merge_key, serial)),
        }
        self.trim_history();
    }

    /// The scene records what changes it outside play mode; play mode's changes are thrown away
    /// on stop, so they are not recorded.
    fn follow_scene(&mut self) {
        if self.is_playing() {
            self.scene.take_changes();
        } else {
            self.scene.record_changes();
        }
    }

    /// The graph the `graph.*` commands work on: the open graph last used.
    pub fn graph(&self) -> Option<&GraphDoc> {
        self.graph.as_ref()
    }

    /// Every open graph, by id (the order they were opened in).
    pub fn graphs(&self) -> Vec<&GraphDoc> {
        let mut all: Vec<&GraphDoc> = self.graph.iter().chain(&self.other_graphs).collect();
        all.sort_by_key(|g| g.id);
        all
    }

    /// The open graph with `id`.
    pub fn graph_by_id(&self, id: u64) -> Option<&GraphDoc> {
        self.graph.iter().chain(&self.other_graphs).find(|g| g.id == id)
    }

    /// Makes the open graph `id` the one the `graph.*` commands work on.
    pub(crate) fn activate_graph(&mut self, id: u64) -> Result<(), CommandError> {
        if self.graph.as_ref().is_some_and(|g| g.id == id) {
            return Ok(());
        }
        let at = self.other_graphs.iter().position(|g| g.id == id).ok_or_else(|| CommandError::BadParams(format!("no open graph has id {id}")))?;
        let chosen = self.other_graphs.remove(at);
        if let Some(previous) = self.graph.replace(chosen) {
            self.other_graphs.push(previous);
        }
        Ok(())
    }

    /// Opens `doc` as a new graph, the one the commands work on; returns its id.
    pub(crate) fn add_graph(&mut self, mut doc: GraphDoc) -> u64 {
        self.next_graph_id += 1;
        doc.id = self.next_graph_id;
        if let Some(previous) = self.graph.replace(doc) {
            self.other_graphs.push(previous);
        }
        self.next_graph_id
    }

    /// Closes the graph the commands work on, with its undo steps; the one opened last before it
    /// takes its place.
    pub(crate) fn close_graph(&mut self) {
        let Some(closed) = self.graph.take() else { return };
        self.forget(|s| matches!(s, Snapshot::Graph(id, _) if *id == closed.id));
        if let Some(last) = self.other_graphs.iter().enumerate().max_by_key(|(_, g)| g.id).map(|(i, _)| i) {
            self.graph = Some(self.other_graphs.remove(last));
        }
    }

    /// A material library that shows the open material graphs as they are, before they are saved.
    pub fn material_library(&self) -> bayleaf_render::MaterialLibrary {
        let mut library = bayleaf_render::MaterialLibrary::new();
        library.set_lives(self.live_materials());
        library
    }

    /// The open material graphs that have a file, to draw instead of it while they are edited.
    pub fn live_materials(&self) -> Vec<(&Path, &bayleaf_graph::Graph)> {
        self.graph
            .iter()
            .chain(&self.other_graphs)
            .filter(|d| d.graph.domain == bayleaf_render::material::CATALOG.domain)
            .filter_map(|d| d.path.as_deref().map(|p| (p, &d.graph)))
            .collect()
    }
}

pub(crate) type RunFn = fn(&mut Session, &Value) -> Result<Value, CommandError>;
pub(crate) type EnabledFn = fn(&Session) -> Result<(), Message>;

/// What a front end has to ask the user for before running a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Prompt {
    /// Params can be null.
    None,
    /// `{"path"}` of an existing scene file.
    OpenScene,
    /// `{"path"}` to write a scene file to.
    SaveScene,
    /// `{"id"}` of the selected object.
    SelectedObject,
    /// `{"path"}` of a new, empty project folder.
    NewProject,
    /// `{"path"}` of a `.bproject` file.
    OpenProject,
    /// `{"folder"}`: a folder to write into.
    Folder,
    /// The front end shows a window of its own for the command's choices (Export Game).
    Dialog,
    /// A form of named values, sent as an object of them.
    Fields(&'static [PromptField]),
}

/// One value a [`Prompt::Fields`] form asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptField {
    /// The params key.
    pub name: &'static str,
    /// English label. It is the translation key.
    pub label: &'static str,
    /// What the form starts with.
    pub default: &'static str,
    /// Sent as a number rather than text.
    pub number: bool,
}

/// One registered command.
pub struct CommandSpec {
    /// Dotted id with camelCase segments, e.g. `scene.object.create`.
    pub id: &'static str,
    /// English label. It is the translation key.
    pub label: &'static str,
    /// Menu path, empty when the command has no menu entry.
    pub menu: &'static str,
    /// Default shortcut such as `Ctrl+Shift+S`, empty for none.
    pub shortcut: &'static str,
    /// Human-readable description of the params object.
    pub params: &'static str,
    pub prompt: Prompt,
    /// What the command changes; changes record one undo step.
    pub mutates: Mutates,
    pub enabled: EnabledFn,
    pub run: RunFn,
}

/// One row of `engine.commands`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub menu: &'static str,
    pub shortcut: &'static str,
    pub params: &'static str,
    pub prompt: Prompt,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled_reason: Option<String>,
    /// Why it is disabled, as the engine worded it, for a front end to show in its own language.
    #[serde(skip)]
    pub disabled_message: Option<Message>,
}

/// Registry of every command the engine knows.
pub struct CommandRegistry {
    commands: Vec<CommandSpec>,
}

impl CommandRegistry {
    /// Registry with the built-in commands.
    pub fn with_builtins() -> Self {
        // Node kinds the modules add are in their graph domains before any command runs.
        graph_cmds::register_kinds();
        let mut commands = builtin::commands();
        commands.extend(scene_cmds::commands());
        commands.extend(disk_changes::commands());
        commands.extend(placing::commands());
        commands.extend(play::commands());
        commands.extend(play_lighting::commands());
        commands.extend(save_games::commands());
        commands.extend(sound::commands());
        commands.extend(sound_groups::commands());
        commands.extend(stream::commands());
        commands.extend(export::commands());
        commands.extend(lighting_cmds::commands());
        commands.extend(bake_cmds::commands());
        commands.extend(reflection_cmds::commands());
        commands.extend(picture_cmds::commands());
        commands.extend(navigation::commands());
        commands.extend(data_cmds::commands());
        commands.extend(game_text::commands());
        commands.extend(language_files::commands());
        commands.extend(enum_cmds::commands());
        commands.extend(profiler::commands());
        commands.extend(graph_cmds::commands());
        commands.extend(graph_drop::commands());
        commands.extend(script_debug::commands());
        commands.extend(project_cmds::commands());
        commands.extend(prefab_cmds::commands());
        commands.extend(merge_cmds::commands());
        commands.extend(code_scripts::commands());
        commands.extend(asset_info::commands());
        commands.extend(uses::commands());
        commands.extend(usages::commands());
        commands.extend(outside_files::commands());
        commands.extend(packs::commands());
        commands.extend(installed::commands());
        commands.extend(pack_play::commands());
        commands.extend(folder_styles::commands());
        commands.extend(asset_cmds::commands());
        commands.extend(material_props::commands());
        commands.extend(import::commands());
        commands.extend(font_cmds::commands());
        commands.extend(interface::commands());
        commands.extend(input_cmds::commands());
        commands.extend(timeline_cmds::commands());
        commands.extend(timeline_play::commands());
        commands.extend(cutscene_play::commands());
        commands.extend(cutscene_cmds::commands());
        commands.extend(tile_cmds::commands());
        commands.extend(sequence_cmds::commands());
        commands.extend(animation::commands());
        commands.extend(limbs::commands());
        commands.extend(behaviour::commands());
        commands.extend(modules::commands());
        commands.extend(layers::commands());
        commands.extend(active::commands());
        commands.extend(scene_view_hidden::commands());
        commands.extend(terrain_cmds::commands());
        commands.extend(spline_cmds::commands());
        commands.extend(drawings::commands());
        commands.extend(plugins::commands());
        Self { commands }
    }

    pub fn get(&self, id: &str) -> Option<&CommandSpec> {
        self.commands.iter().find(|c| c.id == id)
    }

    pub fn list(&self, session: &Session) -> Vec<CommandInfo> {
        let mut list: Vec<CommandInfo> = self
            .commands
            .iter()
            .map(|c| {
                let state = modules::command_allowed(session, c.id).and_then(|()| (c.enabled)(session));
                CommandInfo {
                    id: c.id,
                    label: c.label,
                    menu: c.menu,
                    shortcut: c.shortcut,
                    params: c.params,
                    prompt: c.prompt,
                    enabled: state.is_ok(),
                    disabled_reason: state.as_ref().err().map(ToString::to_string),
                    disabled_message: state.err(),
                }
            })
            .collect();
        // The commands of the project's plugins that run, after the engine's own.
        list.extend(plugins::command_infos(session).into_iter().filter(|c| self.get(c.id).is_none()));
        list
    }

    /// Runs `id` with `params`, which must be a JSON object or null.
    pub fn execute(&self, session: &mut Session, id: &str, params: &Value) -> Result<Value, CommandError> {
        self.execute_merging(session, id, params, None)
    }

    /// Like [`Self::execute`], but consecutive mutating runs with the same `merge_key` share one
    /// undo step. The editor uses this while a value is being dragged or typed.
    pub fn execute_merging(&self, session: &mut Session, id: &str, params: &Value, merge_key: Option<&str>) -> Result<Value, CommandError> {
        let result = self.run_merging(session, id, params, merge_key);
        // What plugins draw and collide with follows what the command changed.
        plugins::geometry::follow(session);
        result
    }

    fn run_merging(&self, session: &mut Session, id: &str, params: &Value, merge_key: Option<&str>) -> Result<Value, CommandError> {
        if !(params.is_object() || params.is_null()) {
            return Err(CommandError::ParamsNotObject);
        }
        // While recording, edits of the posed parts become keys.
        let id = if timeline_cmds::redirect(session, id, params) { "timeline.key.record" } else { id };
        // A command of the project's plugins, where the engine has none by that id.
        let plugin_spec;
        let spec = match self.get(id) {
            Some(spec) => spec,
            None => {
                plugin_spec = plugins::spec(session, id)?;
                &plugin_spec
            }
        };
        // A change of the game's text shows on Text Labels at once, not at the next reading.
        if id.starts_with("text.") || id.starts_with("asset.") {
            session.forget_editor_text();
        }
        // The timeline's pose is only shown: it goes before anything else sees or saves the scene.
        timeline_cmds::before_command(session, id);
        modules::command_allowed(session, id).and_then(|()| (spec.enabled)(session)).map_err(|reason| CommandError::Disabled { id: id.to_owned(), reason })?;
        session.file_scene_changes();
        session.plugins.written.clear();
        session.plugins.unsaved_before.clear();
        let before = match spec.mutates {
            // What a plugin wrote in a command that is no undo step stays written.
            Mutates::No => {
                let result = (spec.run)(session, params);
                session.plugins.written.clear();
                session.plugins.unsaved_before.clear();
                session.follow_scene();
                return result;
            }
            // The scene records what the command changes (also in play mode, to undo a failure).
            Mutates::Scene => {
                session.scene.record_changes();
                Snapshot::Scene(Vec::new())
            }
            Mutates::Graph => {
                let doc = session.graph.as_ref().ok_or_else(|| CommandError::Failed(graph_cmds::NO_GRAPH.to_owned()))?;
                Snapshot::graph(doc.id, &doc.graph)
            }
            Mutates::Timeline => Snapshot::timeline(session.timeline.as_ref().ok_or_else(|| CommandError::Failed(timeline_cmds::NO_TIMELINE.to_owned()))?),
            // A stroke's later calls merge into its first undo step, which already holds the maps as
            // they were: they need no copy of them, only of a tile beside it the stroke reaches
            // for the first time, which joins that step.
            #[cfg(feature = "terrain")]
            Mutates::Terrain => {
                let paths = terrain_cmds::targets(session, params)?;
                let held = |s: &HistoryStep| match &s.before {
                    Snapshot::Terrain(maps) if s.merge_key.as_deref() == merge_key => Some(maps.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>()),
                    _ => None,
                };
                let joined =
                    if merge_key.is_some() { session.undo.last().and_then(held).filter(|held| paths.first().is_some_and(|p| held.contains(p))) } else { None };
                match joined {
                    Some(held) => {
                        let new: Vec<PathBuf> = paths.into_iter().filter(|p| !held.contains(p)).collect();
                        if let Snapshot::Terrain(more) = terrain_cmds::snapshot(session, new)?
                            && let Some(HistoryStep { before: Snapshot::Terrain(maps), .. }) = session.undo.last_mut()
                        {
                            maps.extend(more);
                        }
                        Snapshot::Terrain(Vec::new())
                    }
                    None => terrain_cmds::snapshot(session, paths)?,
                }
            }
            // Every terrain command refuses without the module.
            #[cfg(not(feature = "terrain"))]
            Mutates::Terrain => return (spec.run)(session, params),
            Mutates::File => {
                session.file_writes.clear();
                let result = (spec.run)(session, params);
                session.record_file_step(id, result.is_ok(), merge_key);
                return result;
            }
        };
        match (spec.run)(session, params) {
            // A timeline edit that changed nothing is no undo step.
            Ok(result) if spec.mutates == Mutates::Timeline && session.timeline.as_ref().map(Snapshot::timeline).is_some_and(|now| now.same(&before)) => {
                timeline_cmds::after_change(session);
                Ok(result)
            }
            // Play-mode changes to the scene are thrown away on stop, so they are not undo steps and do not dirty the file.
            Ok(result) if session.is_playing() && spec.mutates == Mutates::Scene => {
                session.follow_scene();
                Ok(result)
            }
            Ok(result) => {
                let merges = merge_key.is_some() && session.undo.last().is_some_and(|s| s.merge_key.as_deref() == merge_key);
                session.redo.clear();
                if spec.mutates == Mutates::Scene {
                    session.record_scene_step(id, merges, merge_key);
                    session.keep_written_files();
                } else if !merges {
                    let serial = session.fresh_serial();
                    session.undo.push(HistoryStep::new(id, before, merge_key, serial));
                    session.trim_history();
                } else {
                    // The step it merged into now ends somewhere else.
                    let serial = session.fresh_serial();
                    if let Some(step) = session.undo.last_mut() {
                        step.serial = serial;
                    }
                }
                match spec.mutates {
                    Mutates::Graph => {
                        if let Some(graph) = session.graph.as_mut() {
                            graph.dirty = true;
                        }
                    }
                    Mutates::Timeline => {
                        if let Some(doc) = session.timeline.as_mut() {
                            doc.dirty = true;
                        }
                        timeline_cmds::after_change(session);
                    }
                    _ => {
                        session.dirty = true;
                        // The scene was edited: Reflection Volumes and Camera Pictures draw what it is now.
                        session.scene.capture_reflections(None);
                        session.scene.refresh_pictures(None);
                    }
                }
                Ok(result)
            }
            Err(error) => {
                // A failed command leaves its document as it was, and the files its plugin wrote.
                let written = std::mem::take(&mut session.plugins.written);
                if !written.is_empty() {
                    session.plugins.geometry.stale_all();
                }
                for (path, before) in written.into_iter().rev() {
                    if let Err(why) = put_file_back(&path, before.as_deref()) {
                        session.log(Level::Error, why);
                    }
                }
                // And the files it kept until saving, as they were kept (or not) before it.
                let kept = std::mem::take(&mut session.plugins.unsaved_before);
                if !kept.is_empty() {
                    session.plugins.geometry.stale_all();
                    let mut held = plugins::held::lock(&session.plugins.unsaved);
                    for (path, before, was_kept) in kept.into_iter().rev() {
                        if was_kept {
                            held.files.insert(path, before);
                        } else {
                            held.files.remove(&path);
                        }
                    }
                }
                if spec.mutates == Mutates::Scene {
                    if let Some(changes) = session.scene.take_changes() {
                        let _ = session.scene.undo_changes(&changes);
                    }
                    session.follow_scene();
                } else if let (Ok(graph), Some(open)) = (before.to_graph(), session.graph.as_mut()) {
                    open.graph = graph;
                } else if let (Ok(timeline), Some(open)) = (before.to_timeline(), session.timeline.as_mut()) {
                    open.timeline = timeline;
                } else {
                    #[cfg(feature = "terrain")]
                    // A stroke's later call kept no copy; it fails before changing a map.
                    if let Snapshot::Terrain(maps) = &before {
                        for (path, bytes) in maps.iter().filter(|(_, bytes)| !bytes.is_empty()) {
                            terrain_cmds::revert_failed(session, path, bytes);
                        }
                    }
                }
                Err(error)
            }
        }
    }
}

/// Puts the project file at `path` back as `before` held it, or takes it away when there was none
/// (a plugin's command made it): for undo, redo and a failed command. Answers what it holds now.
fn put_file_back(path: &Path, before: Option<&[u8]>) -> Result<Option<Vec<u8>>, String> {
    let now = if bayleaf_core::files::is_file(path) { bayleaf_core::files::read(path).ok() } else { None };
    let done = match before {
        Some(bytes) => path.parent().map_or(Ok(()), bayleaf_core::files::create_dir_all).and_then(|()| bayleaf_core::files::write(path, bytes)),
        None if now.is_some() => bayleaf_core::files::remove_file(path),
        None => Ok(()),
    };
    done.map(|()| now).map_err(|e| format!("cannot put {} back: {e}", path.display()))
}

/// A scene's path as a whole path: one given from the folder the program runs in (`bayleaf-cli`
/// with `--scene scenes/lab.bscene`) is joined to that folder, so the project above the scene is
/// found and the scene's files (its materials, lighting, baked light) are read from, and baked
/// into, the project folder, as when the editor opens it. Left as it is where there is no such
/// folder (a browser).
fn from_working_folder(path: PathBuf) -> PathBuf {
    #[cfg(not(target_arch = "wasm32"))]
    if path.is_relative()
        && let Ok(folder) = std::env::current_dir()
    {
        return folder.join(path);
    }
    path
}

/// Parses a params object (null counts as `{}`) into `T`.
fn parse<T: DeserializeOwned>(params: &Value) -> Result<T, CommandError> {
    let value = if params.is_null() { Value::Object(serde_json::Map::new()) } else { params.clone() };
    serde_json::from_value(value).map_err(|e| CommandError::BadParams(e.to_string()))
}

fn always(_: &Session) -> Result<(), crate::Message> {
    Ok(())
}

/// For commands that would lose or save play-mode state: scene files, undo and redo.
fn not_playing(session: &Session) -> Result<(), crate::Message> {
    if session.is_playing() { Err(crate::msg!("stop play mode first")) } else { Ok(()) }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod parity_tests;

#[cfg(test)]
mod undo_tests;

#[cfg(test)]
mod cutscene_tests;
#[cfg(test)]
mod each_light_tests;
#[cfg(test)]
mod font_tests;
#[cfg(test)]
mod lit_surface_tests;
#[cfg(test)]
mod node_kind_tests;
#[cfg(test)]
mod picture_tests;

#[cfg(test)]
mod merge_tests;
#[cfg(test)]
mod prefab_variant_tests;

#[cfg(test)]
#[cfg(feature = "terrain")]
mod terrain_tests;

#[cfg(test)]
#[cfg(feature = "splines")]
mod spline_tests;

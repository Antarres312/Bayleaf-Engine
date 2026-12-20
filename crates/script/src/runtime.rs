//! The script host as the rest of the engine sees it: the same calls whichever runtime runs the
//! scripts, interpreted (everywhere) or compiled to machine code (exported desktop games).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bayleaf_core::StableId;
use bayleaf_scene::Scene;
use bayleaf_scene::components::{DeclaredProperty, ScriptRef};

use crate::{Description, GameState, Input, LogLine, Request, ScriptError, ScriptFault, Velocities, actions};

/// How scripts run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Runtime {
    /// By an interpreter: they start at once, everywhere.
    #[default]
    Interpreted,
    /// Compiled to machine code when they load: much faster, desktop only.
    Compiled,
}

impl Runtime {
    /// Whether this build can run scripts this way.
    pub fn available(self) -> bool {
        match self {
            Runtime::Interpreted => true,
            Runtime::Compiled => cfg!(feature = "compiled"),
        }
    }
}

enum Backend {
    Interpreted(crate::interpreted::host::ScriptHost),
    #[cfg(feature = "compiled")]
    Compiled(crate::compiled::host::ScriptHost),
}

/// All script instances of one play session, in the runtime chosen when it was made.
pub struct ScriptHost(Backend);

/// Calls `$call` on the host whichever runtime it is.
macro_rules! each {
    ($backend:expr, $host:ident => $call:expr) => {
        match $backend {
            Backend::Interpreted($host) => $call,
            #[cfg(feature = "compiled")]
            Backend::Compiled($host) => $call,
        }
    };
}

impl Default for ScriptHost {
    fn default() -> Self {
        Self(Backend::Interpreted(crate::interpreted::host::ScriptHost::from_engine(crate::interpreted::engine())))
    }
}

impl ScriptHost {
    /// A host whose scripts are interpreted.
    pub fn new() -> Self {
        Self::default()
    }

    /// A host whose scripts run as `runtime` says; an error when this build cannot run them so,
    /// or the compiler cannot start.
    pub fn with_runtime(runtime: Runtime) -> Result<Self, ScriptError> {
        match runtime {
            Runtime::Interpreted => Ok(Self::new()),
            #[cfg(feature = "compiled")]
            Runtime::Compiled => {
                let engine = crate::compiled::engine().map_err(ScriptError::Unavailable)?;
                Ok(Self(Backend::Compiled(crate::compiled::host::ScriptHost::from_engine(engine))))
            }
            #[cfg(not(feature = "compiled"))]
            Runtime::Compiled => Err(ScriptError::Unavailable("this program runs scripts only by interpreting them".to_owned())),
        }
    }

    /// Runs the modules at these paths (relative to the game, `scripts/mover.wasm`) as the native
    /// scripts built into the game instead: machine code with no sandbox (native mode).
    pub fn with_natives(mut self, natives: Vec<(PathBuf, crate::NativeScript)>) -> Self {
        each!(&mut self.0, host => host.set_natives(natives));
        self
    }

    pub fn runtime(&self) -> Runtime {
        match &self.0 {
            Backend::Interpreted(_) => Runtime::Interpreted,
            #[cfg(feature = "compiled")]
            Backend::Compiled(_) => Runtime::Compiled,
        }
    }

    /// Loads every script of every object. Module paths are relative to `base_dir`. Problems are
    /// recorded as faults; the other scripts still load.
    pub fn load_scene(&mut self, scene: &mut Scene, base_dir: &Path, time: f64, input: &Arc<Input>) {
        each!(&mut self.0, host => host.load_scene(scene, base_dir, time, input))
    }

    /// Loads several module files (the scripts of a placed prefab), then runs their inits and
    /// starts together. Returns the scripts that could not load or start.
    pub fn load_files(
        &mut self,
        scripts: &[(StableId, usize, PathBuf, ScriptRef)],
        scene: &mut Scene,
        time: f64,
        input: &Arc<Input>,
    ) -> Vec<(StableId, usize, ScriptError)> {
        each!(&mut self.0, host => host.load_files(scripts, scene, time, input))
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
        each!(&mut self.0, host => host.load_file(object, index, path, script, scene, time, input))
    }

    /// Loads a module from memory and runs its `bayleaf_start`, for tests.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn load_bytes(
        &mut self,
        object: StableId,
        index: usize,
        path: &Path,
        modified: Option<std::time::SystemTime>,
        bytes: &[u8],
        script: &ScriptRef,
        scene: &mut Scene,
        time: f64,
        input: &Arc<Input>,
    ) -> Result<(), ScriptError> {
        each!(&mut self.0, host => host.load_bytes(object, index, path, modified, bytes, script, scene, time, input))
    }

    /// The properties a module declares, with their defaults, in declaration order.
    pub fn describe(&self, name: &str, bytes: &[u8]) -> Result<Vec<DeclaredProperty>, ScriptError> {
        each!(&self.0, host => host.describe(name, bytes))
    }

    /// What a module says about itself: its properties and where Add Component lists it.
    pub fn describe_all(&self, name: &str, bytes: &[u8]) -> Result<Description, ScriptError> {
        each!(&self.0, host => host.describe_all(name, bytes))
    }

    /// Runs `bayleaf_update(dt)` on every running script and writes changed transforms back.
    pub fn update(&mut self, scene: &mut Scene, dt: f32, time: f64, input: &Arc<Input>) {
        each!(&mut self.0, host => host.update(scene, dt, time, input))
    }

    /// Loads again the modules whose files changed; returns their names.
    pub fn reload_changed(&mut self, scene: &mut Scene, time: f64, input: &Arc<Input>) -> Vec<String> {
        each!(&mut self.0, host => host.reload_changed(scene, time, input))
    }

    pub fn set_velocities(&mut self, velocities: Velocities) {
        each!(&mut self.0, host => host.set_velocities(velocities))
    }

    pub fn state(&self) -> GameState {
        each!(&self.0, host => host.state())
    }

    pub fn with_state<T>(&self, change: impl FnOnce(&mut GameState) -> T) -> T {
        each!(&self.0, host => host.with_state(change))
    }

    pub fn broadcast(&mut self, scene: &mut Scene, name: &str, value: f32, time: f64, input: &Arc<Input>) {
        each!(&mut self.0, host => host.broadcast(scene, name, value, time, input))
    }

    /// Sends the scripts of `to` a message with the next ones delivered (after the next step).
    pub fn queue(&mut self, to: StableId, name: &str, value: f32) {
        each!(&mut self.0, host => host.queue(to, name, value))
    }

    /// Sends the scripts of `to` a message now.
    pub fn send(&mut self, scene: &mut Scene, to: StableId, name: &str, value: f32, time: f64, input: &Arc<Input>) {
        each!(&mut self.0, host => host.send(scene, to, name, value, time, input))
    }

    pub fn with_input<T>(&self, change: impl FnOnce(&mut actions::InputSet) -> T) -> T {
        each!(&self.0, host => host.with_input(change))
    }

    /// The characters' carried velocities scripts read in the next calls.
    pub fn set_character_velocities(&mut self, carried: Velocities) {
        each!(&mut self.0, host => host.set_character_velocities(carried))
    }

    /// The agents' statuses and the paths scripts find, in the next calls.
    pub fn set_navigation(&mut self, navigation: crate::NavigationView) {
        each!(&mut self.0, host => host.set_navigation(navigation))
    }

    pub fn set_splines(&mut self, splines: crate::SplineView) {
        each!(&mut self.0, host => host.set_splines(splines))
    }

    pub fn set_grounded(&mut self, grounded: impl IntoIterator<Item = StableId>) {
        each!(&mut self.0, host => host.set_grounded(grounded))
    }

    /// The Cutscene Players whose cutscene plays, as scripts see them (`cutscene_playing`).
    pub fn set_cutscenes(&mut self, playing: impl IntoIterator<Item = StableId>) {
        each!(&mut self.0, host => host.set_cutscenes(playing))
    }

    /// The interface elements as they show, as scripts read them (`ui_value`, `ui_text`).
    /// The project's data files as scripts read them (`data_*`): set before scripts load.
    pub fn set_data(&mut self, data: std::collections::HashMap<String, crate::DataValues>) {
        each!(&mut self.0, host => host.set_data(data))
    }

    /// The game's text and the language it starts in; scripts loaded after this share it.
    pub fn set_game_text(&mut self, text: crate::SharedText) {
        each!(&mut self.0, host => host.set_game_text(text))
    }

    /// The game's text and the language it plays in now.
    pub fn game_text(&self) -> crate::SharedText {
        each!(&self.0, host => host.game_text())
    }

    /// The sound groups' volumes as scripts read and set them; scripts loaded after this share it.
    pub fn set_sound_volumes(&mut self, volumes: crate::SharedVolumes) {
        each!(&mut self.0, host => host.set_sound_volumes(volumes))
    }

    /// The sound groups' volumes now.
    pub fn sound_volumes(&self) -> crate::SharedVolumes {
        each!(&self.0, host => host.sound_volumes())
    }

    /// The game's save slots as scripts list them; setting the list in it reaches every script.
    pub fn save_slots(&self) -> crate::SharedSlots {
        each!(&self.0, host => host.save_slots())
    }

    /// The game's content packs as scripts read them; setting them in it reaches every script.
    pub fn packs(&self) -> crate::SharedPacks {
        each!(&self.0, host => host.packs())
    }

    /// The properties holding one value of the running scripts of `object`, by each script's
    /// place on the object: its module's file name and the values now.
    pub fn script_properties(&self, object: StableId) -> Vec<(usize, String, std::collections::BTreeMap<String, bayleaf_scene::components::PropertyValue>)> {
        each!(&self.0, host => host.script_properties(object))
    }

    /// Sets properties of the running script at `index` on `object` when its module's file is the
    /// one `module` names; returns how many were set.
    pub fn set_script_properties(
        &mut self,
        object: StableId,
        index: usize,
        module: &str,
        values: &std::collections::BTreeMap<String, bayleaf_scene::components::PropertyValue>,
    ) -> usize {
        each!(&mut self.0, host => host.set_script_properties(object, index, module, values))
    }

    /// The tile sets of the scene's Tile Maps, by the path each map gives, so rays meet their solid tiles.
    pub fn set_tile_sets(&mut self, tile_sets: crate::TileSets) {
        each!(&mut self.0, host => host.set_tile_sets(tile_sets))
    }

    /// The shapes Mesh and Convex Colliders take from models, so rays meet them as physics does.
    pub fn set_collider_models(&mut self, models: crate::ColliderModels) {
        each!(&mut self.0, host => host.set_collider_models(models))
    }

    /// The project's layer names, by number, which scripts find layers by.
    pub fn set_layer_names(&mut self, names: Vec<String>) {
        each!(&mut self.0, host => host.set_layer_names(names))
    }

    /// The gravity physics uses, as scripts read it (`gravity`); zeros when no physics world runs.
    pub fn set_gravity(&mut self, gravity: [f32; 3]) {
        each!(&mut self.0, host => host.set_gravity(gravity))
    }

    /// The scene's lighting as scripts read it this step, by the names in `LIGHTING_FIELDS`.
    pub fn set_lighting(&mut self, lighting: serde_json::Value) {
        each!(&mut self.0, host => host.set_lighting(lighting))
    }

    pub fn set_interface_values(&mut self, values: crate::InterfaceValues) {
        each!(&mut self.0, host => host.set_interface_values(values))
    }

    pub fn notify(&mut self, scene: &mut Scene, contacts: &[(StableId, &str, StableId)], time: f64, input: &Arc<Input>) {
        each!(&mut self.0, host => host.notify(scene, contacts, time, input))
    }

    pub fn set_animation(&mut self, view: crate::AnimationView) {
        each!(&mut self.0, host => host.set_animation(view.clone()))
    }

    pub fn set_behaviour(&mut self, view: crate::BehaviourView) {
        each!(&mut self.0, host => host.set_behaviour(view.clone()))
    }

    pub fn trigger_events(&mut self, scene: &mut Scene, events: &[(StableId, String)], time: f64, input: &Arc<Input>) {
        each!(&mut self.0, host => host.trigger_events(scene, events, time, input))
    }

    /// How many times the host read an object from the scene for what scripts see: each step reads
    /// the objects that moved, and every object only when the scene's structure changed.
    pub fn objects_read(&self) -> u64 {
        each!(&self.0, host => host.objects_read())
    }

    /// Makes what scripts see anew for every call instead of bringing it up to date; for checking
    /// that both show the same.
    #[doc(hidden)]
    pub fn set_fresh_views(&mut self, on: bool) {
        each!(&mut self.0, host => host.set_fresh_views(on))
    }

    pub fn take_requests(&mut self) -> Vec<Request> {
        each!(&mut self.0, host => host.take_requests())
    }

    pub fn len(&self) -> usize {
        each!(&self.0, host => host.len())
    }

    pub fn is_empty(&self) -> bool {
        each!(&self.0, host => host.is_empty())
    }

    pub fn running(&self) -> usize {
        each!(&self.0, host => host.running())
    }

    pub fn take_faults(&mut self) -> Vec<ScriptFault> {
        each!(&mut self.0, host => host.take_faults())
    }

    /// Whether to time each script's update (for the profiler, while it records).
    /// Whether visual scripts loaded from now get trace points (see `visual::compile_traced`).
    pub fn set_debugging(&mut self, on: bool) {
        each!(&mut self.0, host => host.set_debugging(on))
    }

    /// Watches these module files and no others: their trace points tell what they do.
    pub fn set_debug(&mut self, watches: Vec<(PathBuf, crate::DebugWatch)>) {
        each!(&mut self.0, host => host.set_debug(watches))
    }

    /// What the watched files' scripts did since this was last asked.
    pub fn take_debug(&mut self) -> Vec<crate::DebugEvent> {
        each!(&mut self.0, host => host.take_debug())
    }

    /// The objects whose scripts load the module file `path` and still run, in load order.
    pub fn objects_running(&self, path: &Path) -> Vec<StableId> {
        each!(&self.0, host => host.objects_running(path))
    }

    /// Whether the module file `path` was loaded with trace points.
    pub fn traced(&self, path: &Path) -> bool {
        each!(&self.0, host => host.traced(path))
    }

    pub fn set_timing(&mut self, on: bool) {
        each!(&mut self.0, host => host.set_timing(on))
    }

    /// Runs a step's updates on several threads (true), or in turn on this one, the default. With
    /// several, scripts of different objects run at once: each sees the objects as the step began
    /// (apart from what scripts of its own object set), and the game's state and Input Map
    /// switches change when every update ended; the result is the same whichever thread ran what.
    /// A script with `"alone": true` in its description runs by itself, after the updates before
    /// it. A build without a thread pool (no `parallel` feature, or WebAssembly) runs the same stages
    /// on this thread, with the same results: the answer is whether several threads run them.
    pub fn set_parallel(&mut self, on: bool) -> bool {
        each!(&mut self.0, host => host.set_parallel(on))
    }

    /// How many WebAssembly instructions each call of the scripts loaded from now on may run before
    /// it is stopped, kept between [`crate::MIN_FUEL_PER_CALL`] and [`crate::MAX_FUEL_PER_CALL`]
    /// ([`crate::FUEL_PER_CALL`] unless set). A module that runs many objects gets this much for
    /// each of them a step. The answer is the limit kept.
    pub fn set_fuel_per_call(&mut self, fuel: u64) -> u64 {
        each!(&mut self.0, host => host.set_fuel_per_call(fuel))
    }

    /// How long each script's update took since this was last asked (for the profiler).
    pub fn take_timings(&mut self) -> Vec<(String, std::time::Duration)> {
        each!(&mut self.0, host => host.take_timings())
    }

    pub fn take_logs(&mut self) -> Vec<LogLine> {
        each!(&mut self.0, host => host.take_logs())
    }

    /// Keeps what scripts draw (the editor), or not (a game, the default): off, drawing calls
    /// answer 0 and the drawing events never run (see [`crate::drawing`]).
    pub fn set_drawing(&mut self, on: bool) {
        each!(&mut self.0, host => host.set_drawing(on))
    }

    /// Loads scripts only to draw (the editor outside play), without running their init or start.
    /// Returns the scripts that could not load.
    pub fn load_drawing(&mut self, scripts: &[(StableId, usize, PathBuf, ScriptRef)], scene: &Scene) -> Vec<(StableId, usize, ScriptError)> {
        each!(&mut self.0, host => host.load_drawing(scripts, scene))
    }

    /// Takes out every script, keeping the modules compiled.
    pub fn unload(&mut self) {
        each!(&mut self.0, host => host.unload())
    }

    /// What scripts drew for this frame: the last step's drawings, then what the drawing events
    /// draw now, `bayleaf_draw_selected` for the `selected` objects too. The events change nothing.
    pub fn draw(&mut self, scene: &Scene, selected: &[StableId], time: f64, input: &Arc<Input>) -> Vec<crate::drawing::Drawn> {
        each!(&mut self.0, host => host.draw(scene, selected, time, input))
    }

    /// Scripts that drew past the limit since the last call, once each: the object and the script.
    pub fn take_draw_notices(&mut self) -> Vec<(StableId, String)> {
        each!(&mut self.0, host => host.take_draw_notices())
    }

    /// The module file of each script loaded, and whether it draws (has a drawing event).
    pub fn modules_drawing(&self) -> Vec<(PathBuf, bool)> {
        each!(&self.0, host => host.modules_drawing())
    }

    /// The name of the script at `index` of `object`, as the console says it.
    pub fn script_name(&self, object: StableId, index: usize) -> Option<&str> {
        each!(&self.0, host => host.script_name(object, index))
    }
}

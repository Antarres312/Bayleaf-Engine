//! Play mode: runs the scene's scripts on a copy of the scene and restores the edited scene on stop.

use bayleaf_render::assets::collision::ColliderModels;
use bayleaf_scene::Scene;
use bayleaf_scene::doc::SceneDoc;
use bayleaf_script::{Request, Runtime, ScriptFault, ScriptHost};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{CommandError, CommandSpec, Level, Mutates, Prompt, Session, always, parse};

/// How often play mode looks for changed script modules, in simulated seconds.
const RELOAD_CHECK_INTERVAL: f32 = 0.5;
/// Longest simulation step; longer frames (a breakpoint, a slow disk) are split.
const MAX_STEP: f32 = 0.1;
/// Most steps one `play.step` call may run.
const MAX_STEPS: u32 = 100_000;

pub(crate) struct Play {
    /// The scene as it was when play mode started; restored on stop.
    snapshot: SceneDoc,
    pub(crate) host: ScriptHost,
    pub(crate) time: f64,
    pub(crate) paused: bool,
    /// The scene's particles while it plays.
    pub(crate) particles: bayleaf_particles::Particles,
    since_reload_check: f32,
    /// Bodies of the objects with a Rigid Body or a Collider; `None` when the project turns physics off.
    #[cfg(any(feature = "physics", feature = "physics2d"))]
    pub(crate) physics: Option<bayleaf_physics::Physics>,
    /// Whether play mode already said physics is not there.
    told_no_physics: bool,
    /// Input Map assets read in this session, by path: their maps, or why they could not be read.
    input_assets: InputAssets,
    /// Whether the end of the game was already announced.
    pub(crate) told_outcome: bool,
    /// What save games need to know of the scene playing: its file, the copies of prefabs placed
    /// and the kept objects it started with.
    pub(crate) saves: crate::save_games::PlayRecord,
    /// The saved values as the project holds them; `None` when its file could not be read, so it
    /// is not written over.
    saved_on_disk: Option<std::collections::BTreeMap<String, f64>>,
    /// Whether play mode already said single-precision physics is too far from the centre.
    #[cfg(any(feature = "physics", feature = "physics2d"))]
    told_far: bool,
    /// Sound for this play session (heard or silent).
    #[cfg(feature = "audio")]
    pub(crate) audio: Option<bayleaf_audio::Audio>,
    /// Objects whose Audio Source plays on start but was off in the world when it would have
    /// started: it starts when the object comes on.
    #[cfg(feature = "audio")]
    pub(crate) sounds_waiting: std::collections::BTreeSet<bayleaf_core::StableId>,
    /// Scenes added while playing (Load Scene with Add), with their top objects, in load order.
    loaded: Vec<(String, Vec<bayleaf_core::StableId>)>,
    /// Streamed Areas that are not away.
    #[cfg(feature = "streaming")]
    pub(crate) streamer: bayleaf_streaming::Streamer,
    /// Streamed Areas waiting for their scenes' content packs.
    #[cfg(feature = "streaming")]
    pub(crate) area_packs: Vec<crate::stream::AreaWait>,
    /// Navigation Agents and the ground they walk on; `None` when the project turns navigation off.
    pub(crate) navigation: Option<crate::navigation::Runtime>,
    /// Whether play mode already said Streamed Areas cannot work (no camera, or no streaming in this build).
    pub(crate) told_streaming: bool,
    /// What scripts and the player changed of each object's Interface.
    pub(crate) interfaces: std::collections::HashMap<bayleaf_core::StableId, crate::interface::InterfaceState>,
    /// Each Interface's layout as read this play (with its parts in place), by object, with the
    /// file it came from; `None` when it did not read.
    pub(crate) interface_roots: std::collections::HashMap<bayleaf_core::StableId, (String, Option<bayleaf_interface::Element>)>,
    /// The Keyframe Animations playing.
    pub(crate) timelines: crate::timeline_play::Players,
    /// The Cutscene Players and where their cutscenes are.
    pub(crate) cutscenes: crate::cutscene_play::Players,
    /// The scene's splines as curves, and how far each Follow Spline went.
    #[cfg(feature = "splines")]
    pub(crate) splines: crate::spline_play::PlaySplines,
    /// The objects running behaviour trees, and what their trees asked of the world.
    pub(crate) behaviours: crate::behaviour::Behaviours,
    /// The scene's lighting asset as play started.
    pub(crate) lighting_file: Option<bayleaf_scene::lighting::Lighting>,
    /// The lighting scripts (or `play.lighting`) gave the scene; `None` until one changes it.
    pub(crate) lighting: Option<std::sync::Arc<bayleaf_scene::lighting::Lighting>>,
    /// Where the pointer was at the last step, for how far it moved since (mouse movement bindings).
    pointer_before: Option<[f32; 2]>,
    /// The game asked to lock the pointer and was not freed since (Esc).
    pub(crate) pointer_lock: bool,
    /// The fingers from step to step, and the gestures they make.
    gestures: bayleaf_script::touch::GestureTracker,
    /// The fingers and gestures of the last step, as `input.state` tells them.
    pub(crate) touched: (Vec<bayleaf_script::touch::Touch>, bayleaf_script::touch::Gestures),
    /// The last vibration the game asked for, and the one the program has not played yet.
    pub(crate) vibration: Option<Vibration>,
    pub(crate) vibration_wanted: Option<Vibration>,
    /// The following camera's heading (Player Control), degrees about Y; `None` while nothing follows.
    #[cfg(feature = "gameplay")]
    follow_heading: Option<f32>,
    /// An exported game's packed images (`crate::sheets::INDEX_FILE`), read when a script first
    /// changes a sprite's image.
    pub(crate) sheet_index: Option<crate::sheets::Index>,
    /// Scene loads waiting for their content packs, oldest first.
    pub(crate) waiting: Vec<crate::pack_play::Waiting>,
    /// The packs the project names, which scripts read as loaded when the game has none offered.
    pub(crate) project_packs: Vec<String>,
    /// Whether play mode already said packs do not load here.
    pub(crate) told_packs: bool,
    /// How much of the files it has read the game keeps (`settings.game.memory`).
    pub(crate) memory: crate::project_cmds::MemoryBudgets,
    /// The images and models the views keep, as they last said ([`Session::report_kept`]).
    pub(crate) kept: Vec<crate::pack_play::Kept>,
    /// What `scene.render` has read while playing, kept from one picture to the next as a game's
    /// view keeps it, within the memory budgets.
    pub(crate) drawn: bayleaf_render::assets::AssetCache,
}

/// A gamepad vibration the game asked for: the strong (low) and weak (high) motors, each 0 to 1,
/// for a time, asked at a moment of play.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Vibration {
    pub strong: f32,
    pub weak: f32,
    pub seconds: f32,
    /// Seconds of play when it was asked.
    pub at: f64,
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "play.start",
            label: "Play",
            menu: "Play/Play",
            shortcut: "Ctrl+P",
            params: "{scripts?: \"interpreted\" | \"compiled\"} (default interpreted); returns {scripts, running, runtime}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: |s| if s.is_playing() { Err(crate::msg!("play mode is already running")) } else { Ok(()) },
            run: start,
        },
        CommandSpec {
            id: "play.stop",
            label: "Stop",
            menu: "Play/Stop",
            shortcut: "Ctrl+P",
            params: "none; restores the scene as it was before play",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: playing,
            run: stop,
        },
        CommandSpec {
            id: "play.pause",
            label: "Pause or Resume",
            menu: "Play/Pause or Resume",
            shortcut: "Ctrl+Shift+P",
            params: "none; toggles pause",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: playing,
            run: pause,
        },
        CommandSpec {
            id: "play.step",
            label: "Step",
            menu: "Play/Step",
            shortcut: "",
            params: "{seconds? = 1/60, steps? = 1}; advances play mode, also when paused",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: playing,
            run: step_command,
        },
        CommandSpec {
            id: "play.input",
            label: "Set Held Keys",
            menu: "",
            shortcut: "",
            params: "{keys: [names], pointer?: [x, y] (-1 to 1, +y up; null when outside the view), buttons?: n (bit 0 left, 1 right, 2 middle), pad?: {axes: [left x, left y, right x, right y, left trigger, right trigger], buttons: [South, East, …]}, padVibrates?: whether that gamepad can vibrate, wheel?: notches turned since the last step (+up), motion?: [dx, dy] the mouse's own motion since the last step (about pixels, +y up; across a view 1000 points square for the movement bindings while locked), locked?: whether the pointer is locked to the game, touches?: [{id, x, y}] the fingers on the view (-1 to 1, +y up, over a view 1000 points square: new ids go down, listed ones move, fingers not listed lift; the next steps tell the gestures), screen?: {name: {x, y, pressed}} on-screen controls held (a stick's lean, -1 to 1, at most 1 long)}; what scripts see as held, until the next call or the next editor frame",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: playing,
            run: input,
        },
        CommandSpec {
            id: "console.read",
            label: "Read Console",
            menu: "",
            shortcut: "",
            params: "{last?: n (default 100), errors?: true for errors only}; returns {lines: [{level, text}], total}: the newest lines, oldest first",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::always,
            run: console_read,
        },
        CommandSpec {
            id: "console.clear",
            label: "Clear Console",
            menu: "",
            shortcut: "",
            params: "none",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::always,
            run: |s, p| {
                parse::<NoParams>(p)?;
                s.clear_console();
                Ok(json!({}))
            },
        },
        CommandSpec {
            id: "game.state",
            label: "Game State",
            menu: "",
            shortcut: "",
            params: "{prefix?}; the game's values scripts keep (set_game_value) and each player's (both empty at first), saved values kept between plays (in the project's saves/progress.json), and outcome: \"won\", \"lost\" or null; with prefix, only the values whose names start with it",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: game_state,
        },
        CommandSpec {
            id: "game.state.set",
            label: "Set Game Value",
            menu: "",
            shortcut: "",
            params: "{name, value, player?, saved?} or {values: {name: number}, player?, saved?}: sets a value (or several at once, as a test starting mid-game does) in the game's state, a player's (an object with Player Control) or, with saved: true, a saved one; play mode only",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: playing,
            run: game_state_set,
        },
        CommandSpec {
            id: "game.saved.clear",
            label: "Clear Saved Values",
            menu: "",
            shortcut: "",
            params: "none; forgets the values the game saved in the project, and in play mode the ones it holds",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: game_saved_clear,
        },
        CommandSpec {
            id: "physics.raycast",
            label: "Cast Physics Ray",
            menu: "",
            shortcut: "",
            params: "{origin: [x, y, z], direction: [x, y, z], distance? = 1000, all? = false, layers?: [name | number]}; the first collider or character hit (triggers left out), in play mode or in the scene as it is; 2D colliders are hit at any Z, by the ray's path across X and Y: {hit, object?, name?, distance?, point?, normal?}. With all, every one the ray meets, each once, nearest first (at most 1,000): {hits: [{object, name, distance, point, normal}]}. With layers, only colliders on those layers (Project Settings > Layers) count",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: physics_raycast,
        },
        CommandSpec {
            id: "physics.castShape",
            label: "Cast Physics Shape",
            menu: "",
            shortcut: "",
            params: "{shape: \"ball\" | \"box\" | \"capsule\", radius? (ball, capsule), size?: [x, y, z] (box, whole size), height? (capsule, whole height), rotation?: [x, y, z] degrees, origin: [x, y, z], direction: [x, y, z], distance? = 1000, all? = false, layers?: [name | number]}; moves the shape from the origin and gives the first collider or character it touches (triggers left out), in play mode or in the scene as it is; a shape that starts touching one hits it at distance 0. 2D colliders are met at any Z by the shape turned only about Z, moving across X and Y: {hit, object?, name?, distance? (how far the shape's centre went), point? (where it touched), normal?}. With all, every one it touches on its way, each once, nearest first (at most 1,000): {hits: [{object, name, distance, point, normal}]}. With layers, only colliders on those layers count",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: physics_cast_shape,
        },
        CommandSpec {
            id: "physics.overlap",
            label: "Find Colliders in an Area",
            menu: "",
            shortcut: "",
            params: "{shape: \"ball\" | \"box\" | \"capsule\", radius? (ball, capsule), size?: [x, y, z] (box, whole size), height? (capsule, whole height), rotation?: [x, y, z] degrees, origin: [x, y, z], layers?: [name | number]}; every collider or character the shape touches or holds where it stands (triggers left out), in play mode or in the scene as it is, each object once in no set order (at most 1,000); 2D colliders are met at any Z by the shape turned only about Z: {objects: [{object, name}]}. With layers, only colliders on those layers count",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: physics_overlap,
        },
        CommandSpec {
            id: "play.scene.load",
            label: "Load Scene in Play",
            menu: "",
            shortcut: "",
            params: "{path, additive?}: a .bscene relative to the project; added to the playing scene, or in its place (scripts restart, the game state stays); returns {objects}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: |s| playing(s),
            run: scene_load_command,
        },
        CommandSpec {
            id: "play.scene.unload",
            label: "Unload Scene in Play",
            menu: "",
            shortcut: "",
            params: "{path}: removes the scenes added from that file while playing; returns {removed}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: |s| playing(s),
            run: scene_unload_command,
        },
        CommandSpec {
            id: "play.scene.list",
            label: "Scenes Added in Play",
            menu: "",
            shortcut: "",
            params: "none; returns {added: [{path, objects}]}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: |s| playing(s),
            run: scene_list_command,
        },
        CommandSpec {
            id: "play.status",
            label: "Play Status",
            menu: "",
            shortcut: "",
            params: "none; returns {playing, paused, time, scripts, running, particles, pointerLock (the game asked to lock the pointer), console}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::always,
            run: status,
        },
        CommandSpec {
            id: "play.message",
            label: "Send Message",
            menu: "",
            shortcut: "",
            params: "{name, value?, id?}: sends the scripts of object id (or of every object) the message now, as a script's send does",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: |s| if s.is_playing() { Ok(()) } else { Err(crate::msg!("messages go to scripts while the game plays")) },
            run: message,
        },
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MessageParams {
    name: String,
    #[serde(default)]
    value: f32,
    #[serde(default)]
    id: Option<bayleaf_core::StableId>,
}

/// Delivers a message to an object's scripts (an Inspector button) or to every script.
fn message(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: MessageParams = parse(params)?;
    let fine = !p.name.is_empty() && p.name.len() <= bayleaf_script::MAX_MESSAGE_NAME && !p.name.chars().any(char::is_control);
    if !fine {
        return Err(CommandError::BadParams(format!("name needs 1 to {} bytes and no control characters", bayleaf_script::MAX_MESSAGE_NAME)));
    }
    if !p.value.is_finite() {
        return Err(CommandError::BadParams("value must be a finite number".to_owned()));
    }
    if let Some(id) = p.id
        && !session.scene.contains(id)
    {
        return Err(CommandError::BadParams(format!("there is no object {id}")));
    }
    let input = std::sync::Arc::clone(&session.input);
    let Some(play) = session.play.as_mut() else { return Err(CommandError::Said(crate::msg!("play mode is not running"))) };
    match p.id {
        Some(id) => play.host.send(&mut session.scene, id, &p.name, p.value, play.time, &input),
        None => play.host.broadcast(&mut session.scene, &p.name, p.value, play.time, &input),
    }
    apply_requests(session);
    drain(session);
    Ok(json!({ "sent": p.name }))
}

pub(crate) fn playing(session: &Session) -> Result<(), crate::Message> {
    if session.is_playing() { Ok(()) } else { Err(crate::msg!("play mode is not running")) }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NoParams {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartParams {
    /// How the scripts run: interpreted (the default) or compiled to machine code.
    #[serde(default)]
    scripts: Runtime,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StepParams {
    #[serde(default = "default_seconds")]
    seconds: f32,
    #[serde(default = "one")]
    steps: u32,
}

fn default_seconds() -> f32 {
    1.0 / 60.0
}

fn one() -> u32 {
    1
}

fn start(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: StartParams = parse(params)?;
    session.no_prefab_open("play mode")?;
    let dir = session.script_dir();
    readable_modules(session, &session.scene)?;
    // The colliders plugins make, as the scene is now.
    crate::plugins::geometry::follow(session);
    // With packs as exported, those the scene needs are there before any script reads a file.
    let project_packs = crate::pack_play::begin(session);
    let snapshot = session.scene.to_doc();
    let input = std::sync::Arc::clone(&session.input);
    // Input: the project's Input Map, and objects' own, ready before any script starts. A map that
    // cannot be read is reported, and play runs without it.
    let models = collider_models(session);
    let (mut host, input_assets, input_problems) = fresh_host(session, p.scripts, &models);
    // Pictures and sounds in the language play starts in, before anything is loaded.
    crate::language_files::follow(session, &host.game_text().language());
    // Saved values from earlier plays, before any script starts.
    let (saved_on_disk, saved_problem) = match crate::saved::read_saved(session) {
        Ok(values) => (Some(values), None),
        Err(problem) => (None, Some(problem)),
    };
    if let Some(values) = &saved_on_disk {
        host.with_state(|state| state.saved = values.clone());
    }
    // Visual scripts with trace points, told what is watched as they load (breakpoints in their
    // starts too).
    host.set_debugging(!session.plain_scripts);
    host.set_debug(crate::script_debug::watches(session));
    crate::pack_play::give_scripts(session, &host, &project_packs, &[]);
    host.load_scene(&mut session.scene, &dir, 0.0, &input);
    let (scripts, running) = (host.len(), host.running());
    #[cfg(feature = "audio")]
    let sound_open = crate::sound::open(session);
    #[cfg(any(feature = "physics", feature = "physics2d"))]
    let physics = build_physics(session, models.0);
    // Bent models that should collide but cannot are said, not left silent.
    #[cfg(all(feature = "splines", feature = "physics"))]
    if physics.is_some() {
        for problem in crate::spline_bend::surfaces(session).1 {
            session.say(Level::Error, problem);
        }
    }
    // Particles starting on a model's surface read it from the project.
    let mut particles = bayleaf_particles::Particles::new();
    particles.set_base(session.script_dir());
    let lighting_file = crate::play_lighting::from_file(session);
    let saves = crate::save_games::PlayRecord::of(session, crate::save_games::scene_file(session));
    session.play = Some(Play {
        lighting_file,
        saves,
        lighting: None,
        #[cfg(any(feature = "physics", feature = "physics2d"))]
        physics,
        told_no_physics: false,
        input_assets,
        told_outcome: false,
        saved_on_disk,
        #[cfg(any(feature = "physics", feature = "physics2d"))]
        told_far: false,
        snapshot,
        host,
        time: 0.0,
        particles,
        interfaces: std::collections::HashMap::new(),
        interface_roots: std::collections::HashMap::new(),
        timelines: crate::timeline_play::Players::default(),
        cutscenes: crate::cutscene_play::Players::default(),
        #[cfg(feature = "splines")]
        splines: crate::spline_play::PlaySplines::default(),
        behaviours: crate::behaviour::Behaviours::default(),
        paused: false,
        since_reload_check: 0.0,
        loaded: Vec::new(),
        #[cfg(feature = "streaming")]
        streamer: bayleaf_streaming::Streamer::new(),
        #[cfg(feature = "streaming")]
        area_packs: Vec::new(),
        told_streaming: false,
        navigation: None,
        #[cfg(feature = "audio")]
        audio: Some(sound_open.0),
        #[cfg(feature = "audio")]
        sounds_waiting: std::collections::BTreeSet::new(),
        pointer_before: None,
        pointer_lock: false,
        gestures: bayleaf_script::touch::GestureTracker::default(),
        touched: (Vec::new(), bayleaf_script::touch::Gestures::default()),
        vibration: None,
        vibration_wanted: None,
        #[cfg(feature = "gameplay")]
        follow_heading: None,
        sheet_index: None,
        waiting: Vec::new(),
        project_packs,
        told_packs: false,
        memory: crate::project_cmds::settings_of(session).game.memory,
        kept: Vec::new(),
        drawn: bayleaf_render::assets::AssetCache::new(),
    });
    crate::script_debug::play_started(session);
    #[cfg(feature = "audio")]
    if let Some(why) = sound_open.1 {
        session.say(Level::Info, why);
    }
    for problem in crate::sound::start_sources(session, None) {
        session.say(Level::Error, problem);
    }
    for problem in crate::timeline_play::start_under(session, None) {
        session.say(Level::Error, problem);
    }
    for problem in crate::cutscene_play::start_under(session, None, true) {
        session.say(Level::Error, problem);
    }
    session.say(Level::Info, crate::msg!("Play mode started: {running} of {scripts} scripts running.", running = running, scripts = scripts));
    for problem in crate::modules::problems(session) {
        session.say(Level::Info, problem);
    }
    crate::stream::update(session);
    let (navigation, navigation_problems) = crate::navigation::start(session);
    for problem in navigation_problems {
        session.say(Level::Info, problem);
    }
    if let Some(play) = session.play.as_mut() {
        play.navigation = navigation;
    }
    crate::navigation::step(session, 0.0);
    for problem in input_problems {
        session.say(Level::Error, problem);
    }
    if let Some(problem) = saved_problem {
        session
            .say(Level::Error, crate::msg!("Saved values could not be read, so play starts without them and they are not saved: {problem}", problem = problem));
    }
    crate::animation::start(session);
    #[cfg(feature = "gameplay")]
    spawn_player(session);
    #[cfg(feature = "gameplay")]
    warn_players(session);
    drain(session);
    let runtime = session.play.as_ref().map(|p| p.host.runtime());
    Ok(json!({ "scripts": scripts, "running": running, "runtime": runtime }))
}

/// Under automation every script module of `scene` must be inside the readable folders.
fn readable_modules(session: &Session, scene: &Scene) -> Result<(), CommandError> {
    let dir = session.script_dir();
    for (id, _) in scene.world_matrices() {
        for script in scene.get::<bayleaf_scene::components::Scripts>(id).map(|s| s.0.clone()).unwrap_or_default() {
            session.allowed(&dir.join(&script.module), crate::confine::Access::Read)?;
        }
    }
    Ok(())
}

/// A script host with the project's Input Map and objects' own, and its data files, before any
/// script starts, and what could not be read.
fn fresh_host(session: &Session, runtime: Runtime, models: &(ColliderModels, Vec<crate::Message>)) -> (ScriptHost, InputAssets, Vec<crate::Message>) {
    let mut problems = Vec::new();
    // Scripts that cannot run as asked are interpreted, and the console says so.
    let mut host = ScriptHost::with_runtime(runtime)
        .unwrap_or_else(|why| {
            problems.push(crate::msg!("Scripts are interpreted: {why}.", why = why));
            ScriptHost::new()
        })
        .with_natives(session.native_scripts.clone());
    // What scripts draw is kept for the views, unless this is a game.
    host.set_drawing(session.script_drawings_on());
    // Before any script loads: a module that runs many objects is split for several threads then.
    let project = crate::project_cmds::settings_of(session);
    let game = project.game;
    host.set_parallel(game.script_threads);
    host.set_fuel_per_call(game.script_fuel);
    host.set_layer_names(project.layers.all_names());
    // The gravity physics will use, for scripts; none when no physics world runs.
    let physics_runs = project.physics.enabled
        && ((cfg!(feature = "physics") && crate::modules::is_on(session, "physics"))
            || (cfg!(feature = "physics2d") && crate::modules::is_on(session, "physics2d")));
    host.set_gravity(if physics_runs { project.physics.gravity } else { [0.0; 3] });
    match project_input(session) {
        Ok(maps) => host.with_input(|set| set.project = maps.map(bayleaf_script::actions::InputState::new)),
        Err(problem) => problems.push(crate::msg!("The project's Input Map: {problem}", problem = problem)),
    }
    // The bindings the player chose in earlier plays: the project's now, objects' own as they come.
    let mut assets = InputAssets::default();
    match crate::input_cmds::read_player_bindings(session) {
        Ok(saved) => {
            if !saved.project.is_empty() {
                let not_given = host
                    .with_input(|set| set.project.as_mut().map(|state| crate::input_cmds::apply_player_bindings(state, &saved.project)).unwrap_or_default());
                for problem in not_given {
                    problems.push(crate::msg!("The player's bindings: {problem}", problem = problem));
                }
            }
            assets.kept = saved.maps;
        }
        Err(problem) => problems.push(crate::msg!("The player's bindings: {problem}", problem = problem)),
    }
    problems.extend(sync_object_input(session, &host, &mut assets));
    // Data files read as they were saved; play never writes them.
    let (data, data_problems) = crate::data_cmds::load_all(session);
    host.set_data(data);
    // The game's text and the language it starts in.
    let (text, text_problems) = crate::game_text::for_play(session);
    host.set_game_text(text);
    problems.extend(text_problems);
    // The sound groups' volumes, as the game's settings left them last time.
    let (groups, volumes_problem) = crate::sound_groups::starting(session);
    host.set_sound_volumes(crate::sound_groups::for_play(&groups));
    problems.extend(volumes_problem);
    // The save slots scripts list, load and delete.
    host.save_slots().set(crate::save_games::slots_for_scripts(session));
    problems.extend(data_problems);
    // Rays from scripts meet Tile Maps' solid tiles, as 2D physics does.
    if crate::modules::is_on(session, "tilemap") {
        host.set_tile_sets(crate::tile_cmds::tile_sets(session));
    }
    // And Mesh and Convex Colliders' models, as 3D physics does.
    host.set_collider_models(models.0.clone());
    problems.extend(models.1.iter().cloned());
    (host, assets, problems)
}

/// The shapes Mesh and Convex Colliders take from model files, each file read once, and what
/// went wrong: a collider whose model cannot be read or shaped is a box of its size, and says so.
pub(crate) fn collider_models(session: &Session) -> (ColliderModels, Vec<crate::Message>) {
    use bayleaf_render::assets::collision::ColliderMesh;
    use bayleaf_scene::components::{Collider, ColliderShape, Mesh};
    let scene = session.scene();
    let (mut models, mut problems) = (ColliderModels::new(), Vec::new());
    let mut tried = std::collections::HashSet::new();
    for (id, _) in scene.world_matrices() {
        let Some(collider) = scene.get::<Collider>(id) else { continue };
        let mesh = scene.get::<Mesh>(id);
        let (Some(key), Some(path)) = (collider.model_key(mesh), collider.model_path(mesh)) else {
            if collider.shape.from_model() {
                let name = scene.name(id).unwrap_or_default();
                problems.push(crate::msg!("{name}: its Collider takes its shape from a model, but there is none; it is a box of its size.", name = name));
            }
            continue;
        };
        if !tried.insert(key.clone()) {
            continue;
        }
        let full = session.allowed(&session.script_dir().join(path), crate::confine::Access::Read).map_err(|e| e.to_string());
        // A basic shape's file the project lacks: the engine's own copy of the shape.
        let stand_in = bayleaf_render::assets::shapes::name_of(path)
            .filter(|_| full.as_ref().is_ok_and(|full| !full.exists()))
            .and_then(bayleaf_render::assets::shapes::mesh);
        if stand_in.is_some() {
            let name = scene.name(id).unwrap_or_default();
            problems.push(crate::msg!("{name}: {path} is not there; its Collider takes the engine's own shape.", name = name, path = path));
        }
        let shape = match stand_in {
            Some(made) => Ok((*made).clone()),
            None => full.and_then(|full| match collider.model_node(mesh) {
                "" => bayleaf_render::assets::load_model(&full),
                node => bayleaf_render::assets::load_model_node(&full, node),
            }),
        }
        .and_then(|model| match collider.shape {
            ColliderShape::Convex => ColliderMesh::convex(&model.positions),
            _ => ColliderMesh::surface(&model.positions, &model.indices),
        });
        match shape {
            Ok(shape) => {
                models.insert(key, shape);
            }
            Err(why) => problems.push(crate::msg!("Collider model {path}: {why}; its colliders are boxes of their size.", path = path, why = why)),
        }
    }
    (models, problems)
}

/// The physics worlds for the playing scene, as Project Settings and the project's modules say:
/// 3D with the 3D Physics module, 2D with the 2D Physics module; `None` when the settings turn
/// physics off or neither module is on.
#[cfg(any(feature = "physics", feature = "physics2d"))]
fn build_physics(session: &Session, models: ColliderModels) -> Option<bayleaf_physics::Physics> {
    let project = crate::project_cmds::settings_of(session);
    let settings = project.physics;
    let precision = match settings.precision {
        crate::project_cmds::PhysicsPrecision::Single => bayleaf_physics::Precision::Single,
        crate::project_cmds::PhysicsPrecision::Double => bayleaf_physics::Precision::Double,
    };
    let worlds = bayleaf_physics::Worlds {
        three: cfg!(feature = "physics") && crate::modules::is_on(session, "physics"),
        two: cfg!(feature = "physics2d") && crate::modules::is_on(session, "physics2d"),
    };
    let tile_sets = if worlds.two { crate::tile_cmds::tile_sets(session) } else { Default::default() };
    let layers = bayleaf_physics::LayerTable::new(project.layers.meets());
    let (mut heightfields, mut uprights) = grounds(session, worlds.three);
    let mut surfaces = surfaces(session, worlds.three);
    if worlds.three {
        let left = bayleaf_physics::MAX_UPRIGHTS.saturating_sub(uprights.values().map(|u| u.len()).sum());
        plugin_colliders(session, None, left, (&mut heightfields, &mut surfaces, &mut uprights));
    }
    let extras = bayleaf_physics::Extras { tile_sets, layers, models, heightfields, uprights, surfaces };
    (settings.enabled && (worlds.three || worlds.two))
        .then(|| bayleaf_physics::Physics::build_with(&session.scene, settings.gravity.map(f64::from), precision, worlds, extras))
}

/// Builds the playing scene's physics again from where its objects are now (a save game loaded
/// into it), with no velocities; nothing when no physics world runs.
#[cfg(any(feature = "physics", feature = "physics2d"))]
pub(crate) fn rebuild_physics(session: &mut Session) {
    if session.play.as_ref().is_none_or(|p| p.physics.is_none()) {
        return;
    }
    let models = collider_models(session);
    let physics = build_physics(session, models.0);
    if let Some(play) = session.play.as_mut() {
        play.physics = physics;
    }
}

/// The height fields of the scene's Terrains that collide, and the upright colliders of its
/// scattered things that do, for the 3D world; none without the terrain module.
#[cfg(any(feature = "physics", feature = "physics2d"))]
fn grounds(session: &Session, three: bool) -> (bayleaf_physics::HeightFields, bayleaf_physics::Uprights) {
    #[cfg(feature = "terrain")]
    if three && crate::modules::is_on(session, "terrain") {
        let fields = crate::terrain_cmds::heightfields_of(session)
            .into_iter()
            .map(|(id, f)| (id, std::sync::Arc::new(bayleaf_physics::HeightField { heights: f.heights, samples: f.samples, size: f.size, holes: f.holes })))
            .collect();
        let uprights = crate::terrain_cmds::scatter_colliders_of(session)
            .into_iter()
            .map(|(id, things)| {
                let things = things.into_iter().map(|t| bayleaf_physics::Upright { foot: t.foot, radius: t.radius, height: t.height }).collect();
                (id, std::sync::Arc::new(things))
            })
            .collect();
        return (fields, uprights);
    }
    let _ = (session, three);
    Default::default()
}

/// Gives physics the ground of the Terrains under `roots`, which joined the playing scene after
/// its world was built (a streamed area's tiles), and the upright colliders of their scattered
/// things that collide, so they collide like those there at the start. The scattered things stay
/// within what [`crate::terrain_cmds`]'s limit for a scene leaves. The colliders plugins make for
/// the objects that joined come too.
pub(crate) fn add_grounds(session: &mut Session, roots: &[bayleaf_core::StableId]) {
    #[cfg(any(feature = "physics", feature = "physics2d"))]
    if session.play.as_ref().is_some_and(|p| p.physics.is_some()) {
        let mut under = roots.to_vec();
        let mut next = 0;
        while let Some(&id) = under.get(next) {
            under.extend_from_slice(session.scene.children(Some(id)));
            next += 1;
        }
        add_plugin_colliders(session, &under);
        #[cfg(feature = "terrain")]
        add_terrain_grounds(session, &under);
    }
    let _ = (session, roots);
}

/// The colliders plugins make for `under`, objects that joined the playing scene: their
/// geometry is made now, as the world takes them at its next step.
#[cfg(any(feature = "physics", feature = "physics2d"))]
fn add_plugin_colliders(session: &mut Session, under: &[bayleaf_core::StableId]) {
    crate::plugins::geometry::follow(session);
    let (mut fields, mut surfaces, mut uprights) = Default::default();
    let left = session.play.as_ref().and_then(|p| p.physics.as_ref()).map_or(0, |p| p.uprights_left());
    plugin_colliders(session, Some(under), left, (&mut fields, &mut surfaces, &mut uprights));
    if let Some(physics) = session.play.as_mut().and_then(|p| p.physics.as_mut()) {
        if !(fields.is_empty() && uprights.is_empty()) {
            physics.add_grounds(fields, uprights);
        }
        if !surfaces.is_empty() {
            physics.add_surfaces(surfaces);
        }
    }
}

/// The ground and upright colliders of the Terrains among `under` ([`add_grounds`]).
#[cfg(all(feature = "terrain", any(feature = "physics", feature = "physics2d")))]
fn add_terrain_grounds(session: &mut Session, under: &[bayleaf_core::StableId]) {
    if crate::modules::is_on(session, "terrain") {
        let under = under.to_vec();
        let fields: bayleaf_physics::HeightFields = crate::terrain_cmds::heightfields_among(session, &under)
            .into_iter()
            .map(|(id, f)| (id, std::sync::Arc::new(bayleaf_physics::HeightField { heights: f.heights, samples: f.samples, size: f.size, holes: f.holes })))
            .collect();
        let left = session.play.as_ref().and_then(|p| p.physics.as_ref()).map_or(0, |p| p.uprights_left());
        let uprights: bayleaf_physics::Uprights = crate::terrain_cmds::scatter_colliders_among(session, &under, left)
            .into_iter()
            .map(|(id, things)| {
                let things = things.into_iter().map(|t| bayleaf_physics::Upright { foot: t.foot, radius: t.radius, height: t.height }).collect();
                (id, std::sync::Arc::new(things))
            })
            .collect();
        if let Some(physics) = session.play.as_mut().and_then(|p| p.physics.as_mut())
            && !(fields.is_empty() && uprights.is_empty())
        {
            physics.add_grounds(fields, uprights);
        }
    }
}

/// What physics takes besides the scene's own colliders: ground, surfaces and upright colliders.
#[cfg(any(feature = "physics", feature = "physics2d"))]
type Taken<'a> = (&'a mut bayleaf_physics::HeightFields, &'a mut bayleaf_physics::Surfaces, &'a mut bayleaf_physics::Uprights);

/// The colliders plugins made for objects from their data (`plugins::geometry`), for the objects
/// `only` (every one without it): height fields and triangles, each fixed, in place of the
/// object's own Collider, and upright cylinders, at most `left` of them in all (the world's limit,
/// [`bayleaf_physics::MAX_UPRIGHTS`], less those it has); an object past it has none.
#[cfg(any(feature = "physics", feature = "physics2d"))]
fn plugin_colliders(session: &Session, only: Option<&[bayleaf_core::StableId]>, mut left: usize, (heightfields, surfaces, uprights): Taken<'_>) {
    use crate::plugins::geometry::Shape;
    for (id, _, built) in session.plugins().geometry().all() {
        if only.is_some_and(|only| !only.contains(&id)) {
            continue;
        }
        match &built.collider {
            Some(Shape::Heights { heights, samples, size, holes }) => {
                let field = bayleaf_physics::HeightField { heights: heights.to_vec(), samples: *samples, size: *size, holes: holes.clone() };
                heightfields.insert(id, std::sync::Arc::new(field));
            }
            Some(Shape::Triangles(mesh)) => {
                surfaces.insert(id, std::sync::Arc::clone(mesh));
            }
            Some(Shape::Uprights(things)) if things.len() <= left && !uprights.contains_key(&id) => {
                left -= things.len();
                let things = things.iter().map(|t| bayleaf_physics::Upright { foot: t.foot, radius: t.radius, height: t.height }).collect();
                uprights.insert(id, std::sync::Arc::new(things));
            }
            Some(Shape::Uprights(_)) | None => {}
        }
    }
}

/// The bent models that collide, for the 3D world; none without the splines module.
#[cfg(any(feature = "physics", feature = "physics2d"))]
fn surfaces(session: &Session, three: bool) -> bayleaf_physics::Surfaces {
    #[cfg(feature = "splines")]
    if three {
        return crate::spline_bend::surfaces(session).0;
    }
    let _ = (session, three);
    bayleaf_physics::Surfaces::default()
}

/// Reads a scene file of the project for play: a `.bscene`, relative to the project folder.
fn read_scene(session: &Session, relative: &str) -> Result<Scene, String> {
    if !relative.ends_with(".bscene") {
        return Err("give a .bscene file".to_owned());
    }
    let path = session.allowed(&session.script_dir().join(relative), crate::confine::Access::Read).map_err(|e| e.to_string())?;
    let scene = Scene::load(&path).map_err(|e| e.to_string())?;
    readable_modules(session, &scene).map_err(|e| e.to_string())?;
    Ok(scene)
}

/// Adds a scene read while playing to the playing scene, under `parent` (or at the top): its
/// objects join, their scripts and sounds start. Returns the new top objects.
pub(crate) fn add_scene(session: &mut Session, loaded: &Scene, parent: Option<bayleaf_core::StableId>) -> Result<Vec<bayleaf_core::StableId>, String> {
    readable_modules(session, loaded).map_err(|e| e.to_string())?;
    if session.scene.object_count() + loaded.object_count() > MAX_OBJECTS {
        return Err(format!("the scene would have more than {MAX_OBJECTS} objects"));
    }
    let objects = loaded.export(loaded.children(None)).map_err(|e| e.to_string())?;
    let roots = session.scene.import(&objects, parent, None).map_err(|e| e.to_string())?;
    add_grounds(session, &roots);
    start_scripts_of(session, &roots)?;
    for problem in crate::sound::start_sources(session, Some(&roots)) {
        session.say(Level::Error, problem);
    }
    for problem in crate::timeline_play::start_under(session, Some(&roots)) {
        session.say(Level::Error, problem);
    }
    for problem in crate::cutscene_play::start_under(session, Some(&roots), true) {
        session.say(Level::Error, problem);
    }
    drain(session);
    Ok(roots)
}

/// Loads a scene while playing. Added (`additive`), its objects join the playing scene, their
/// scripts start, and Unload Scene removes them again. Otherwise it takes the playing scene's
/// place: every script starts again with the game's state kept, and physics starts over. Stop
/// still brings back the scene as it was before play. Returns the new top objects.
///
/// In an exported game with packs (or Play with packs as exported), the packs the scene needs are
/// loaded first, on worker threads: while they are read the scene playing goes on, and the scene
/// starts when they have arrived (`crate::pack_play`). Returns `None` while it waits.
pub(crate) fn load_scene(session: &mut Session, relative: &str, additive: bool) -> Result<Option<Vec<bayleaf_core::StableId>>, String> {
    if session.play.is_none() {
        return Err("play mode is not running".to_owned());
    }
    if !relative.ends_with(".bscene") {
        return Err("give a .bscene file".to_owned());
    }
    let game = session.script_dir();
    session.allowed(&game.join(relative), crate::confine::Access::Read).map_err(|e| e.to_string())?;
    let mut packs = crate::pack::ask_for_scene(&game, relative)?;
    match crate::pack_play::scene_ready(&game, relative, &mut packs) {
        Some(Ok(())) => load_scene_now(session, relative, additive).map(Some),
        Some(Err(why)) => {
            crate::pack::release_all(&game, &crate::pack::scene_holder(relative));
            Err(why)
        }
        None => {
            crate::pack_play::wait_for(session, relative, additive, packs);
            Ok(None)
        }
    }
}

/// [`load_scene`] waiting for the scene's packs, as loading a save does.
pub(crate) fn load_scene_waiting(session: &mut Session, relative: &str, additive: bool) -> Result<Vec<bayleaf_core::StableId>, String> {
    if session.play.is_none() {
        return Err("play mode is not running".to_owned());
    }
    crate::pack::load_for_scene(&session.script_dir(), relative)?;
    load_scene_now(session, relative, additive)
}

/// Loads a scene whose packs are there: added, or in place of the playing one.
pub(crate) fn load_scene_now(session: &mut Session, relative: &str, additive: bool) -> Result<Vec<bayleaf_core::StableId>, String> {
    let loaded = read_scene(session, relative)?;
    if additive {
        let roots = add_scene(session, &loaded, None)?;
        if let Some(play) = session.play.as_mut() {
            play.loaded.push((relative.to_owned(), roots.clone()));
        }
        session.say(Level::Info, crate::msg!("Added the scene {relative}.", relative = relative));
        return Ok(roots);
    }
    replace_scene(session, relative, loaded)
}

/// The scene play mode started from, as it was then (with edits not yet saved to its file).
pub(crate) fn started_scene(session: &Session) -> Option<Scene> {
    session.play.as_ref().and_then(|play| Scene::from_doc(&play.snapshot).ok())
}

/// Plays `loaded` (read from `relative`) in place of the playing scene: scripts restart, the game
/// state stays.
pub(crate) fn replace_scene(session: &mut Session, relative: &str, loaded: Scene) -> Result<Vec<bayleaf_core::StableId>, String> {
    // What the scripts said so far reaches the console before their host goes.
    drain(session);
    // The scenes it takes the place of let their packs go; those still waiting for theirs keep them.
    let mut keep: Vec<String> = session.play.as_ref().map(|p| p.waiting.iter().map(|w| w.scene.clone()).collect()).unwrap_or_default();
    keep.push(relative.to_owned());
    crate::pack::release_scenes_except(&session.script_dir(), &keep);
    let state = session.play.as_ref().map(|p| p.host.state()).unwrap_or_default();
    session.scene = loaded;
    let input = std::sync::Arc::clone(&session.input);
    let runtime = session.play.as_ref().map_or_else(Runtime::default, |p| p.host.runtime());
    let models = collider_models(session);
    let (mut host, input_assets, problems) = fresh_host(session, runtime, &models);
    host.with_state(|s| *s = state);
    if let Some(play) = session.play.as_ref() {
        crate::pack_play::give_scripts(session, &host, &play.project_packs, &play.waiting);
    }
    let time = session.play.as_ref().map_or(0.0, |p| p.time);
    let dir = session.script_dir();
    host.load_scene(&mut session.scene, &dir, time, &input);
    #[cfg(any(feature = "physics", feature = "physics2d"))]
    let physics = build_physics(session, models.0);
    let saves = crate::save_games::PlayRecord::of(session, Some(relative.to_owned()));
    if let Some(play) = session.play.as_mut() {
        play.host = host;
        play.input_assets = input_assets;
        play.loaded.clear();
        play.saves = crate::save_games::PlayRecord { started: play.saves.started.take(), ..saves };
        crate::behaviour::reset(&mut play.behaviours);
        crate::stream::clear(play);
        #[cfg(feature = "gameplay")]
        {
            play.follow_heading = None;
        }
        #[cfg(feature = "audio")]
        play.audio.as_ref().inspect(|audio| audio.with(bayleaf_audio::Mixer::stop_all));
        #[cfg(any(feature = "physics", feature = "physics2d"))]
        {
            play.physics = physics;
        }
    }
    for problem in problems {
        session.say(Level::Error, problem);
    }
    session.say(Level::Info, crate::msg!("Loaded the scene {relative}.", relative = relative));
    for problem in crate::sound::start_sources(session, None) {
        session.say(Level::Error, problem);
    }
    for problem in crate::timeline_play::start_under(session, None) {
        session.say(Level::Error, problem);
    }
    for problem in crate::cutscene_play::start_under(session, None, true) {
        session.say(Level::Error, problem);
    }
    #[cfg(feature = "gameplay")]
    spawn_player(session);
    #[cfg(feature = "gameplay")]
    warn_players(session);
    drain(session);
    Ok(session.scene.children(None).to_vec())
}

/// Removes every scene added from `relative` while playing. Returns how many objects went.
pub(crate) fn unload_scene(session: &mut Session, relative: &str) -> Result<usize, String> {
    let play = session.play.as_mut().ok_or("play mode is not running")?;
    let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut play.loaded).into_iter().partition(|(path, _)| path == relative);
    play.loaded = kept;
    if gone.is_empty() {
        return Err(format!("{relative} was not added while playing"));
    }
    let mut removed = 0;
    for root in gone.into_iter().flat_map(|(_, roots)| roots) {
        if session.scene.contains(root) {
            removed += session.scene.delete_object(root).unwrap_or(0);
        }
    }
    crate::pack::release_all(&session.script_dir(), &crate::pack::scene_holder(relative));
    session.say(Level::Info, crate::msg!("Removed the scene {relative}.", relative = relative));
    Ok(removed)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SceneLoadParams {
    path: String,
    #[serde(default)]
    additive: bool,
}

fn scene_load_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SceneLoadParams = parse(params)?;
    match load_scene(session, &p.path, p.additive).map_err(CommandError::Failed)? {
        Some(objects) => Ok(json!({ "objects": objects, "waiting": false })),
        None => {
            let packs = session.play.as_ref().and_then(|p| p.waiting.last()).map(|w| w.packs.clone()).unwrap_or_default();
            Ok(json!({ "objects": [], "waiting": true, "packs": packs, "progress": crate::pack::progress(&packs) }))
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SceneUnloadParams {
    path: String,
}

fn scene_unload_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SceneUnloadParams = parse(params)?;
    let removed = unload_scene(session, &p.path).map_err(CommandError::Failed)?;
    Ok(json!({ "removed": removed }))
}

fn scene_list_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    parse::<NoParams>(params)?;
    let added: Vec<Value> =
        session.play.as_ref().map(|p| p.loaded.iter().map(|(path, objects)| json!({ "path": path, "objects": objects })).collect()).unwrap_or_default();
    Ok(json!({ "added": added }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConsoleReadParams {
    #[serde(default = "hundred")]
    last: usize,
    #[serde(default)]
    errors: bool,
}

fn hundred() -> usize {
    100
}

/// The newest console lines (script output, play messages, errors), oldest first.
fn console_read(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ConsoleReadParams = parse(params)?;
    let lines: Vec<&crate::ConsoleLine> = session.console().iter().filter(|l| !p.errors || l.level == Level::Error).collect();
    let start = lines.len().saturating_sub(p.last);
    Ok(json!({ "lines": lines[start..], "total": lines.len() }))
}

fn stop(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    parse::<NoParams>(params)?;
    keep_saved(session);
    let play = session.play.take().ok_or_else(|| CommandError::Said(crate::msg!("play mode is not running")))?;
    crate::pack_play::end();
    crate::script_debug::play_stopped(session);
    // The editor shows each file itself again.
    crate::language_files::forget(session);
    // Fingers down now are no one's in the next play.
    session.touch_events.clear();
    session.touch_down.clear();
    session.scene = Scene::from_doc(&play.snapshot)?;
    session.animation.clear();
    session.say(Level::Info, crate::msg!("Play mode stopped after {time} s; the scene is back as it was.", time = format!("{:.2}", play.time)));
    Ok(json!({ "time": play.time }))
}

fn pause(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    parse::<NoParams>(params)?;
    let play = session.play.as_mut().ok_or_else(|| CommandError::Said(crate::msg!("play mode is not running")))?;
    play.paused = !play.paused;
    Ok(json!({ "paused": play.paused }))
}

fn step_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: StepParams = parse(params)?;
    if !(p.seconds.is_finite() && p.seconds > 0.0 && p.seconds <= 1.0) {
        return Err(CommandError::BadParams("seconds must be more than 0 and at most 1".to_owned()));
    }
    if !(1..=MAX_STEPS).contains(&p.steps) {
        return Err(CommandError::BadParams(format!("steps must be between 1 and {MAX_STEPS}")));
    }
    for _ in 0..p.steps {
        step(session, p.seconds);
        // A breakpoint that ran stops the steps there.
        if session.is_paused() && crate::script_debug::stopped(session) {
            break;
        }
    }
    Ok(json!({ "time": session.play_time() }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InputParams {
    keys: Vec<String>,
    #[serde(default)]
    pointer: Option<[f32; 2]>,
    #[serde(default)]
    buttons: u8,
    /// `{axes: [6 numbers], buttons: [names]}`; leave out when no gamepad is connected.
    #[serde(default)]
    pad: Option<PadParams>,
    /// Mouse wheel notches turned since the last step, +up.
    #[serde(default)]
    wheel: f32,
    /// The mouse's own motion since the last step, about pixels, +Y up.
    #[serde(default)]
    motion: [f32; 2],
    /// Whether the pointer is locked to the game (as the editor or player holds it).
    #[serde(default)]
    locked: bool,
    /// The fingers on the view, each `{id, x, y}` (-1 to 1, +y up, over a view 1000 points
    /// square); a finger down before and not listed lifts.
    #[serde(default)]
    touches: Vec<FingerParams>,
    /// On-screen controls held, by element name: `{x, y, pressed}`.
    #[serde(default)]
    screen: std::collections::BTreeMap<String, ScreenParams>,
    /// Whether the gamepad can vibrate.
    #[serde(default, rename = "padVibrates")]
    pad_vibrates: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FingerParams {
    id: u64,
    x: f32,
    y: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScreenParams {
    #[serde(default)]
    x: f32,
    #[serde(default)]
    y: f32,
    #[serde(default)]
    pressed: bool,
}

/// The side of the square view that `play.input` places fingers over, in points.
const SIMULATED_VIEW: f32 = 1000.0;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PadParams {
    #[serde(default)]
    axes: [f32; 6],
    #[serde(default)]
    buttons: Vec<String>,
}

fn input(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: InputParams = parse(params)?;
    if p.keys.len() > 64 || p.keys.iter().any(|k| k.len() > 32) {
        return Err(CommandError::BadParams("at most 64 keys of at most 32 characters".to_owned()));
    }
    if p.pointer.is_some_and(|[x, y]| !(x.is_finite() && y.is_finite())) {
        return Err(CommandError::BadParams("pointer must be two finite numbers".to_owned()));
    }
    if !p.wheel.is_finite() {
        return Err(CommandError::BadParams("wheel must be a finite number".to_owned()));
    }
    if !p.motion.iter().all(|v| v.is_finite()) {
        return Err(CommandError::BadParams("motion must be two finite numbers".to_owned()));
    }
    if p.touches.len() > bayleaf_script::touch::MAX_TOUCHES || p.touches.iter().any(|f| !(f.x.is_finite() && f.y.is_finite())) {
        return Err(CommandError::BadParams(format!("touches: at most {} fingers, each at finite x and y", bayleaf_script::touch::MAX_TOUCHES)));
    }
    let mut ids: Vec<u64> = p.touches.iter().map(|f| f.id).collect();
    ids.sort_unstable();
    ids.dedup();
    if ids.len() != p.touches.len() {
        return Err(CommandError::BadParams("touches: each finger has its own id".to_owned()));
    }
    if p.screen.len() > 64
        || p.screen.iter().any(|(name, c)| name.is_empty() || name.len() > bayleaf_script::actions::MAX_SCREEN_NAME || !(c.x.is_finite() && c.y.is_finite()))
    {
        return Err(CommandError::BadParams(format!(
            "screen: at most 64 controls, named in at most {} bytes, each with finite x and y",
            bayleaf_script::actions::MAX_SCREEN_NAME
        )));
    }
    let pad = match p.pad {
        Some(pad) => {
            let mut bits = 0u32;
            for name in &pad.buttons {
                let index = bayleaf_script::PAD_BUTTONS
                    .iter()
                    .position(|b| b == name)
                    .ok_or_else(|| CommandError::BadParams(format!("unknown gamepad button {name:?}; use {}", bayleaf_script::PAD_BUTTONS.join(", "))))?;
                bits |= 1 << index;
            }
            Some(bayleaf_script::Pad { axes: pad.axes, buttons: bits })
        }
        None => None,
    };
    session.set_pad(pad);
    session.set_keys(p.keys.into_iter().collect());
    session.set_pointer(p.pointer.map(|p| p.map(|c| c.clamp(-1.0, 1.0))), p.buttons & 0b111);
    session.add_wheel(p.wheel);
    session.set_pointer_locked(p.locked);
    // As over a view 1000 points square.
    session.add_mouse_motion(p.motion, [1000.0; 2]);
    // Fingers: new ones go down, listed ones move, the others lift.
    use bayleaf_script::touch::{Phase, TouchEvent};
    let at = |x: f32, y: f32| [(x.clamp(-1.0, 1.0) + 1.0) / 2.0 * SIMULATED_VIEW, (1.0 - y.clamp(-1.0, 1.0)) / 2.0 * SIMULATED_VIEW];
    let mut events: Vec<TouchEvent> = session
        .touches_down()
        .iter()
        .filter(|(finger, _)| !p.touches.iter().any(|f| f.id == **finger))
        .map(|(finger, position)| TouchEvent { finger: *finger, phase: Phase::End, position: *position })
        .collect();
    for finger in &p.touches {
        let phase = if session.touches_down().contains_key(&finger.id) { Phase::Move } else { Phase::Start };
        events.push(TouchEvent { finger: finger.id, phase, position: at(finger.x, finger.y) });
    }
    session.add_touch_events(&events, [SIMULATED_VIEW; 2]);
    let screen = p
        .screen
        .into_iter()
        .map(|(name, c)| {
            // A stick leans at most 1 far.
            let length = c.x.hypot(c.y);
            let scale = if length > 1.0 { 1.0 / length } else { 1.0 };
            (name, bayleaf_script::ScreenControl { value: [c.x * scale, c.y * scale], pressed: c.pressed })
        })
        .collect();
    session.set_screen_controls(screen);
    session.set_pad_vibrates(p.pad_vibrates);
    Ok(json!({}))
}

fn status(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    parse::<NoParams>(params)?;
    let (scripts, running) = session.play.as_ref().map_or((0, 0), |p| (p.host.len(), p.host.running()));
    let tail: Vec<&crate::ConsoleLine> = session.console.iter().rev().take(50).rev().collect();
    Ok(json!({
        "playing": session.is_playing(),
        "paused": session.is_paused(),
        "time": session.play_time(),
        "scripts": scripts,
        "running": running,
        "particles": session.play.as_ref().map_or(0, |p| p.particles.count(None)),
        "pointerLock": session.pointer_lock_wanted(),
        "console": tail,
    }))
}

/// Advances play mode by `dt` seconds, split into steps of at most [`MAX_STEP`].
pub(crate) fn step(session: &mut Session, dt: f32) {
    let started = bayleaf_core::time::Instant::now();
    // Scripts are timed one by one only while the profiler records.
    let recording = session.profiler.is_recording();
    if let Some(play) = session.play.as_mut() {
        play.host.set_timing(recording);
    }
    crate::script_debug::step_begins(session);
    step_parts(session, dt);
    // Each script's time, and the whole step, for the profiler.
    let timings = session.play.as_mut().map(|p| p.host.take_timings()).unwrap_or_default();
    let time = session.play_time();
    session.profiler.add_scripts(timings);
    session.profiler.end_step(time, started.elapsed());
}

/// Times one part of the step for the profiler.
fn timed<T>(session: &mut Session, part: crate::profiler::Part, run: impl FnOnce(&mut Session) -> T) -> T {
    let started = bayleaf_core::time::Instant::now();
    let out = run(session);
    session.profiler.add(part, started.elapsed());
    out
}

/// The input for a step, with how far the pointer moved and the wheel turned since the last one
/// (none in the further steps of one frame, where they stay put).
fn with_motion(session: &mut Session, dt: f32) -> std::sync::Arc<bayleaf_script::Input> {
    let input = std::sync::Arc::clone(&session.input);
    let wheel = std::mem::take(&mut session.wheel);
    let (motion_raw, across) = std::mem::take(&mut session.mouse_moved);
    let touch_events = std::mem::take(&mut session.touch_events);
    let Some(play) = session.play.as_mut() else { return input };
    // The fingers' gestures in this step; a resting finger presses long as time goes by.
    let gestures = play.gestures.step(&touch_events, session.touch_view, dt);
    let touches = play.gestures.touches(session.touch_view);
    play.touched = (touches.clone(), gestures);
    let pointed = match (input.pointer, std::mem::replace(&mut play.pointer_before, input.pointer)) {
        (Some(now), Some(before)) => [now[0] - before[0], now[1] - before[1]],
        _ => [0.0; 2],
    };
    // A locked pointer stays put: the mouse's own motion moves the movement bindings instead.
    let motion = if input.pointer_locked { across } else { pointed };
    if motion == input.motion && wheel == input.wheel && motion_raw == input.motion_raw && gestures == input.gestures && touches == input.touches {
        return input;
    }
    std::sync::Arc::new(bayleaf_script::Input { motion, wheel, motion_raw, gestures, touches, ..(*input).clone() })
}

fn step_parts(session: &mut Session, dt: f32) {
    use crate::profiler::Part;
    let mut remaining = dt.max(0.0);
    while remaining > 0.0 {
        let dt = remaining.min(MAX_STEP);
        remaining -= dt;
        let input = with_motion(session, dt);
        // Objects that came or went (spawned, destroyed) get or drop their own Input Map.
        let mut assets = match session.play.as_mut() {
            Some(play) => std::mem::take(&mut play.input_assets),
            None => return,
        };
        let problems = session.play.as_ref().map(|play| sync_object_input(session, &play.host, &mut assets)).unwrap_or_default();
        if let Some(play) = session.play.as_mut() {
            play.input_assets = assets;
        }
        for problem in problems {
            session.say(Level::Error, problem);
        }
        #[cfg(feature = "gameplay")]
        let gameplay = crate::modules::is_on(session, "gameplay");
        let Some(play) = session.play.as_mut() else { return };
        play.time += f64::from(dt);
        play.host.with_input(|set| set.step(&input));
        #[cfg(any(feature = "physics", feature = "physics2d"))]
        if let Some(physics) = &play.physics {
            play.host.set_velocities(physics.velocities());
            play.host.set_grounded(physics.grounded());
            play.host.set_character_velocities(physics.character_velocities());
        }
        #[cfg(feature = "gameplay")]
        if gameplay {
            look_around(play, &session.scene, &input, dt);
            #[cfg(any(feature = "physics", feature = "physics2d"))]
            drive_players(play, &mut session.scene, &input, dt);
        }
        // Scripts read the interfaces as they show at the step's start.
        crate::interface::refresh_values(session);
        let lighting = crate::play_lighting::flat(&crate::play_lighting::current(session));
        let Some(play) = session.play.as_mut() else { return };
        play.host.set_lighting(lighting);
        crate::spline_play::before_scripts(session);
        // Scripts read the packs as they stand at the step's start.
        crate::pack_play::refresh_for_scripts(session);
        let Some(play) = session.play.as_mut() else { return };
        let scripts = bayleaf_core::time::Instant::now();
        play.host.update(&mut session.scene, dt, play.time, &input);
        session.profiler.add(Part::Scripts, scripts.elapsed());
        apply_requests(session);
        // Behaviour trees decide after the scripts, and steer their objects before physics moves them.
        timed(session, Part::Scripts, |session| crate::behaviour::step(session, dt));
        // The project's plugins' systems, after the scripts and behaviour trees decided.
        timed(session, Part::Scripts, |session| crate::plugins::step(session, dt));
        crate::navigation::step(session, dt);
        crate::spline_play::follow(session, dt);
        // Keyframe Animations pose their parts after the scripts asked to play or stop them.
        crate::timeline_play::step(session, dt);
        // Cutscenes after them, so what a cutscene poses wins in its moments.
        crate::cutscene_play::step(session, dt);
        crate::animation::step(session, dt);
        timed(session, Part::Particles, |session| {
            if let Some(play) = session.play.as_mut() {
                play.particles.step(&session.scene, dt);
            }
        });
        let physics = bayleaf_core::time::Instant::now();
        #[cfg(any(feature = "physics", feature = "physics2d"))]
        if let Some(play) = session.play.as_mut()
            && let Some(physics) = play.physics.as_mut()
        {
            let contacts = physics.step(&mut session.scene, dt);
            let named: Vec<(bayleaf_core::StableId, &str, bayleaf_core::StableId)> =
                contacts.iter().map(|c| (c.object, contact_name(c.kind), c.other)).collect();
            let far = physics.out_of_range() && !std::mem::replace(&mut play.told_far, true);
            play.host.notify(&mut session.scene, &named, play.time, &input);
            if far {
                session.log(
                    Level::Info,
                    "Warning: physics bodies are more than 10 km from the world's centre, where single precision loses accuracy; set Physics Precision to Double in Project Settings.".to_owned(),
                );
            }
            apply_requests(session);
        }
        session.profiler.add(Part::Physics, physics.elapsed());
        // The camera follows after physics moved the player.
        #[cfg(feature = "gameplay")]
        if crate::modules::is_on(session, "gameplay")
            && let Some(heading) = session.play.as_ref().and_then(|play| play.follow_heading)
            && let Some((camera, placed)) = bayleaf_gameplay::controller::follow_camera(&session.scene, heading)
        {
            let _ = session.scene.set(camera, placed);
        }
        // Frame Targets turn last, toward where their targets ended up.
        crate::frame_target::aim_all(&mut session.scene, Some(dt));
        timed(session, Part::Sound, |session| crate::sound::update(session, f64::from(dt)));
        timed(session, Part::Streaming, |session| {
            crate::stream::update(session);
            crate::pack_play::settle(session);
        });
        #[cfg(feature = "gameplay")]
        apply_rules(session);
        report_outcome(session, &input);
        let Some(play) = session.play.as_mut() else { return };
        play.since_reload_check += dt;
        if play.since_reload_check >= RELOAD_CHECK_INTERVAL {
            play.since_reload_check = 0.0;
            let reloaded = play.host.reload_changed(&mut session.scene, play.time, &input);
            for name in reloaded {
                session.say(Level::Info, crate::msg!("Reloaded {name}; its scripts restarted.", name = name));
            }
        }
        drain(session);
        // A breakpoint that ran stops play after its step: the rest of the time waits.
        if crate::script_debug::after_step(session) {
            break;
        }
    }
}

/// Moves script output and errors into the console, labelled with the object's name.
fn drain(session: &mut Session) {
    crate::pack_play::refused(session);
    crate::game_text::keep_language(session);
    crate::sound_groups::keep_volumes(session);
    crate::input_cmds::keep_bindings(session);
    let Some(play) = session.play.as_mut() else { return };
    let logs = play.host.take_logs();
    let faults: Vec<ScriptFault> = play.host.take_faults();
    let name = |session: &Session, id| session.scene.name(id).unwrap_or("Object").to_owned();
    for line in logs {
        let who = name(session, line.object);
        session.say(Level::Info, crate::msg!("[{who} · {script}] {text}", who = who, script = line.script, text = line.text));
    }
    for fault in faults {
        let who = name(session, fault.object);
        session.say(Level::Error, crate::msg!("[{who} · {script}] script stopped: {error}", who = who, script = fault.script, error = fault.error));
    }
}

/// Most objects a scene may hold while scripts spawn more.
const MAX_OBJECTS: usize = 100_000;

/// Does what scripts asked for in the last step: destroys and spawns, in order.
/// After a message sent from outside a step: what its scripts asked for, and what they logged.
pub(crate) fn after_message(session: &mut Session) {
    apply_requests(session);
    drain(session);
}

fn apply_requests(session: &mut Session) {
    let Some(play) = session.play.as_mut() else { return };
    let mut switched = false;
    for request in play.host.take_requests() {
        match request {
            Request::SetActive { by, object, active } => {
                crate::active::switch_for_script(session, by, object, active);
                switched = true;
            }
            Request::Destroy(object) => {
                if session.scene.contains(object) {
                    let _ = session.scene.delete_object(object);
                }
            }
            Request::Push { by, object, impulse } => physics_request(session, by, object, "has no dynamic Rigid Body to push", |_p| {
                #[cfg(any(feature = "physics", feature = "physics2d"))]
                return _p.physics.as_mut().map(|p| p.apply_impulse(object, impulse));
                #[cfg(not(any(feature = "physics", feature = "physics2d")))]
                return {
                    let _ = impulse;
                    None
                };
            }),
            Request::SetVelocity { by, object, velocity } => physics_request(session, by, object, "has no dynamic Rigid Body to push", |_p| {
                #[cfg(any(feature = "physics", feature = "physics2d"))]
                return _p.physics.as_mut().map(|p| p.set_velocity(object, velocity));
                #[cfg(not(any(feature = "physics", feature = "physics2d")))]
                return {
                    let _ = velocity;
                    None
                };
            }),
            Request::Walk { by, object, velocity } => physics_request(session, by, object, "has no Character to walk", |_p| {
                #[cfg(any(feature = "physics", feature = "physics2d"))]
                return _p.physics.as_mut().map(|p| p.walk(object, velocity));
                #[cfg(not(any(feature = "physics", feature = "physics2d")))]
                return {
                    let _ = velocity;
                    None
                };
            }),
            Request::CharacterVelocity { by, object, velocity, add } => physics_request(session, by, object, "has no Character to move", |_p| {
                #[cfg(any(feature = "physics", feature = "physics2d"))]
                return _p.physics.as_mut().map(|p| p.set_character_velocity(object, velocity, add));
                #[cfg(not(any(feature = "physics", feature = "physics2d")))]
                return {
                    let _ = (velocity, add);
                    None
                };
            }),
            Request::Jump { by, object, speed } => physics_request(session, by, object, "has no Character to jump", |_p| {
                // A character in the air does not jump; that is not a mistake.
                #[cfg(any(feature = "physics", feature = "physics2d"))]
                return _p.physics.as_mut().map(|p| {
                    p.jump(object, speed);
                    p.is_character(object)
                });
                #[cfg(not(any(feature = "physics", feature = "physics2d")))]
                return {
                    let _ = speed;
                    None
                };
            }),
            Request::DropThrough { by, object, seconds } => physics_request(session, by, object, "has no Character 2D to drop through", |_p| {
                #[cfg(any(feature = "physics", feature = "physics2d"))]
                return _p.physics.as_mut().map(|p| p.drop_through(object, seconds));
                #[cfg(not(any(feature = "physics", feature = "physics2d")))]
                return {
                    let _ = seconds;
                    None
                };
            }),
            Request::MoveTo { by, object, to } => crate::navigation::request(session, by, object, Some(to)),
            Request::StopMoving { by, object } => crate::navigation::request(session, by, object, None),
            Request::Vibrate { strong, weak, seconds, .. } => {
                if let Some(play) = session.play.as_mut() {
                    let asked = Vibration { strong, weak, seconds, at: play.time };
                    play.vibration = Some(asked);
                    play.vibration_wanted = Some(asked);
                }
            }
            Request::PointerLock { on, .. } => {
                if let Some(play) = session.play.as_mut() {
                    play.pointer_lock = on;
                }
                if !on {
                    session.set_pointer_locked(false);
                }
            }
            Request::Particles { object, action, .. } => {
                let Some(play) = session.play.as_mut() else { continue };
                match action {
                    bayleaf_script::ParticleAction::Play => play.particles.play(object),
                    bayleaf_script::ParticleAction::Stop => play.particles.stop(object),
                    bayleaf_script::ParticleAction::Burst(count) => play.particles.burst(&session.scene, object, count),
                }
            }
            Request::Animation { by, object, action } => crate::animation::apply_script(session, by, object, action),
            Request::Behaviour { by, object, request } => crate::behaviour::apply_script(session, by, object, request),
            Request::Interface { by, object, element, change } => crate::interface::apply(session, by, object, element, change),
            Request::PlaySound { by, object } => match crate::sound::play_object(session, object) {
                Ok(_) => crate::behaviour::script_sound(session, object, None),
                Err(error) => sound_problem(session, by, object, &error),
            },
            Request::StopSound { by, object } => {
                if let Err(error) = crate::sound::stop_object(session, object) {
                    sound_problem(session, by, object, &error);
                }
            }
            Request::Cutscene { by, object, action } => {
                if let Err(error) = crate::cutscene_play::act(session, object, action) {
                    let who = session.scene.name(by).unwrap_or("Object").to_owned();
                    let target = session.scene.name(object).unwrap_or("Object").to_owned();
                    session
                        .say(Level::Error, crate::msg!("[{who}] cannot change the cutscene of {target}: {error}", who = who, target = target, error = error));
                }
            }
            Request::KeyframeAnimation { by, object, play } => {
                if let Err(error) = crate::timeline_play::set_playing(session, object, play) {
                    let who = session.scene.name(by).unwrap_or("Object").to_owned();
                    let target = session.scene.name(object).unwrap_or("Object").to_owned();
                    session.say(
                        Level::Error,
                        crate::msg!(
                            "[{who}] cannot {value} the Keyframe Animation of {target}: {error}",
                            who = who,
                            value = if play { "play" } else { "stop" },
                            target = target,
                            error = error
                        ),
                    );
                }
            }
            Request::PlaySoundAt { by, path, position, volume } => match crate::sound::play_at(session, &path, position, volume) {
                Ok(_) => crate::behaviour::script_sound(session, by, Some(position)),
                Err(error) => {
                    let who = session.scene.name(by).unwrap_or("Object").to_owned();
                    session.say(Level::Error, crate::msg!("[{who}] cannot play {path}: {error}", who = who, path = path, error = error));
                }
            },
            Request::LoadScene { by, path, additive } => {
                if let Err(error) = load_scene(session, &path, additive) {
                    let who = session.scene.name(by).unwrap_or("Object").to_owned();
                    session.say(Level::Error, crate::msg!("[{who}] could not load the scene {path}: {error}", who = who, path = path, error = error));
                }
            }
            Request::LoadPack { by, name } => crate::pack_play::by_script(session, by, &name, true),
            Request::UnloadPack { by, name } => crate::pack_play::by_script(session, by, &name, false),
            Request::UnloadScene { by, path } => {
                if let Err(error) = unload_scene(session, &path) {
                    let who = session.scene.name(by).unwrap_or("Object").to_owned();
                    session.say(Level::Error, crate::msg!("[{who}] could not unload the scene {path}: {error}", who = who, path = path, error = error));
                }
            }
            Request::Spawn { by, prefab, position } => {
                if let Err(error) = spawn(session, &prefab, position) {
                    let who = session.scene.name(by).unwrap_or("Object").to_owned();
                    session.say(Level::Error, crate::msg!("[{who}] could not spawn {prefab}: {error}", who = who, prefab = prefab, error = error));
                }
            }
            Request::SetLayer { by, object, layer } => {
                if let Err(error) = crate::layers::put_on(&mut session.scene, object, layer) {
                    let who = session.scene.name(by).unwrap_or("Object").to_owned();
                    let target = session.scene.name(object).unwrap_or("Object").to_owned();
                    session.say(
                        Level::Error,
                        crate::msg!("[{who}] could not put {target} on layer {layer}: {error}", who = who, target = target, layer = layer, error = error),
                    );
                }
            }
            Request::SetLighting { by, field, value } => crate::play_lighting::apply(session, by, &field, value),
            Request::SpriteImage { by, object, image } => {
                if let Err(error) = crate::sheets::show_image(session, object, &image) {
                    let who = session.scene.name(by).unwrap_or("Object").to_owned();
                    let target = session.scene.name(object).unwrap_or("Object").to_owned();
                    session.say(
                        Level::Error,
                        crate::msg!(
                            "[{who}] could not show {image} on the Sprite of {target}: {error}",
                            who = who,
                            image = image,
                            target = target,
                            error = error
                        ),
                    );
                }
            }
            asked @ (Request::SaveSlot { .. } | Request::LoadSlot { .. } | Request::DeleteSlot { .. }) => crate::save_games::script_request(session, asked),
            Request::RefreshPicture { by, object } => {
                // As `picture.refresh` asks: a camera whose Camera Picture is on draws it again.
                if let Err(error) = crate::picture_cmds::ask_refresh(session, Some(object)) {
                    let who = session.scene.name(by).unwrap_or("Object").to_owned();
                    session.say(Level::Error, crate::msg!("[{who}] could not draw a Camera Picture again: {error}", who = who, error = error));
                }
            }
            Request::SetField { by, object, component, field, value } => {
                // The field keeps its shape (a colour keeps its alpha, a choice its name); the component checks the value.
                let updated = session.scene.component(object, component).ok().and_then(|mut current| {
                    let new = bayleaf_script::with_component_field(component, &field, current.get(&field)?, value)?;
                    current[field.as_str()] = new;
                    Some(current)
                });
                let result = match updated {
                    Some(value) => session.scene.set_component(object, component, value).map_err(|e| e.to_string()),
                    None => Err(format!("it has no {component} field {field}")),
                };
                if let Err(error) = result {
                    let who = session.scene.name(by).unwrap_or("Object").to_owned();
                    let target = session.scene.name(object).unwrap_or("Object").to_owned();
                    session.say(
                        Level::Error,
                        crate::msg!(
                            "[{who}] could not set {field} of {target}'s {component}: {error}",
                            who = who,
                            field = field,
                            target = target,
                            component = component,
                            error = error
                        ),
                    );
                }
            }
        }
    }
    if switched {
        crate::active::settle(session);
    }
}

/// Says once per play session why a script's sound request did nothing.
fn sound_problem(session: &mut Session, by: bayleaf_core::StableId, object: bayleaf_core::StableId, error: &str) {
    let who = session.scene.name(by).unwrap_or("Object").to_owned();
    let target = session.scene.name(object).unwrap_or("Object").to_owned();
    session.say(Level::Error, crate::msg!("[{who}] cannot play the sound of {target}: {error}", who = who, target = target, error = error));
}

/// Applies a script's push or velocity change: `apply` gives `None` without physics (a build
/// without it, or a project that turns it off; said once per play session) and `Some(false)` when
/// the object cannot take it (`missing` says why).
fn physics_request(
    session: &mut Session,
    by: bayleaf_core::StableId,
    object: bayleaf_core::StableId,
    missing: &str,
    apply: impl FnOnce(&mut Play) -> Option<bool>,
) {
    let Some(play) = session.play.as_mut() else { return };
    let who = session.scene.name(by).unwrap_or("Object").to_owned();
    match apply(play) {
        Some(true) => {}
        Some(false) => {
            let target = session.scene.name(object).unwrap_or("Object").to_owned();
            session.say(Level::Error, crate::msg!("[{who}] {target} {missing}", who = who, target = target, missing = missing));
        }
        None => {
            if std::mem::replace(&mut play.told_no_physics, true) {
                return;
            }
            let why =
                if cfg!(any(feature = "physics", feature = "physics2d")) { "physics is off in the project settings" } else { "this build has no physics" };
            session.say(Level::Error, crate::msg!("[{who}] {why}; impulses and velocities do nothing", who = who, why = why));
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RaycastParams {
    origin: [f64; 3],
    direction: [f64; 3],
    #[serde(default = "default_ray_distance")]
    distance: f64,
    #[serde(default)]
    all: bool,
    layers: Option<Vec<crate::layers::LayerRef>>,
}

/// The most hits or objects a physics query gives back.
#[cfg(any(feature = "physics", feature = "physics2d"))]
const MAX_FOUND: usize = 1000;

fn default_ray_distance() -> f64 {
    1000.0
}

fn physics_raycast(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: RaycastParams = parse(params)?;
    let finite = p.origin.iter().chain(&p.direction).all(|v| v.is_finite()) && p.distance.is_finite() && p.distance >= 0.0;
    if !finite || p.direction.iter().all(|v| *v == 0.0) {
        return Err(CommandError::BadParams("give a finite origin, a direction that is not zero, and a distance of 0 or more".to_owned()));
    }
    let layers = crate::project_cmds::settings_of(session).layers.mask(p.layers.as_deref())?;
    cast(session, p, layers)
}

#[cfg(any(feature = "physics", feature = "physics2d"))]
fn cast(session: &mut Session, p: RaycastParams, layers: u32) -> Result<Value, CommandError> {
    use bayleaf_core::math::DVec3;
    let (origin, direction) = (DVec3::from(p.origin), DVec3::from(p.direction));
    if p.all {
        let hits = query_physics(session, |physics| Some(physics.raycast_all(origin, direction, p.distance, looking_on(layers), MAX_FOUND)))?;
        return Ok(hits_value(session, hits.unwrap_or_default()));
    }
    let hit = query_physics(session, |physics| physics.raycast(origin, direction, p.distance, looking_on(layers)))?;
    Ok(hit_value(session, hit))
}

/// A physics query looking on the layers `layers` has bits for.
#[cfg(any(feature = "physics", feature = "physics2d"))]
fn looking_on(layers: u32) -> bayleaf_physics::Filter {
    bayleaf_physics::Filter { layers, ..bayleaf_physics::Filter::ALL }
}

/// Every hit of a ray or a cast shape, as a command gives them back.
#[cfg(any(feature = "physics", feature = "physics2d"))]
fn hits_value(session: &Session, hits: Vec<bayleaf_physics::RayHit>) -> Value {
    let hits: Vec<Value> = hits
        .into_iter()
        .map(|hit| {
            json!({
                "object": hit.object,
                "name": session.scene.name(hit.object),
                "distance": hit.distance,
                "point": hit.point.to_array(),
                "normal": hit.normal.to_array(),
            })
        })
        .collect();
    json!({ "hits": hits })
}

/// Asks the playing physics, or outside play the scene as it is, and gives back the answer.
#[cfg(any(feature = "physics", feature = "physics2d"))]
pub(crate) fn query_physics<T>(session: &Session, ask: impl FnOnce(&bayleaf_physics::Physics) -> Option<T>) -> Result<Option<T>, CommandError> {
    Ok(match session.play.as_ref().and_then(|play| play.physics.as_ref()) {
        Some(physics) => ask(physics),
        None => {
            if !crate::project_cmds::settings_of(session).physics.enabled {
                return Err(CommandError::Said(crate::msg!("physics is off in the project settings")));
            }
            build_physics(session, collider_models(session).0).and_then(|physics| ask(&physics))
        }
    })
}

/// What a ray or a cast shape hit, as a command gives it back.
#[cfg(any(feature = "physics", feature = "physics2d"))]
fn hit_value(session: &Session, hit: Option<bayleaf_physics::RayHit>) -> Value {
    match hit {
        Some(hit) => json!({
            "hit": true,
            "object": hit.object,
            "name": session.scene.name(hit.object),
            "distance": hit.distance,
            "point": hit.point.to_array(),
            "normal": hit.normal.to_array(),
        }),
        None => json!({ "hit": false }),
    }
}

#[cfg(not(any(feature = "physics", feature = "physics2d")))]
fn cast(_: &mut Session, p: RaycastParams, layers: u32) -> Result<Value, CommandError> {
    let _ = (p.distance, p.all, layers);
    Err(CommandError::Said(crate::msg!("this build has no physics")))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CastShapeParams {
    shape: String,
    radius: Option<f64>,
    size: Option<[f64; 3]>,
    height: Option<f64>,
    #[serde(default)]
    rotation: [f64; 3],
    origin: [f64; 3],
    direction: [f64; 3],
    #[serde(default = "default_ray_distance")]
    distance: f64,
    #[serde(default)]
    all: bool,
    layers: Option<Vec<crate::layers::LayerRef>>,
}

/// The kind of shape a `physics.castShape` asks for. Its sizes go with it, as halves: a ball's
/// radius, a box's half size, or a capsule's half straight height and radius.
#[derive(Clone, Copy, Debug)]
enum CastShapeKind {
    Ball,
    Box,
    Capsule,
}

fn physics_cast_shape(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: CastShapeParams = parse(params)?;
    let finite = p.origin.iter().chain(&p.direction).chain(&p.rotation).all(|v| v.is_finite()) && p.distance.is_finite() && p.distance >= 0.0;
    if !finite || p.direction.iter().all(|v| *v == 0.0) {
        return Err(CommandError::BadParams("give a finite origin and rotation, a direction that is not zero, and a distance of 0 or more".to_owned()));
    }
    let shape = shape_asked(&p.shape, p.radius, p.size, p.height)?;
    let layers = crate::project_cmds::settings_of(session).layers.mask(p.layers.as_deref())?;
    cast_shape(session, shape, &p, layers)
}

/// The shape a `physics.castShape` or `physics.overlap` asks for, with its sizes as halves.
fn shape_asked(shape: &str, radius: Option<f64>, size: Option<[f64; 3]>, height: Option<f64>) -> Result<(CastShapeKind, [f64; 3]), CommandError> {
    let positive = |v: Option<f64>, what: &str| match v {
        Some(v) if v.is_finite() && v > 0.0 => Ok(v),
        _ => Err(CommandError::BadParams(format!("a {shape} needs a {what} above 0"))),
    };
    let unused = |given: bool, what: &str| if given { Err(CommandError::BadParams(format!("a {shape} has no {what}"))) } else { Ok(()) };
    Ok(match shape {
        "ball" => {
            unused(size.is_some(), "size")?;
            unused(height.is_some(), "height")?;
            (CastShapeKind::Ball, [positive(radius, "radius")?, 0.0, 0.0])
        }
        "box" => {
            unused(radius.is_some(), "radius")?;
            unused(height.is_some(), "height")?;
            let size = size.filter(|s| s.iter().all(|v| v.is_finite() && *v > 0.0));
            let size = size.ok_or_else(|| CommandError::BadParams("a box needs a size of three numbers above 0".to_owned()))?;
            (CastShapeKind::Box, size.map(|v| v * 0.5))
        }
        "capsule" => {
            unused(size.is_some(), "size")?;
            let radius = positive(radius, "radius")?;
            let height = positive(height, "height")?;
            (CastShapeKind::Capsule, [(height * 0.5 - radius).max(0.0), radius, 0.0])
        }
        other => return Err(CommandError::BadParams(format!("there is no shape {other:?}; the shapes are ball, box and capsule"))),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OverlapParams {
    shape: String,
    radius: Option<f64>,
    size: Option<[f64; 3]>,
    height: Option<f64>,
    #[serde(default)]
    rotation: [f64; 3],
    origin: [f64; 3],
    layers: Option<Vec<crate::layers::LayerRef>>,
}

fn physics_overlap(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: OverlapParams = parse(params)?;
    if !p.origin.iter().chain(&p.rotation).all(|v| v.is_finite()) {
        return Err(CommandError::BadParams("give a finite origin and rotation".to_owned()));
    }
    let shape = shape_asked(&p.shape, p.radius, p.size, p.height)?;
    let layers = crate::project_cmds::settings_of(session).layers.mask(p.layers.as_deref())?;
    overlap(session, shape, &p, layers)
}

/// The physics shape of a shape asked for, and the turn its rotation in degrees gives.
#[cfg(any(feature = "physics", feature = "physics2d"))]
fn physics_shape((kind, size): (CastShapeKind, [f64; 3]), rotation: [f64; 3]) -> (bayleaf_physics::CastShape, bayleaf_core::math::DQuat) {
    use bayleaf_core::math::DVec3;
    use bayleaf_physics::CastShape;
    let shape = match kind {
        CastShapeKind::Ball => CastShape::Ball(size[0]),
        CastShapeKind::Box => CastShape::Box(DVec3::from(size)),
        CastShapeKind::Capsule => CastShape::Capsule(size[0], size[1]),
    };
    let turn = bayleaf_scene::components::Transform { position: [0.0; 3], rotation: rotation.map(|v| v as f32), scale: [1.0; 3] }
        .matrix()
        .to_scale_rotation_translation()
        .1;
    (shape, turn)
}

#[cfg(any(feature = "physics", feature = "physics2d"))]
fn overlap(session: &mut Session, shape: (CastShapeKind, [f64; 3]), p: &OverlapParams, layers: u32) -> Result<Value, CommandError> {
    let (shape, rotation) = physics_shape(shape, p.rotation);
    let centre = bayleaf_core::math::DVec3::from(p.origin);
    let found = query_physics(session, |physics| Some(physics.overlap(shape, centre, rotation, looking_on(layers), MAX_FOUND)))?.unwrap_or_default();
    let objects: Vec<Value> = found.into_iter().map(|id| json!({"object": id, "name": session.scene.name(id)})).collect();
    Ok(json!({ "objects": objects }))
}

#[cfg(not(any(feature = "physics", feature = "physics2d")))]
fn overlap(_: &mut Session, shape: (CastShapeKind, [f64; 3]), p: &OverlapParams, layers: u32) -> Result<Value, CommandError> {
    let _ = (shape, p.rotation, layers);
    Err(CommandError::Said(crate::msg!("this build has no physics")))
}

#[cfg(any(feature = "physics", feature = "physics2d"))]
fn cast_shape(session: &mut Session, shape: (CastShapeKind, [f64; 3]), p: &CastShapeParams, layers: u32) -> Result<Value, CommandError> {
    use bayleaf_core::math::DVec3;
    let (shape, rotation) = physics_shape(shape, p.rotation);
    let (origin, direction) = (DVec3::from(p.origin), DVec3::from(p.direction));
    if p.all {
        let hits = query_physics(session, |physics| {
            Some(physics.shape_cast_all(shape, origin, rotation, direction, p.distance, looking_on(layers)).take(MAX_FOUND).collect())
        })?;
        return Ok(hits_value(session, hits.unwrap_or_default()));
    }
    let hit = query_physics(session, |physics| physics.shape_cast(shape, origin, rotation, direction, p.distance, looking_on(layers)))?;
    Ok(hit_value(session, hit))
}

#[cfg(not(any(feature = "physics", feature = "physics2d")))]
fn cast_shape(_: &mut Session, shape: (CastShapeKind, [f64; 3]), p: &CastShapeParams, layers: u32) -> Result<Value, CommandError> {
    let _ = (shape, p.distance, p.all, layers);
    Err(CommandError::Said(crate::msg!("this build has no physics")))
}

/// Input Map assets read in a play session, by path: their maps, or why they could not be read;
/// and the bindings a player chose for objects' own, by the asset's path, as last kept.
#[derive(Default)]
pub(crate) struct InputAssets {
    maps: std::collections::HashMap<String, Result<std::sync::Arc<bayleaf_script::actions::InputMaps>, String>>,
    kept: std::collections::BTreeMap<String, std::collections::BTreeMap<String, Vec<String>>>,
    /// The scene's structure and number of objects when the objects' Input Maps last matched their
    /// components: they match until either changes, so a step does not look at every object.
    synced: Option<(u64, usize)>,
}

/// What the player's bindings now are, for the objects with these Input Maps that come later in
/// this play.
pub(crate) fn remember_bindings(session: &mut Session, changes: &crate::input_cmds::BindingChanges) {
    let Some(play) = session.play.as_mut() else { return };
    for (asset, overrides) in changes {
        let Some(asset) = asset else { continue };
        if overrides.is_empty() {
            play.input_assets.kept.remove(asset);
        } else {
            play.input_assets.kept.insert(asset.clone(), overrides.clone());
        }
    }
}

/// The project's Input Map: the asset Project Settings names, actions still in an old project
/// file, or for a scene outside any project the usual controls. `None` when the project has none.
pub(crate) fn project_input(session: &Session) -> Result<Option<std::sync::Arc<bayleaf_script::actions::InputMaps>>, String> {
    if session.project_dir().is_none() {
        return crate::input_cmds::InputAsset::starter().maps().map(|m| Some(std::sync::Arc::new(m)));
    }
    let settings = crate::project_cmds::settings_of(session).input;
    if settings.map.is_empty() {
        return match settings.legacy_asset() {
            Some(asset) => asset.maps().map(|m| Some(std::sync::Arc::new(m))),
            None => Ok(None),
        };
    }
    crate::input_cmds::load_maps(session, std::path::Path::new(&settings.map)).map(Some)
}

/// Gives each object with an Input Map component its own map state (starting with the
/// component's map when it names one), and drops those of objects that are gone. Returns what
/// went wrong with assets read for the first time and with starting maps.
fn sync_object_input(session: &Session, host: &ScriptHost, assets: &mut InputAssets) -> Vec<crate::Message> {
    let mut problems = Vec::new();
    let shape = (session.scene.structure(), session.scene.object_count());
    if assets.synced == Some(shape) {
        return problems;
    }
    assets.synced = Some(shape);
    // A scene without Input Maps is not walked.
    let wanted: Vec<(bayleaf_core::StableId, bayleaf_scene::components::InputMap)> = if session.scene.any_has::<bayleaf_scene::components::InputMap>() {
        session
            .scene
            .world_matrices()
            .into_iter()
            .filter_map(|(id, _)| session.scene.get::<bayleaf_scene::components::InputMap>(id).filter(|c| !c.asset.is_empty()).map(|c| (id, c.clone())))
            .collect()
    } else {
        Vec::new()
    };
    host.with_input(|set| {
        set.objects.retain(|id, _| wanted.iter().any(|(w, _)| w == id));
        set.assets.retain(|id, _| wanted.iter().any(|(w, _)| w == id));
        for (id, component) in wanted {
            if set.objects.contains_key(&id) {
                continue;
            }
            let maps = assets.maps.entry(component.asset.clone()).or_insert_with(|| {
                let loaded = crate::input_cmds::load_maps(session, std::path::Path::new(&component.asset));
                if let Err(problem) = &loaded {
                    problems.push(crate::msg!("Input Map {asset}: {problem}", asset = component.asset, problem = problem));
                }
                loaded
            });
            let Ok(maps) = maps else { continue };
            let mut state = bayleaf_script::actions::InputState::new(std::sync::Arc::clone(maps));
            if !component.start.is_empty() && !state.set_active(&component.start) {
                let name = session.scene.name(id).unwrap_or("Object");
                problems.push(crate::msg!(
                    "[{name}] Input Map {asset} has no map {start}; it starts with {state}",
                    name = name,
                    asset = component.asset,
                    start = component.start,
                    state = state.active()
                ));
            }
            // The bindings a player chose for objects with this Input Map.
            if let Some(saved) = assets.kept.get(&component.asset) {
                for problem in crate::input_cmds::apply_player_bindings(&mut state, saved) {
                    problems.push(crate::msg!("The player's bindings for {asset}: {problem}", asset = component.asset, problem = problem));
                }
            }
            set.objects.insert(id, state);
            set.assets.insert(id, component.asset);
        }
    });
    problems
}

/// Player Control: the following camera's heading, turned by the followed player's look actions.
#[cfg(feature = "gameplay")]
fn look_around(play: &mut Play, scene: &Scene, input: &bayleaf_script::Input, dt: f32) {
    use bayleaf_gameplay::controller::{LOOK_LEFT, LOOK_RIGHT, followed, look, start_heading};
    let Some(target) = followed(scene) else {
        play.follow_heading = None;
        return;
    };
    let heading = *play.follow_heading.get_or_insert_with(|| start_heading(scene));
    let ((held_left, moved_left), (held_right, moved_right)) =
        play.host.with_input(|set| set.of(target).map_or(((0.0, 0.0), (0.0, 0.0)), |maps| (maps.turn(LOOK_LEFT, input), maps.turn(LOOK_RIGHT, input))));
    play.follow_heading = Some(look(heading, held_left - held_right, moved_left - moved_right, dt));
}

/// Player Control: says in the console what keeps it from steering each object that has it.
#[cfg(feature = "gameplay")]
fn warn_players(session: &mut Session) {
    if !crate::modules::is_on(session, "gameplay") {
        return;
    }
    let Some(play) = session.play.as_ref() else { return };
    let scene = &session.scene;
    let said: Vec<crate::Message> = scene
        .world_matrices()
        .into_iter()
        .filter(|(id, _)| scene.get::<bayleaf_scene::components::PlayerControl>(*id).is_some())
        .flat_map(|(id, _)| {
            let name = scene.name(id).unwrap_or("Object").to_owned();
            let problems = play.host.with_input(|set| crate::player::check(scene, id, set.of(id)));
            problems.into_iter().map(move |problem| crate::msg!("[{name}] Player Control: {problem}", name = name, problem = problem))
        })
        .collect();
    for message in said {
        session.say(Level::Info, message);
    }
}

/// Player Control: steers each controlled Character with the input actions.
#[cfg(all(any(feature = "physics", feature = "physics2d"), feature = "gameplay"))]
fn drive_players(play: &mut Play, scene: &mut Scene, input: &bayleaf_script::Input, dt: f32) {
    let Some(physics) = play.physics.as_mut() else { return };
    // Each player reads its own Input Map when it has one, else the project's.
    let commands = play.host.with_input(|set| {
        let value = |id, name: &str| set.of(id).map_or(0.0, |maps| maps.value(name, input));
        let pressed = |id, name: &str| set.of(id).is_some_and(|maps| maps.pressed(name));
        bayleaf_gameplay::controller::drive(scene, play.follow_heading, dt, &value, &pressed)
    });
    for command in commands {
        physics.walk(command.object, command.walk);
        if let Some(speed) = command.jump {
            physics.jump(command.object, speed);
        }
        if let Some(yaw) = command.facing
            && let Some(mut transform) = scene.get::<bayleaf_scene::components::Transform>(command.object).cloned()
        {
            transform.rotation[1] = yaw;
            let _ = scene.set(command.object, transform);
        }
    }
}

/// Game Rules: places the player prefab at the Player Start when the scene has no player yet.
#[cfg(feature = "gameplay")]
fn spawn_player(session: &mut Session) {
    if !crate::modules::is_on(session, "gameplay") {
        return;
    }
    let Some(rules) = bayleaf_gameplay::rules::rules(&session.scene) else { return };
    if rules.player_prefab.is_empty() || !bayleaf_gameplay::rules::players(&session.scene).is_empty() {
        return;
    }
    let start = bayleaf_gameplay::rules::start(&session.scene);
    let placed = spawn_with(session, &rules.player_prefab, (None, &[]), |transform| {
        let scale = transform.scale;
        *transform = bayleaf_scene::components::Transform::from_matrix(start);
        transform.scale = scale;
    });
    if let Err(error) = placed {
        session.say(
            Level::Error,
            crate::msg!("Game Rules could not place the player {player_prefab}: {error}", player_prefab = rules.player_prefab, error = error),
        );
    }
}

/// Game Rules each step: fallen players start over at the Player Start; the time limit ends the game.
#[cfg(feature = "gameplay")]
fn apply_rules(session: &mut Session) {
    if !crate::modules::is_on(session, "gameplay") {
        return;
    }
    let Some(rules) = bayleaf_gameplay::rules::rules(&session.scene) else { return };
    let mut restarted = Vec::new();
    for id in bayleaf_gameplay::rules::fallen(&session.scene, &rules) {
        let Some(placed) = bayleaf_gameplay::rules::placed_at_start(&session.scene, id) else { continue };
        let _ = session.scene.set(id, placed);
        #[cfg(any(feature = "physics", feature = "physics2d"))]
        if let (Some(play), Some(world)) = (session.play.as_mut(), session.scene.world_matrix(id))
            && let Some(physics) = play.physics.as_mut()
        {
            physics.teleport(id, world);
        }
        restarted.push(session.scene.name(id).unwrap_or("Player").to_owned());
    }
    for name in restarted {
        session.say(Level::Info, crate::msg!("[{name}] fell and starts over at the Player Start", name = name));
    }
    let Some(play) = session.play.as_mut() else { return };
    if bayleaf_gameplay::rules::time_up(&rules, play.time) {
        let won = rules.time_up == bayleaf_scene::components::TimeUp::Win;
        play.host.with_state(|state| state.end(won));
    }
}

/// Announces the end of the game once: in the console and to every script (gameWon or gameLost).
fn report_outcome(session: &mut Session, input: &std::sync::Arc<bayleaf_script::Input>) {
    let Some(play) = session.play.as_mut() else { return };
    let Some(won) = play.host.with_state(|state| state.outcome) else { return };
    if std::mem::replace(&mut play.told_outcome, true) {
        return;
    }
    play.host.broadcast(&mut session.scene, if won { "gameWon" } else { "gameLost" }, 0.0, play.time, input);
    session.say(Level::Info, if won { crate::msg!("Game won.") } else { crate::msg!("Game lost.") });
    apply_requests(session);
    keep_saved(session);
}

impl Session {
    /// The lighting scripts gave the scene while it plays, which the views draw in place of its
    /// asset's; `None` until one changes it.
    pub fn play_lighting(&self) -> Option<std::sync::Arc<bayleaf_scene::lighting::Lighting>> {
        self.play.as_ref().and_then(|p| p.lighting.clone())
    }

    /// The scene's particles while it plays.
    pub fn particles(&self) -> Option<&bayleaf_particles::Particles> {
        self.play.as_ref().map(|p| &p.particles)
    }

    /// The game's state while it plays: the game's values, each player's, the saved ones and how
    /// the game ended. `None` outside play mode.
    pub fn game_state(&self) -> Option<bayleaf_script::GameState> {
        self.play.as_ref().map(|play| play.host.state())
    }

    /// Writes the saved values now when scripts changed them, as stopping does: for a player that
    /// may be closed without stopping the game (a browser tab).
    pub fn keep_saved_values(&mut self) {
        keep_saved(self);
    }
}

/// Writes the saved values to the project when scripts changed them. Outside a project they last
/// for this play only, which the console says once.
fn keep_saved(session: &mut Session) {
    let Some(play) = session.play.as_mut() else { return };
    let saved = play.host.with_state(|state| state.saved.clone());
    let Some(on_disk) = play.saved_on_disk.as_mut() else { return };
    if *on_disk == saved {
        return;
    }
    *on_disk = saved.clone();
    if session.project_dir().is_none() {
        session.say(Level::Info, crate::msg!("Saved values are kept only in a project; open or make one to keep them between plays."));
        return;
    }
    if let Err(error) = crate::saved::write_saved(session, &saved) {
        session.say(Level::Error, crate::msg!("Saved values could not be written: {error}", error = error));
    }
}

/// The game's state as JSON: the game's values, each player's, the saved ones and how the game
/// ended, the values only those whose names start with `prefix`. Outside play mode only saved
/// values exist, as the project holds them.
fn state_json(session: &Session, prefix: &str) -> Value {
    let (state, problem) = match session.play.as_ref() {
        Some(play) => (play.host.state(), None),
        None => match crate::saved::read_saved(session) {
            Ok(saved) => (bayleaf_script::GameState { saved, ..Default::default() }, None),
            Err(problem) => (bayleaf_script::GameState::default(), Some(problem)),
        },
    };
    let starting = |values: &std::collections::BTreeMap<String, f64>| -> std::collections::BTreeMap<String, f64> {
        values.iter().filter(|(name, _)| name.starts_with(prefix)).map(|(name, value)| (name.clone(), *value)).collect()
    };
    let players: Vec<Value> =
        state.players.iter().map(|(id, values)| json!({ "object": id, "name": session.scene.name(*id), "values": starting(values) })).collect();
    let outcome = state.outcome.map(|won| if won { "won" } else { "lost" });
    let file = crate::saved::saved_path(session);
    json!({
        "playing": session.is_playing(),
        "game": starting(&state.game),
        "players": players,
        "saved": starting(&state.saved),
        "savedFile": file,
        "savedProblem": problem,
        "outcome": outcome,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StateParams {
    /// Only the values whose names start with it.
    #[serde(default)]
    prefix: String,
}

fn game_state(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: StateParams = parse(params)?;
    Ok(state_json(session, &p.prefix))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StateSetParams {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    value: Option<f64>,
    /// Several values at once, in place of `name` and `value`.
    #[serde(default)]
    values: Option<std::collections::BTreeMap<String, f64>>,
    /// A player object; the game's own state when left out.
    #[serde(default)]
    player: Option<bayleaf_core::StableId>,
    /// A saved value, kept between plays.
    #[serde(default)]
    saved: bool,
}

fn game_state_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: StateSetParams = parse(params)?;
    let scope = match (p.player, p.saved) {
        (Some(_), true) => return Err(CommandError::BadParams("give player or saved, not both".to_owned())),
        (Some(player), false) if session.scene.get::<bayleaf_scene::components::PlayerControl>(player).is_none() => {
            return Err(CommandError::BadParams(format!("{player} is not a player (an object with Player Control)")));
        }
        (Some(player), false) => bayleaf_script::Scope::Player(player),
        (None, true) => bayleaf_script::Scope::Saved,
        (None, false) => bayleaf_script::Scope::Game,
    };
    let values: Vec<(String, f64)> = match (p.name, p.value, p.values) {
        (Some(name), Some(value), None) => vec![(name, value)],
        (None, None, Some(values)) if !values.is_empty() => values.into_iter().collect(),
        _ => return Err(CommandError::BadParams("give name and value, or values: {name: number}".to_owned())),
    };
    let play = session.play.as_mut().ok_or_else(|| CommandError::Said(crate::msg!("the game state exists only in play mode")))?;
    // All or none: a name or number that does not fit, or a full state, sets nothing.
    let set = play.host.with_state(|state| {
        let before = state.clone();
        let fits = values.iter().all(|(name, value)| state.set(scope, name, *value));
        if !fits {
            *state = before;
        }
        fits
    });
    if !set {
        return Err(CommandError::BadParams(format!(
            "give a name of 1 to 64 bytes and a finite number; a state holds at most {} values",
            bayleaf_script::MAX_STATE_VALUES
        )));
    }
    Ok(state_json(session, ""))
}

/// Forgets the project's saved values, and in play mode the ones the game holds.
fn game_saved_clear(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    parse::<NoParams>(params)?;
    let removed = crate::saved::clear_saved(session).map_err(CommandError::Failed)?;
    if let Some(play) = session.play.as_mut() {
        play.host.with_state(|state| state.saved.clear());
        play.saved_on_disk = Some(std::collections::BTreeMap::new());
    }
    session.say(Level::Info, crate::msg!("Saved values cleared."));
    Ok(json!({ "removed": removed }))
}

/// The message name scripts get for a physics contact.
#[cfg(any(feature = "physics", feature = "physics2d"))]
fn contact_name(kind: bayleaf_physics::ContactKind) -> &'static str {
    match kind {
        bayleaf_physics::ContactKind::CollisionStart => "collision",
        bayleaf_physics::ContactKind::CollisionEnd => "collisionEnd",
        bayleaf_physics::ContactKind::TriggerEnter => "triggerEnter",
        bayleaf_physics::ContactKind::TriggerExit => "triggerExit",
    }
}

/// Places a linked copy of a prefab at a world position and starts its scripts.
pub(crate) fn spawn(session: &mut Session, prefab: &str, position: [f32; 3]) -> Result<bayleaf_core::StableId, String> {
    spawn_with(session, prefab, (None, &[]), |transform| transform.position = position.map(f64::from))
}

/// Places a linked copy of a prefab again, as a save game kept it: under `parent`, its objects
/// taking `ids` in order; then starts its scripts.
pub(crate) fn spawn_again(
    session: &mut Session,
    prefab: &str,
    parent: Option<bayleaf_core::StableId>,
    ids: &[bayleaf_core::StableId],
) -> Result<bayleaf_core::StableId, String> {
    spawn_with(session, prefab, (parent, ids), |_| {})
}

/// Places a linked copy of a prefab (under a parent, its objects taking the ids given), `place`
/// setting its transform, and starts its scripts.
fn spawn_with(
    session: &mut Session,
    prefab: &str,
    (parent, ids): (Option<bayleaf_core::StableId>, &[bayleaf_core::StableId]),
    place: impl FnOnce(&mut bayleaf_scene::components::Transform),
) -> Result<bayleaf_core::StableId, String> {
    if session.scene.object_count() >= MAX_OBJECTS {
        return Err(format!("the scene already has {MAX_OBJECTS} objects"));
    }
    let objects = crate::prefab_cmds::read_prefab(session, prefab).map_err(|e| e.to_string())?;
    let id = *session.scene.import_as(&objects, parent, None, ids).map_err(|e| e.to_string())?.first().ok_or("the prefab is empty")?;
    if let Some(play) = session.play.as_mut() {
        play.saves.spawned.push((id, prefab.to_owned()));
    }
    let mut transform = session.scene.get::<bayleaf_scene::components::Transform>(id).cloned().unwrap_or_default();
    place(&mut transform);
    session.scene.set(id, transform).map_err(|e| e.to_string())?;
    session.scene.set(id, bayleaf_scene::components::Prefab::new(prefab)).map_err(|e| e.to_string())?;
    start_scripts_of(session, &[id])?;
    for problem in crate::sound::start_sources(session, Some(&[id])) {
        session.say(Level::Error, problem);
    }
    for problem in crate::timeline_play::start_under(session, Some(&[id])) {
        session.say(Level::Error, problem);
    }
    for problem in crate::cutscene_play::start_under(session, Some(&[id]), true) {
        session.say(Level::Error, problem);
    }
    Ok(id)
}

/// Starts the scripts of `roots` and everything under them: all load, then all run On Init, then
/// On Start.
fn start_scripts_of(session: &mut Session, roots: &[bayleaf_core::StableId]) -> Result<(), String> {
    let base = session.script_dir();
    let input = std::sync::Arc::clone(&session.input);
    let mut scripts = Vec::new();
    for (object, _) in session.scene.world_matrices() {
        if !roots.iter().any(|root| object == *root || session.scene.is_inside(object, *root)) {
            continue;
        }
        for (index, script) in session.scene.get::<bayleaf_scene::components::Scripts>(object).map(|s| s.0.clone()).unwrap_or_default().into_iter().enumerate()
        {
            let path = session.allowed(&base.join(&script.module), crate::confine::Access::Read).map_err(|e| e.to_string())?;
            scripts.push((object, index, path, script));
        }
    }
    let Some(play) = session.play.as_mut() else { return Ok(()) };
    for (object, index, error) in play.host.load_files(&scripts, &mut session.scene, play.time, &input) {
        let who = session.scene.name(object).unwrap_or("Object").to_owned();
        let script = scripts.iter().find(|(o, i, _, _)| (*o, *i) == (object, index)).map(|(_, _, _, s)| s.display_name()).unwrap_or_default();
        session.say(Level::Error, crate::msg!("[{who} · {script}] {error}", who = who, script = script, error = error));
    }
    Ok(())
}

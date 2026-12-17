//! Scripts that draw (`bayleaf_script::drawing`): the shapes scripts draw for a frame, which the
//! Scene view draws over the scene and, while playing, the Game view where its toggle shows them.
//! In play the game's scripts draw; outside play the editor keeps scripts of its own, loaded only
//! to draw: their init and start never run, and nothing they do changes the scene. Only scripts
//! whose module has a drawing event are kept loaded, so the others cost nothing per frame.
//! `scene.drawings` reads what they draw, for agents and the command line.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::SystemTime;

use bayleaf_core::StableId;
use bayleaf_scene::components::Scripts;
use bayleaf_script::{ScriptError, ScriptHost};
use serde::Deserialize;
use serde_json::{Value, json};

pub use bayleaf_script::drawing::{Drawn, LineStyle, MAX_SHAPES, MAX_TEXT, POINT_SIZE, Shape};

use crate::{CommandError, CommandSpec, Level, Mutates, Prompt, Session, always, confine::Access, parse};

/// How many drawings go by between looks at whether the scripts' module files changed.
const CHECK_EVERY: u64 = 30;

/// Whether scripts draw here, and the editor's scripts that draw outside play.
#[derive(Default)]
pub(crate) struct Drawings {
    /// Scripts draw nothing (a game): their drawing calls keep nothing and the events never run.
    off: bool,
    edit: EditHost,
}

/// The scripts the editor runs outside play, only to draw.
#[derive(Default)]
struct EditHost {
    host: Option<ScriptHost>,
    /// The scene's structure and the script folder the scripts were loaded for.
    loaded: Option<(u64, PathBuf)>,
    /// Each module file the scene's scripts use: when it changed, and whether it draws (`None`
    /// when it did not load).
    modules: HashMap<PathBuf, (Option<SystemTime>, Option<bool>)>,
    /// Drawings so far, to look at the files now and then.
    drawings: u64,
    /// Problems the console has had, said once each.
    told: HashSet<String>,
}

impl Session {
    /// Lets scripts draw (the editor and the command line, the default) or not (a game): off, their
    /// drawing calls keep nothing, the drawing events never run and [`Session::draw_scripts`]
    /// gives nothing.
    pub fn set_script_drawings(&mut self, on: bool) {
        self.drawings.off = !on;
        if !on {
            self.drawings.edit = EditHost::default();
        }
        if let Some(play) = self.play.as_mut() {
            play.host.set_drawing(on);
        }
    }

    /// Whether scripts draw here (see [`Session::set_script_drawings`]).
    pub fn script_drawings_on(&self) -> bool {
        !self.drawings.off
    }

    /// What scripts draw for this frame, in world space: in play, what the game's scripts drew in
    /// the last step and draw now; outside play, what the scripts with drawing events draw.
    /// The objects in `selected` also run their On Draw Selected events. Scripts' lines, errors
    /// and a script that draws past the limit go to the console.
    pub fn draw_scripts(&mut self, selected: &[StableId]) -> Vec<Drawn> {
        if self.drawings.off {
            return Vec::new();
        }
        if let Some(play) = self.play.as_mut() {
            let drawn = play.host.draw(&self.scene, selected, play.time, &self.input);
            Said::of(&mut play.host).tell(self, |_| true);
            return drawn;
        }
        let mut edit = std::mem::take(&mut self.drawings.edit);
        let drawn = edit.draw(self, selected);
        self.drawings.edit = edit;
        drawn
    }
}

impl EditHost {
    fn draw(&mut self, session: &mut Session, selected: &[StableId]) -> Vec<Drawn> {
        let key = (session.scene.structure(), session.script_dir());
        self.drawings += 1;
        let changed =
            self.drawings.is_multiple_of(CHECK_EVERY) && self.modules.iter().any(|(path, (modified, _))| bayleaf_core::files::modified(path) != *modified);
        if self.loaded.as_ref() != Some(&key) || changed {
            self.load(session, key);
        }
        let Some(host) = self.host.as_mut() else { return Vec::new() };
        let drawn = host.draw(&session.scene, selected, 0.0, &session.input);
        // A script that stops is said once until the scene or its file changes, though each
        // drawing loads it again after a change.
        let told = &mut self.told;
        Said::of(host).tell(session, |line| told.insert(line.to_owned()));
        drawn
    }

    /// Loads the scene's scripts again: each one whose module draws, or might (it changed since,
    /// or is new). Scripts outside the folders an agent may read are left out.
    fn load(&mut self, session: &mut Session, key: (u64, PathBuf)) {
        let dir = key.1.clone();
        self.loaded = Some(key);
        self.told.clear();
        let scene = &session.scene;
        let mut scripts = Vec::new();
        for (object, _) in scene.world_matrices() {
            let Some(list) = scene.get::<Scripts>(object) else { continue };
            for (index, script) in list.0.iter().enumerate() {
                let Ok(path) = session.allowed(&dir.join(&script.module), Access::Read) else { continue };
                let quiet = matches!(self.modules.get(&path), Some((when, Some(false))) if *when == bayleaf_core::files::modified(&path));
                if !quiet {
                    scripts.push((object, index, path, script.clone()));
                }
            }
        }
        if scripts.is_empty() {
            if let Some(host) = self.host.as_mut() {
                host.unload();
            }
            return;
        }
        let host = self.host.get_or_insert_with(|| new_host(session));
        host.unload();
        let failed = host.load_drawing(&scripts, &session.scene);
        let draws: HashMap<PathBuf, bool> = host.modules_drawing().into_iter().fold(HashMap::new(), |mut all, (path, draws)| {
            *all.entry(path).or_default() |= draws;
            all
        });
        for (_, _, path, _) in &scripts {
            let modified = bayleaf_core::files::modified(path);
            self.modules.insert(path.clone(), (modified, draws.get(path).copied()));
        }
        // A module that cannot load is said once; one not there yet (a script not built) is not:
        // play says it, and the editor draws nothing for it.
        for (object, index, error) in failed {
            if matches!(error, ScriptError::Read { .. }) {
                continue;
            }
            let who = session.scene.name(object).unwrap_or("Object").to_owned();
            let script = script_name(session, object, index);
            let line = crate::msg!("[{who} · {script}] cannot draw: {error}", who = who, script = script, error = error);
            if self.told.insert(line.to_string()) {
                session.say(Level::Error, line);
            }
        }
    }
}

/// A host for the editor's drawing scripts, with the project's limits and the game's own scripts.
fn new_host(session: &Session) -> ScriptHost {
    let mut host = ScriptHost::new().with_natives(session.native_scripts.clone());
    let project = crate::project_cmds::settings_of(session);
    host.set_fuel_per_call(project.game.script_fuel);
    host.set_layer_names(project.layers.all_names());
    host.set_drawing(true);
    host
}

/// What a drawing gives the console: scripts' lines, scripts that stopped, and scripts that drew
/// past the limit.
struct Said {
    logs: Vec<bayleaf_script::LogLine>,
    faults: Vec<bayleaf_script::ScriptFault>,
    notices: Vec<(StableId, String)>,
}

impl Said {
    fn of(host: &mut ScriptHost) -> Self {
        Self { logs: host.take_logs(), faults: host.take_faults(), notices: host.take_draw_notices() }
    }

    /// Writes them to the console; a stopped script's line only when `fresh` says it is new.
    fn tell(self, session: &mut Session, mut fresh: impl FnMut(&str) -> bool) {
        let name = |session: &Session, id| session.scene.name(id).unwrap_or("Object").to_owned();
        for line in self.logs {
            let who = name(session, line.object);
            session.say(Level::Info, crate::msg!("[{who} · {script}] {text}", who = who, script = line.script, text = line.text));
        }
        for fault in self.faults {
            let who = name(session, fault.object);
            let line = crate::msg!("[{who} · {script}] script stopped: {error}", who = who, script = fault.script, error = fault.error);
            if fresh(&line.to_string()) {
                session.say(Level::Error, line);
            }
        }
        for (object, script) in self.notices {
            let who = name(session, object);
            session.say(
                Level::Error,
                crate::msg!("[{who} · {script}] drew more than {limit} shapes at once; the rest are not drawn", who = who, script = script, limit = MAX_SHAPES),
            );
        }
    }
}

/// The name of script `index` of `object`, as the console says it.
fn script_name(session: &Session, object: StableId, index: usize) -> String {
    session.scene.get::<Scripts>(object).and_then(|s| s.0.get(index)).map(|s| s.display_name()).unwrap_or_default()
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "scene.drawings",
        label: "List Script Drawings",
        menu: "",
        shortcut: "",
        params: "{id?, selected?}; returns {drawings: [{object, name, script, kind, ..., color, style}]}: the shapes scripts draw for \
                 a frame now, as the Scene view draws them, in world space (in play, what the last step drew and the \
                 drawing events draw; outside play, what the drawing events draw, without starting the scripts). \
                 id: only that object's; selected: objects that count as selected, whose On Draw Selected events run too. \
                 kind is line {from, to}, ray {from, direction}, arrow {from, to}, wireBox {center, size}, wireSphere \
                 {center, radius}, wireCircle {center, normal, radius}, point {at, size} or text {at, text}; color is red, \
                 green, blue and opacity from 0 to 1; style, for every kind but text (which always shows whole), is how its \
                 lines show where a surface covers them: dashedWhenHidden (fainter and dashed there), solid (fainter there, \
                 never dashed) or dashed (always)",
        prompt: Prompt::None,
        mutates: Mutates::No,
        enabled: always,
        run: scene_drawings,
    }]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DrawingsParams {
    #[serde(default)]
    id: Option<StableId>,
    #[serde(default)]
    selected: Vec<StableId>,
}

fn scene_drawings(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: DrawingsParams = parse(params)?;
    if let Some(id) = p.id
        && !session.scene.contains(id)
    {
        return Err(CommandError::Failed(format!("no object {id}")));
    }
    if let Some(missing) = p.selected.iter().find(|id| !session.scene.contains(**id)) {
        return Err(CommandError::Failed(format!("no object {missing} to select")));
    }
    if session.drawings.off {
        return Err(CommandError::Failed("scripts do not draw here: drawings are off in a game".to_owned()));
    }
    let drawn = session.draw_scripts(&p.selected);
    let drawings: Vec<Value> = drawn
        .into_iter()
        .filter(|d| p.id.is_none_or(|id| d.object == id))
        .map(|d| {
            let mut shape = serde_json::to_value(&d.shape).unwrap_or_else(|_| json!({}));
            if let Value::Object(fields) = &mut shape {
                fields.insert("object".to_owned(), json!(d.object.to_string()));
                fields.insert("name".to_owned(), json!(session.scene.name(d.object).unwrap_or_default()));
                fields.insert("script".to_owned(), json!(script_name(session, d.object, d.index)));
                fields.insert("color".to_owned(), json!(d.color));
                if !matches!(d.shape, Shape::Text { .. }) {
                    fields.insert("style".to_owned(), json!(d.style));
                }
            }
            shape
        })
        .collect();
    Ok(json!({ "drawings": drawings }))
}

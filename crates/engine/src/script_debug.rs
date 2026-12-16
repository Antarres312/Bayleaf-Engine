//! Watching visual scripts run in play mode, and stopping them to look (docs/graphs.md,
//! Debugging visual scripts).
//!
//! Play mode loads visual scripts with trace points (`visual::compile_traced`), which stay quiet
//! until a file is watched or has breakpoints. `script.debug.watch` chooses the file and the object
//! whose script is followed: the nodes it ran, the links that carried its flow and the value each
//! linked input read, kept here after every step. A breakpoint (`script.debug.breakpoint.set`)
//! stops play after the step in which its node ran, on whichever object it ran: the step finishes
//! (a script cannot halt halfway through a call), and what the script did in it is kept in order,
//! so `script.debug.step` walks it node by node with the values as they were at each, then plays
//! on to the next node the script runs. `script.debug.continue` plays on. Breakpoints are each
//! user's own: kept in the project's `.user/breakpoints.json`, never in the `.bscript`. Nothing here
//! records an undo step or changes a file the game reads.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};

use bayleaf_core::StableId;
use bayleaf_script::{DebugEvent, DebugKind, DebugValue, DebugWatch};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Level, Mutates, Prompt, Session, parse};

/// Each user's breakpoints, in the project folder; folders starting with a dot are left out of
/// exports and the Project panel, and new projects keep `.user/` out of version control.
pub const BREAKPOINTS_FILE: &str = ".user/breakpoints.json";
/// How long one step of Step to Next Node is, and how many it plays at most looking for the next
/// node the followed script runs.
const STEP_SECONDS: f32 = 1.0 / 60.0;
const MAX_STEPS_TO_NEXT: u32 = 600;
/// Inputs' values kept for one watch at most.
const MAX_VALUES: usize = 4096;
/// Breakpoints one file keeps at most.
const MAX_BREAKPOINTS: usize = 1000;

/// What the debugger keeps between steps; part of the session.
#[derive(Default)]
pub(crate) struct ScriptDebug {
    watch: Option<Watch>,
    /// Breakpoints by file (relative to the scripts' folder, with `/`), as read from
    /// [`BREAKPOINTS_FILE`] of the folder `loaded`.
    breakpoints: BTreeMap<String, BTreeSet<u32>>,
    loaded: Option<PathBuf>,
    seen: Seen,
    stop: Option<Stop>,
    /// Step to Next Node is playing: the next step in which the followed script runs a node stops.
    stepping: bool,
}

/// The visual script watched, and the object whose script is followed (`None`: the first running it).
#[derive(Clone, Debug, PartialEq)]
struct Watch {
    file: String,
    object: Option<StableId>,
}

/// What the followed script did.
#[derive(Default)]
struct Seen {
    /// The play time each node last ran, and each flow link (from, to) last carried flow.
    ran: HashMap<u32, f64>,
    carried: HashMap<(u32, u32), f64>,
    /// The value each input last read through its link.
    values: BTreeMap<(u32, String), Shown>,
    /// The nodes of the last step in which it ran any, in order.
    path: Vec<u32>,
}

/// Where play stopped: a breakpoint, or Step to Next Node.
struct Stop {
    file: String,
    object: StableId,
    /// What the script did in the step, in order, and which of it is the node stopped at.
    events: Vec<DebugKind>,
    cursor: usize,
    /// The inputs' values before the step.
    before: BTreeMap<(u32, String), Shown>,
}

/// A value an input read, as the debugger shows it.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    Number(f32),
    Vector([f32; 3]),
    Whole(i32),
    Bool(bool),
    /// An object, or none.
    Object(Option<StableId>),
    Text(String),
}

impl Shown {
    fn json(&self) -> (Value, &'static str) {
        match self {
            Shown::Number(v) => (json!(v), "number"),
            Shown::Vector(v) => (json!(v), "vector"),
            Shown::Whole(v) => (json!(v), "wholeNumber"),
            Shown::Bool(v) => (json!(v), "trueFalse"),
            Shown::Object(v) => (json!(v), "object"),
            Shown::Text(v) => (json!(v), "text"),
        }
    }
}

/// What the Graph panel shows of one visual script ([`Session::script_debug_view`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DebugView {
    /// This file is the one watched.
    pub watched: bool,
    /// The object followed, and every object running the file (in play mode).
    pub object: Option<StableId>,
    pub objects: Vec<StableId>,
    /// The file was loaded with trace points (false outside play mode).
    pub traced: bool,
    pub breakpoints: BTreeSet<u32>,
    /// The node play stopped at, and its place among the nodes the step ran (1-based, of how many).
    pub stopped: Option<(u32, usize, usize)>,
    /// Seconds since each node ran and each flow link (from, to) carried flow; while stopped, the
    /// step's nodes and links up to the node stopped at, at 0.
    pub ran: HashMap<u32, f64>,
    pub carried: HashMap<(u32, u32), f64>,
    /// The nodes the step ran, in order (while stopped, up to the node stopped at).
    pub path: Vec<u32>,
    /// The value each input read through its link last (while stopped, as it was at that node).
    pub values: BTreeMap<(u32, String), Shown>,
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    let spec = |id, label, shortcut, params, enabled, run| CommandSpec {
        id,
        label,
        menu: "",
        shortcut,
        params,
        prompt: Prompt::None,
        mutates: Mutates::No,
        enabled,
        run,
    };
    vec![
        spec(
            "script.debug.watch",
            "Watch Visual Script",
            "",
            "{file: path of a .bscript in the project | null, object?: id}: follows what the script does on the object (in play mode; by default the first object running it): the nodes it runs, the links that carry its flow and the values its linked inputs read, for script.debug.state. null stops watching. Returns the state",
            crate::always,
            watch,
        ),
        spec(
            "script.debug.breakpoint.set",
            "Set Breakpoint",
            "",
            "{file: path of a .bscript in the project, node: id, on: true/false}: a breakpoint on the node stops play mode after the step in which the node runs, on any object, at that node. Kept for this user in the project's .user/breakpoints.json, not in the script. Returns {file, breakpoints: [ids]}",
            crate::always,
            breakpoint_set,
        ),
        spec(
            "script.debug.continue",
            "Continue",
            "F5",
            "none: plays on from where play mode stopped (a breakpoint, Step to Next Node or a pause)",
            paused,
            continue_play,
        ),
        spec(
            "script.debug.step",
            "Step to Next Node",
            "F11",
            "none: stops at the next node the watched script runs: the next of the step play stopped in, else the first it runs as play goes on (up to 10 s of play, in steps of 1/60 s). Returns the state",
            watching,
            step,
        ),
        spec(
            "script.debug.state",
            "Visual Script Debugging",
            "",
            "none: {watching: {file, object, name} | null, objects: [{id, name}], traced, paused, breakpoints: {file: [ids]}, stopped: {file, object, node, place, of} | null, path: [node ids in the order they ran], ran: [{node, ago}], links: [{from, to, ago}], values: [{node, pin, value, type}]} — ago in seconds of play; while stopped, the step up to the node stopped at, and the values as they were there",
            crate::always,
            state,
        ),
    ]
}

fn paused(session: &Session) -> Result<(), crate::Message> {
    if session.is_paused() { Ok(()) } else { Err(crate::msg!("play mode is not paused")) }
}

fn watching(session: &Session) -> Result<(), crate::Message> {
    if !session.is_playing() {
        Err(crate::msg!("visual scripts run in play mode"))
    } else if session.script_debug.watch.is_none() {
        Err(crate::msg!("watch a visual script first"))
    } else {
        Ok(())
    }
}

/// `file` as the debugger keeps it: relative to the scripts' folder, with `/`.
fn file_key(session: &Session, file: &str) -> Result<String, CommandError> {
    let path = Path::new(file);
    if path.extension().is_none_or(|e| e != bayleaf_script::VISUAL_EXTENSION) {
        return Err(CommandError::BadParams("file must be a visual script (.bscript)".to_owned()));
    }
    let dir = session.script_dir();
    let relative = if path.is_absolute() {
        path.strip_prefix(&dir).map_err(|_| CommandError::BadParams("file must be inside the project folder".to_owned()))?
    } else {
        path
    };
    let mut parts = Vec::new();
    for part in relative.components() {
        match part {
            Component::Normal(name) => parts.push(name.to_string_lossy().into_owned()),
            Component::CurDir => {}
            _ => return Err(CommandError::BadParams("file must be inside the project folder".to_owned())),
        }
    }
    if parts.is_empty() {
        return Err(CommandError::BadParams("file must name a visual script".to_owned()));
    }
    Ok(parts.join("/"))
}

/// Reads this user's breakpoints for the project, unless they are read already.
fn load(session: &mut Session) -> Result<(), CommandError> {
    let dir = session.script_dir();
    if session.script_debug.loaded.as_deref() == Some(dir.as_path()) {
        return Ok(());
    }
    let path = session.allowed(&dir.join(BREAKPOINTS_FILE), Access::Read)?;
    let mut breakpoints = BTreeMap::new();
    if let Ok(text) = bayleaf_core::files::read_to_string(&path) {
        let kept: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        for (file, nodes) in kept["breakpoints"].as_object().into_iter().flatten() {
            let nodes: BTreeSet<u32> = nodes.as_array().into_iter().flatten().filter_map(|n| n.as_u64().and_then(|n| u32::try_from(n).ok())).collect();
            if !nodes.is_empty() {
                breakpoints.insert(file.clone(), nodes.into_iter().take(MAX_BREAKPOINTS).collect());
            }
        }
    }
    session.script_debug.breakpoints = breakpoints;
    session.script_debug.loaded = Some(dir);
    Ok(())
}

fn save(session: &Session) -> Result<(), CommandError> {
    let path = session.allowed(&session.script_dir().join(BREAKPOINTS_FILE), Access::Write)?;
    let kept = json!({ "breakpoints": session.script_debug.breakpoints });
    let failed = |e: std::io::Error| CommandError::Failed(format!("cannot keep the breakpoints in {}: {e}", path.display()));
    if let Some(folder) = path.parent() {
        bayleaf_core::files::create_dir_all(folder).map_err(failed)?;
    }
    let text = serde_json::to_string_pretty(&kept).map_err(|e| CommandError::Failed(e.to_string()))?;
    bayleaf_core::files::write(&path, text).map_err(failed)
}

/// What play mode's scripts are told is watched: the watched file's object, and every file's
/// breakpoints (this user's, read first if they are not yet).
pub(crate) fn watches(session: &mut Session) -> Vec<(PathBuf, DebugWatch)> {
    let _ = load(session);
    let dir = session.script_dir();
    let debug = &session.script_debug;
    let mut files: BTreeMap<&str, DebugWatch> = BTreeMap::new();
    for (file, nodes) in debug.breakpoints.iter().filter(|(_, nodes)| !nodes.is_empty()) {
        files.entry(file.as_str()).or_default().breakpoints = nodes.iter().copied().collect();
    }
    if let Some(watch) = &debug.watch {
        files.entry(watch.file.as_str()).or_default().object = watch.object;
    }
    files.into_iter().map(|(file, watch)| (dir.join(file), watch)).collect()
}

/// Tells play mode's scripts what is watched.
fn push(session: &mut Session) {
    let watches = watches(session);
    if let Some(play) = session.play.as_mut() {
        play.host.set_debug(watches);
    }
}

/// Whether play stands where it stopped (a breakpoint, or Step to Next Node).
pub(crate) fn stopped(session: &Session) -> bool {
    session.script_debug.stop.is_some()
}

/// The objects running `file` in play mode, in load order.
fn objects_of(session: &Session, file: &str) -> Vec<StableId> {
    session.play.as_ref().map(|play| play.host.objects_running(&session.script_dir().join(file))).unwrap_or_default()
}

/// The watched object, when it no longer runs the file (or none was chosen), becomes the first
/// object that does; the scripts are told when that changes.
fn follow_first(session: &mut Session) {
    let Some(watch) = session.script_debug.watch.clone() else { return };
    let objects = objects_of(session, &watch.file);
    if watch.object.is_some_and(|o| objects.contains(&o)) {
        return;
    }
    let first = objects.first().copied();
    if first != watch.object && (first.is_some() || session.is_playing()) {
        if let Some(w) = session.script_debug.watch.as_mut() {
            w.object = first;
        }
        session.script_debug.seen = Seen::default();
        push(session);
    }
}

/// Play mode started (its scripts loaded with trace points, unless the program runs games only,
/// and told what is watched): the watched object is the first running the file unless chosen.
pub(crate) fn play_started(session: &mut Session) {
    session.script_debug.seen = Seen::default();
    session.script_debug.stop = None;
    follow_first(session);
    // A breakpoint that ran as the scripts started stops play before its first step.
    after_step(session);
}

/// Play mode stopped: what was seen goes; the watch and the breakpoints stay.
pub(crate) fn play_stopped(session: &mut Session) {
    session.script_debug.seen = Seen::default();
    session.script_debug.stop = None;
    session.script_debug.stepping = false;
    if let Some(watch) = session.script_debug.watch.as_mut() {
        watch.object = None;
    }
}

/// A step begins: play no longer stands where it stopped.
pub(crate) fn step_begins(session: &mut Session) {
    session.script_debug.stop = None;
}

/// After each step: what the watched scripts did is kept, and play stops at a breakpoint that ran
/// (or, during Step to Next Node, at the first node the followed script ran). True when play stopped.
pub(crate) fn after_step(session: &mut Session) -> bool {
    let debug = &session.script_debug;
    if debug.watch.is_none() && debug.breakpoints.values().all(BTreeSet::is_empty) {
        return false;
    }
    let dir = session.script_dir();
    let Some(play) = session.play.as_mut() else { return false };
    let time = play.time;
    let events = play.host.take_debug();
    let key =
        |path: &Path| path.strip_prefix(&dir).ok().map(|p| p.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/"));
    // Step to Next Node stops at the followed script's next node, breakpoint or not.
    let stepped = session.script_debug.stepping
        && session.script_debug.watch.as_ref().is_some_and(|w| {
            events.iter().any(|e| Some(e.object) == w.object && matches!(e.kind, DebugKind::Ran { .. }) && key(&e.path).as_deref() == Some(w.file.as_str()))
        });
    // A breakpoint that ran: its file and object are followed from now on.
    let hit = events.iter().filter(|_| !stepped).find_map(|e| match e.kind {
        DebugKind::Hit(node) => key(&e.path).map(|file| (file, e.object, node)),
        _ => None,
    });
    if let Some((file, object, _)) = &hit {
        let now = Watch { file: file.clone(), object: Some(*object) };
        if session.script_debug.watch.as_ref() != Some(&now) {
            session.script_debug.watch = Some(now);
            session.script_debug.seen = Seen::default();
            push(session);
        }
    }
    follow_first(session);
    let Some(watch) = session.script_debug.watch.clone() else { return false };
    let Some(object) = watch.object else { return false };
    let followed: Vec<DebugKind> =
        events.into_iter().filter(|e: &DebugEvent| e.object == object && key(&e.path).as_deref() == Some(watch.file.as_str())).map(|e| e.kind).collect();
    let before = if hit.is_some() || session.script_debug.stepping { session.script_debug.seen.values.clone() } else { BTreeMap::new() };
    keep(&mut session.script_debug.seen, &followed, time);
    let cursor = match &hit {
        Some((_, _, node)) => followed.iter().position(|k| matches!(k, DebugKind::Ran { node: n, .. } if n == node)),
        None if session.script_debug.stepping => followed.iter().position(|k| matches!(k, DebugKind::Ran { .. })),
        None => None,
    };
    let Some(cursor) = cursor else { return false };
    let Some(play) = session.play.as_mut() else { return false };
    play.paused = true;
    let node = match followed[cursor] {
        DebugKind::Ran { node, .. } => node,
        _ => 0,
    };
    let name = session.scene.name(object).unwrap_or("Object").to_owned();
    if hit.is_some() {
        session.say(
            Level::Info,
            crate::msg!("Play stopped at the breakpoint on node {node} of {file}, on {object}.", node = node, file = watch.file, object = name),
        );
    }
    session.script_debug.stop = Some(Stop { file: watch.file, object, events: followed, cursor, before });
    true
}

/// Keeps what the followed script did in one step.
fn keep(seen: &mut Seen, events: &[DebugKind], time: f64) {
    let mut path = Vec::new();
    for kind in events {
        match kind {
            DebugKind::Ran { node, from } => {
                seen.ran.insert(*node, time);
                if let Some(from) = from {
                    seen.carried.insert((*from, *node), time);
                }
                path.push(*node);
            }
            DebugKind::Value { node, pin, value } => apply(&mut seen.values, *node, pin, value),
            DebugKind::Hit(_) => {}
        }
    }
    if !path.is_empty() {
        seen.path = path;
    }
}

fn apply(values: &mut BTreeMap<(u32, String), Shown>, node: u32, pin: &str, value: &DebugValue) {
    let key = (node, pin.to_owned());
    if values.len() >= MAX_VALUES && !values.contains_key(&key) {
        return;
    }
    let shown = match value {
        DebugValue::Number(v) => Shown::Number(*v),
        DebugValue::Part(part, v) => {
            let mut parts = match values.get(&key) {
                Some(Shown::Vector(parts)) => *parts,
                _ => [0.0; 3],
            };
            if let Some(slot) = parts.get_mut(*part) {
                *slot = *v;
            }
            Shown::Vector(parts)
        }
        DebugValue::Whole(v) => Shown::Whole(*v),
        DebugValue::Bool(v) => Shown::Bool(*v),
        DebugValue::Object(v) => Shown::Object(*v),
        DebugValue::Text(v) => Shown::Text(v.clone()),
    };
    values.insert(key, shown);
}

impl Stop {
    /// The node stopped at, its place among the step's nodes (1-based) and how many there are.
    fn place(&self) -> (u32, usize, usize) {
        let mut place = 0;
        let mut of = 0;
        let mut node = 0;
        for (i, kind) in self.events.iter().enumerate() {
            if let DebugKind::Ran { node: n, .. } = kind {
                of += 1;
                if i <= self.cursor {
                    place = of;
                    node = *n;
                }
            }
        }
        (node, place, of)
    }

    /// The values as they were at the node stopped at: before the step, then what the step read
    /// up to the next node.
    fn values(&self) -> BTreeMap<(u32, String), Shown> {
        let mut values = self.before.clone();
        let end = self.events.iter().skip(self.cursor + 1).position(|k| matches!(k, DebugKind::Ran { .. })).map_or(self.events.len(), |i| self.cursor + 1 + i);
        for kind in &self.events[..end] {
            if let DebugKind::Value { node, pin, value } = kind {
                apply(&mut values, *node, pin, value);
            }
        }
        values
    }
}

impl Session {
    /// What the Graph panel shows of the visual script `file` (in the project): its breakpoints,
    /// and in play mode what the watched object's script did.
    pub fn script_debug_view(&mut self, file: &Path) -> DebugView {
        let _ = load(self);
        let Ok(key) = file_key(self, &file.to_string_lossy()) else { return DebugView::default() };
        view(self, &key)
    }

    /// Where play stopped in a visual script (at a breakpoint, or Step to Next Node): the file, in
    /// the project as `script.debug.state` names it, and the node.
    pub fn script_debug_stop(&self) -> Option<(String, u32)> {
        let stop = self.script_debug.stop.as_ref()?;
        Some((stop.file.clone(), stop.place().0))
    }

    /// The visual script `file` as `script.debug.state` names it: its path in the project.
    pub fn script_debug_key(&self, file: &Path) -> Option<String> {
        file_key(self, &file.to_string_lossy()).ok()
    }
}

fn view(session: &Session, file: &str) -> DebugView {
    let debug = &session.script_debug;
    let mut out = DebugView { breakpoints: debug.breakpoints.get(file).cloned().unwrap_or_default(), ..DebugView::default() };
    let Some(play) = session.play.as_ref() else { return out };
    out.objects = objects_of(session, file);
    out.traced = play.host.traced(&session.script_dir().join(file));
    let Some(watch) = debug.watch.as_ref().filter(|w| w.file == file) else { return out };
    out.watched = true;
    out.object = watch.object;
    match debug.stop.as_ref().filter(|s| s.file == file) {
        Some(stop) => {
            out.stopped = Some(stop.place());
            for kind in &stop.events[..=stop.cursor.min(stop.events.len().saturating_sub(1))] {
                if let DebugKind::Ran { node, from } = kind {
                    out.ran.insert(*node, 0.0);
                    if let Some(from) = from {
                        out.carried.insert((*from, *node), 0.0);
                    }
                    out.path.push(*node);
                }
            }
            out.values = stop.values();
        }
        None => {
            out.ran = debug.seen.ran.iter().map(|(node, at)| (*node, play.time - at)).collect();
            out.carried = debug.seen.carried.iter().map(|(link, at)| (*link, play.time - at)).collect();
            out.path.clone_from(&debug.seen.path);
            out.values.clone_from(&debug.seen.values);
        }
    }
    out
}

fn state_json(session: &Session) -> Value {
    let debug = &session.script_debug;
    let name = |id: StableId| session.scene.name(id).unwrap_or("Object").to_owned();
    let Some(watch) = debug.watch.as_ref() else {
        return json!({
            "watching": null, "objects": [], "traced": false, "paused": session.is_paused(), "breakpoints": debug.breakpoints,
            "stopped": null, "path": [], "ran": [], "links": [], "values": [],
        });
    };
    let view = view(session, &watch.file);
    let mut ran: Vec<(&u32, &f64)> = view.ran.iter().collect();
    ran.sort_by_key(|(node, _)| **node);
    let mut links: Vec<(&(u32, u32), &f64)> = view.carried.iter().collect();
    links.sort_by_key(|(link, _)| **link);
    json!({
        "watching": { "file": watch.file, "object": watch.object, "name": watch.object.map(name) },
        "objects": view.objects.iter().map(|id| json!({ "id": id, "name": name(*id) })).collect::<Vec<_>>(),
        "traced": view.traced,
        "paused": session.is_paused(),
        "breakpoints": debug.breakpoints,
        "stopped": debug.stop.as_ref().map(|stop| {
            let (node, place, of) = stop.place();
            json!({ "file": stop.file, "object": stop.object, "node": node, "place": place, "of": of })
        }),
        "path": view.path,
        "ran": ran.into_iter().map(|(node, ago)| json!({ "node": node, "ago": ago })).collect::<Vec<_>>(),
        "links": links.into_iter().map(|((from, to), ago)| json!({ "from": from, "to": to, "ago": ago })).collect::<Vec<_>>(),
        "values": view.values.iter().map(|((node, pin), shown)| {
            let (value, ty) = shown.json();
            json!({ "node": node, "pin": pin, "value": value, "type": ty })
        }).collect::<Vec<_>>(),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WatchParams {
    file: Option<String>,
    #[serde(default)]
    object: Option<StableId>,
}

fn watch(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: WatchParams = parse(params)?;
    load(session)?;
    let Some(file) = p.file else {
        if p.object.is_some() {
            return Err(CommandError::BadParams("an object is watched with a file".to_owned()));
        }
        session.script_debug.watch = None;
        session.script_debug.seen = Seen::default();
        session.script_debug.stop = None;
        push(session);
        return Ok(state_json(session));
    };
    let file = file_key(session, &file)?;
    if let Some(object) = p.object {
        if session.scene.name(object).is_none() {
            return Err(CommandError::Said(crate::msg!("there is no object {id}", id = object)));
        }
        if session.is_playing() && !objects_of(session, &file).contains(&object) {
            return Err(CommandError::Said(crate::msg!("{name} does not run {file}", name = session.scene.name(object).unwrap_or("Object"), file = file)));
        }
    }
    let now = Watch { file, object: p.object };
    if session.script_debug.watch.as_ref() != Some(&now) {
        session.script_debug.watch = Some(now);
        session.script_debug.seen = Seen::default();
        session.script_debug.stop = None;
        push(session);
    }
    follow_first(session);
    Ok(state_json(session))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BreakpointParams {
    file: String,
    node: u32,
    on: bool,
}

fn breakpoint_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: BreakpointParams = parse(params)?;
    let file = file_key(session, &p.file)?;
    load(session)?;
    if p.on && !has_node(session, &file, p.node)? {
        return Err(CommandError::Said(crate::msg!("{file} has no node {node}", file = file, node = p.node)));
    }
    let mut breakpoints = session.script_debug.breakpoints.clone();
    let nodes = breakpoints.entry(file.clone()).or_default();
    if p.on {
        if nodes.len() >= MAX_BREAKPOINTS && !nodes.contains(&p.node) {
            return Err(CommandError::Said(crate::msg!("a script keeps at most {count} breakpoints", count = MAX_BREAKPOINTS)));
        }
        nodes.insert(p.node);
    } else {
        nodes.remove(&p.node);
    }
    let kept: Vec<u32> = nodes.iter().copied().collect();
    breakpoints.retain(|_, nodes| !nodes.is_empty());
    let before = std::mem::replace(&mut session.script_debug.breakpoints, breakpoints);
    if let Err(e) = save(session) {
        session.script_debug.breakpoints = before;
        return Err(e);
    }
    push(session);
    Ok(json!({ "file": file, "breakpoints": kept }))
}

/// Whether the visual script `file` has node `node`: as it is open in the editor, else as saved.
fn has_node(session: &Session, file: &str, node: u32) -> Result<bool, CommandError> {
    let path = session.script_dir().join(file);
    if let Some(doc) = session.graphs().into_iter().find(|g| g.path.as_deref().is_some_and(|p| p == path)) {
        return Ok(doc.graph.node(node).is_some());
    }
    let path = session.allowed(&path, Access::Read)?;
    let text = bayleaf_core::files::read_to_string(&path).map_err(|e| CommandError::Failed(format!("cannot read {file}: {e}")))?;
    let graph = bayleaf_graph::Graph::from_json(&text, bayleaf_script::visual::catalog()).map_err(|e| CommandError::Failed(format!("{file}: {e}")))?;
    Ok(graph.node(node).is_some())
}

fn continue_play(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    parse::<crate::play::NoParams>(params)?;
    let play = session.play.as_mut().ok_or_else(|| CommandError::Said(crate::msg!("play mode is not running")))?;
    play.paused = false;
    session.script_debug.stop = None;
    Ok(json!({ "paused": false }))
}

fn step(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    parse::<crate::play::NoParams>(params)?;
    if session.script_debug.watch.is_none() {
        return Err(CommandError::Said(crate::msg!("watch a visual script first")));
    }
    let play = session.play.as_mut().ok_or_else(|| CommandError::Said(crate::msg!("play mode is not running")))?;
    play.paused = true;
    // The next node of the step play stopped in.
    if let Some(stop) = session.script_debug.stop.as_mut()
        && let Some(next) = stop.events.iter().enumerate().skip(stop.cursor + 1).find(|(_, k)| matches!(k, DebugKind::Ran { .. })).map(|(i, _)| i)
    {
        stop.cursor = next;
        return Ok(state_json(session));
    }
    // Else play goes on until the script runs a node.
    session.script_debug.stepping = true;
    for _ in 0..MAX_STEPS_TO_NEXT {
        crate::play::step(session, STEP_SECONDS);
        if session.script_debug.stop.is_some() || !session.is_playing() {
            break;
        }
    }
    session.script_debug.stepping = false;
    if session.script_debug.stop.is_none() && session.is_playing() {
        let file = session.script_debug.watch.as_ref().map(|w| w.file.clone()).unwrap_or_default();
        session.say(Level::Info, crate::msg!("{file} ran no node in 10 s of play; play stays paused.", file = file));
    }
    Ok(state_json(session))
}

fn state(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    parse::<crate::play::NoParams>(params)?;
    load(session)?;
    Ok(state_json(session))
}

#[cfg(test)]
mod tests {
    use bayleaf_core::StableId;
    use bayleaf_graph::{Graph, Link, PinRef};
    use serde_json::{Value, json};

    use crate::{CommandRegistry, Session};

    /// A scene of two objects running `walker.bscript`, saved in a folder of its own: On Update →
    /// Move By (X: the step's seconds, through a Vector) → Log.
    struct Walk {
        registry: CommandRegistry,
        session: Session,
        dir: std::path::PathBuf,
        update: u32,
        vector: u32,
        mover: u32,
        log: u32,
    }

    fn walk(name: &str) -> Walk {
        let registry = CommandRegistry::with_builtins();
        let mut session = Session::default();
        let dir = std::env::temp_dir().join(format!("bayleaf-script-debug-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let catalog = &bayleaf_script::visual::CATALOG;
        let mut graph = Graph::empty(catalog);
        let mut node = |kind: &str| graph.add_node(catalog, kind, [0.0, 0.0]).unwrap();
        let (update, vector, mover, log) = (node("update"), node("vector"), node("moveBy"), node("log"));
        for (from, from_pin, to, to_pin) in
            [(update, "dt", vector, "x"), (vector, "vector", mover, "offset"), (update, "then", mover, "run"), (mover, "then", log, "run")]
        {
            graph.connect(catalog, Link { from: PinRef::new(from, from_pin), to: PinRef::new(to, to_pin) }).unwrap();
        }
        std::fs::write(dir.join("walker.bscript"), graph.to_json()).unwrap();
        for name in ["First", "Second"] {
            registry.execute(&mut session, "scene.object.create", &json!({"name": name, "components": {"scripts": [{"module": "walker.bscript"}]}})).unwrap();
        }
        registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("walk.bscene")})).unwrap();
        Walk { registry, session, dir, update, vector, mover, log }
    }

    impl Walk {
        fn run(&mut self, id: &str, params: Value) -> Value {
            self.registry.execute(&mut self.session, id, &params).unwrap_or_else(|e| panic!("{id}: {e}"))
        }

        fn state(&mut self) -> Value {
            self.run("script.debug.state", json!({}))
        }
    }

    fn ids(list: &Value, field: &str) -> Vec<u64> {
        list.as_array().unwrap().iter().map(|v| v[field].as_u64().unwrap()).collect()
    }

    #[test]
    fn watching_follows_one_objects_nodes_links_and_values_and_records_no_undo_step() {
        let mut w = walk("watch");
        let history = w.session.history().len();
        let watched = w.run("script.debug.watch", json!({"file": "walker.bscript"}));
        assert_eq!(watched["watching"]["object"], Value::Null, "outside play mode no object runs it yet");
        w.run("play.start", json!({}));
        let state = w.state();
        let objects: Vec<StableId> = state["objects"].as_array().unwrap().iter().map(|o| serde_json::from_value(o["id"].clone()).unwrap()).collect();
        assert_eq!(objects.len(), 2);
        assert_eq!(state["watching"]["object"], json!(objects[0]), "the first object running the script is followed");
        assert_eq!(state["traced"], true);

        w.run("play.step", json!({"seconds": 0.1}));
        let state = w.state();
        assert_eq!(state["path"], json!([w.update, w.mover, w.log]), "the nodes in the order they ran");
        // A data node (the Vector) gives values; only actions and events run.
        assert_eq!(ids(&state["ran"], "node"), [w.update, w.mover, w.log].map(u64::from));
        let links: Vec<(u64, u64)> = state["links"].as_array().unwrap().iter().map(|l| (l["from"].as_u64().unwrap(), l["to"].as_u64().unwrap())).collect();
        assert!(links.contains(&(u64::from(w.update), u64::from(w.mover))) && links.contains(&(u64::from(w.mover), u64::from(w.log))), "{links:?}");
        let value = |state: &Value, node: u32, pin: &str| {
            state["values"].as_array().unwrap().iter().find(|v| v["node"] == node && v["pin"] == pin).map(|v| v["value"].clone())
        };
        let offset = value(&state, w.mover, "offset").unwrap();
        assert!((offset[0].as_f64().unwrap() - 0.1).abs() < 1e-4 && offset[1] == 0.0, "{offset}");
        assert!(value(&state, w.vector, "x").is_some_and(|x| (x.as_f64().unwrap() - 0.1).abs() < 1e-4));

        // Another object can be followed; one that does not run the script cannot.
        w.run("script.debug.watch", json!({"file": "walker.bscript", "object": objects[1]}));
        assert_eq!(w.state()["watching"]["object"], json!(objects[1]));
        let lone = w.run("scene.object.create", json!({"name": "Lone"}));
        assert!(w.registry.execute(&mut w.session, "script.debug.watch", &json!({"file": "walker.bscript", "object": lone["id"]})).is_err());

        w.run("script.debug.watch", json!({"file": null}));
        w.run("play.step", json!({"seconds": 0.1}));
        assert_eq!(w.state()["watching"], Value::Null);
        w.run("play.stop", json!({}));
        assert_eq!(w.session.history().len(), history, "watching records no undo step");
        assert!(!w.session.is_dirty());
        std::fs::remove_dir_all(&w.dir).ok();
    }

    #[test]
    fn a_breakpoint_stops_play_after_its_step_and_step_and_continue_go_on_from_it() {
        let mut w = walk("break");
        let script = std::fs::read(w.dir.join("walker.bscript")).unwrap();
        let set = w.run("script.debug.breakpoint.set", json!({"file": "walker.bscript", "node": w.mover, "on": true}));
        assert_eq!(set["breakpoints"], json!([w.mover]));
        assert_eq!(std::fs::read(w.dir.join("walker.bscript")).unwrap(), script, "breakpoints are not kept in the script");
        let kept = std::fs::read_to_string(w.dir.join(super::BREAKPOINTS_FILE)).unwrap();
        assert!(kept.contains("walker.bscript"), "{kept}");
        // Another session of the same user reads them back.
        let mut again = Session::default();
        w.registry.execute(&mut again, "scene.open", &json!({"path": w.dir.join("walk.bscene")})).unwrap();
        assert_eq!(w.registry.execute(&mut again, "script.debug.state", &json!({})).unwrap()["breakpoints"]["walker.bscript"], json!([w.mover]));

        w.run("script.debug.watch", json!({"file": "walker.bscript"}));
        w.run("play.start", json!({}));
        w.run("play.step", json!({"seconds": 0.1, "steps": 5}));
        assert!((w.session.play_time() - 0.1).abs() < 1e-6, "play stops after the step the breakpoint ran in");
        let state = w.state();
        assert_eq!(state["paused"], true);
        assert_eq!(state["stopped"]["node"], w.mover);
        assert_eq!(state["path"], json!([w.update, w.mover]), "the step's path up to the node stopped at");
        assert!(state["values"].as_array().unwrap().iter().any(|v| v["node"] == w.mover && v["pin"] == "offset"));
        // Paused, ticks do not move play on.
        w.session.tick(0.5);
        assert!((w.session.play_time() - 0.1).abs() < 1e-6);

        // Step to Next Node: the next node of the same step, then the first of the next step.
        let stepped = w.run("script.debug.step", json!({}));
        assert_eq!(stepped["stopped"]["node"], w.log);
        assert!((w.session.play_time() - 0.1).abs() < 1e-6, "within the step play does not go on");
        let stepped = w.run("script.debug.step", json!({}));
        assert_eq!(stepped["stopped"]["node"], w.update, "the next step's first node");
        assert!(w.session.play_time() > 0.1);
        assert_eq!(stepped["paused"], true);

        // Continue plays on, to the breakpoint again.
        w.run("script.debug.continue", json!({}));
        assert!(!w.session.is_paused());
        w.session.tick(0.05);
        assert!(w.session.is_paused());
        assert_eq!(w.state()["stopped"]["node"], w.mover);

        // Without the breakpoint play goes on.
        w.run("script.debug.breakpoint.set", json!({"file": "walker.bscript", "node": w.mover, "on": false}));
        w.run("script.debug.continue", json!({}));
        let time = w.session.play_time();
        w.run("play.step", json!({"seconds": 0.1, "steps": 3}));
        assert!((w.session.play_time() - time - 0.3).abs() < 1e-5);
        assert!(!w.session.is_paused());
        assert!(w.registry.execute(&mut w.session, "script.debug.breakpoint.set", &json!({"file": "walker.bscript", "node": 999, "on": true})).is_err());
        std::fs::remove_dir_all(&w.dir).ok();
    }

    #[test]
    fn breakpoints_outside_the_write_roots_are_refused() {
        let mut w = walk("confined");
        let elsewhere = w.dir.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        w.session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&w.dir), std::slice::from_ref(&elsewhere)).unwrap()));
        let refused = w.registry.execute(&mut w.session, "script.debug.breakpoint.set", &json!({"file": "walker.bscript", "node": w.mover, "on": true}));
        assert!(refused.is_err());
        assert!(!w.dir.join(super::BREAKPOINTS_FILE).exists());
        assert_eq!(w.state()["breakpoints"], json!({}), "a refused breakpoint is not kept either");
        w.session.set_confinement(None);
        std::fs::remove_dir_all(&w.dir).ok();
    }
}

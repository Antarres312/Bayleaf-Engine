//! Input Map assets (`.binput`): a game's input, as a list of maps (Player, Menu…), each holding
//! its actions: a name, a kind (trigger, held or value) and its bindings. One map is active at a
//! time. Code and visual scripts name an action `map/action`, or just `action` in the active map.
//! The project's asset is chosen in Project Settings; an object can carry its own with an Input
//! Map component.
//!
//! Players may change the bindings of the project's Input Map, and of an object's own, while
//! playing (rebinding, from a game's menu): their bindings are kept in the project's
//! `saves/input.json`, beside the saved values (an object's by its Input Map file), and override
//! the Input Map's from the next start.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use std::collections::BTreeMap;

use bayleaf_script::actions::{ActionKind, InputMaps, InputState, RebindAsk};
use bayleaf_script::touch::TouchSettings;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use bayleaf_core::StableId;

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, always, parse};

/// File extension of Input Map assets.
pub const INPUT_EXTENSION: &str = "binput";
const FORMAT: &str = "bayleaf.input";
/// Version 3 adds how touch and the mouse stand in for each other (`touch`) and the touch and
/// on-screen bindings (`touch:Tap`, `screen:Jump`); version 2 lists maps, each with its actions;
/// version 1 listed actions named `map/action`. Version 1 and 2 files still read.
pub const VERSION: u32 = 3;
/// The largest Input Map file read.
const MAX_FILE_BYTES: u64 = 1 << 20;

/// An Input Map asset as stored.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InputAsset {
    pub format: String,
    pub version: u32,
    /// The map active when play starts; empty for the first map.
    #[serde(default)]
    pub start: String,
    /// How touch and the mouse stand in for each other (version 3).
    #[serde(default)]
    pub touch: TouchSettings,
    pub maps: Vec<InputMapDef>,
}

/// One map: its name and its actions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InputMapDef {
    pub name: String,
    pub actions: Vec<InputAction>,
}

/// One action of a map: its name, its kind, and what presses it (`key:W`, `mouse:Left`,
/// `pad:South`, `axis:LeftX+`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InputAction {
    pub name: String,
    #[serde(default)]
    pub kind: ActionKind,
    pub bindings: Vec<String>,
}

impl InputAction {
    pub fn new(name: &str, kind: ActionKind, bindings: &[&str]) -> Self {
        Self { name: name.to_owned(), kind, bindings: bindings.iter().map(|b| (*b).to_owned()).collect() }
    }
}

/// A version 1 file: actions named `map/action` in one list.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FlatAsset {
    #[serde(default)]
    start: String,
    actions: Vec<InputAction>,
}

impl InputAsset {
    pub fn new(start: &str, maps: Vec<InputMapDef>) -> Self {
        Self { format: FORMAT.to_owned(), version: VERSION, start: start.to_owned(), touch: TouchSettings::default(), maps }
    }

    /// The maps, checked, for play mode.
    pub fn maps(&self) -> Result<InputMaps, String> {
        let list: Vec<bayleaf_script::actions::MapSpec> =
            self.maps.iter().map(|m| (m.name.clone(), m.actions.iter().map(|a| (a.name.clone(), a.kind, a.bindings.clone())).collect())).collect();
        InputMaps::new(&list, &self.start).map(|maps| maps.with_touch(self.touch))
    }

    /// How many actions all the maps hold.
    pub fn action_count(&self) -> usize {
        self.maps.iter().map(|m| m.actions.len()).sum()
    }

    /// A game's usual controls: Player (walking, jumping, firing and looking around) and Menu (moving
    /// and choosing).
    pub fn starter() -> Self {
        let map = |name: &str, actions| InputMapDef { name: name.to_owned(), actions };
        Self::new(
            "Player",
            vec![
                map(
                    "Player",
                    vec![
                        InputAction::new("MoveForward", ActionKind::Value, &["key:W", "key:ArrowUp", "axis:LeftY+"]),
                        InputAction::new("MoveBack", ActionKind::Value, &["key:S", "key:ArrowDown", "axis:LeftY-"]),
                        InputAction::new("MoveLeft", ActionKind::Value, &["key:A", "key:ArrowLeft", "axis:LeftX-"]),
                        InputAction::new("MoveRight", ActionKind::Value, &["key:D", "key:ArrowRight", "axis:LeftX+"]),
                        InputAction::new("Jump", ActionKind::Trigger, &["key:Space", "pad:South"]),
                        InputAction::new("Fire", ActionKind::Held, &["mouse:Left", "axis:RightTrigger+"]),
                        InputAction::new("LookLeft", ActionKind::Value, &["mouse:MoveX-", "axis:RightX-"]),
                        InputAction::new("LookRight", ActionKind::Value, &["mouse:MoveX+", "axis:RightX+"]),
                    ],
                ),
                map(
                    "Menu",
                    vec![
                        InputAction::new("Up", ActionKind::Trigger, &["key:ArrowUp", "key:W", "pad:Up"]),
                        InputAction::new("Down", ActionKind::Trigger, &["key:ArrowDown", "key:S", "pad:Down"]),
                        InputAction::new("Confirm", ActionKind::Trigger, &["key:Enter", "key:Space", "pad:South"]),
                        InputAction::new("Back", ActionKind::Trigger, &["key:Escape", "pad:East"]),
                    ],
                ),
            ],
        )
    }

    /// Reads the file text: version 2, or version 1 with its `map/action` names sorted into maps.
    fn from_text(text: &str) -> Result<Self, String> {
        let value: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if value["format"] != FORMAT {
            return Err("not an Input Map".to_owned());
        }
        match value["version"].as_u64() {
            // Version 2 is version 3 without touch settings, which read as the usual ones.
            Some(2 | 3) => serde_json::from_value::<Self>(value).map(|asset| Self { version: VERSION, ..asset }).map_err(|e| e.to_string()),
            Some(1) => {
                let mut body = value;
                if let Some(fields) = body.as_object_mut() {
                    fields.remove("format");
                    fields.remove("version");
                }
                let flat: FlatAsset = serde_json::from_value(body).map_err(|e| e.to_string())?;
                let mut maps: Vec<InputMapDef> = Vec::new();
                for action in flat.actions {
                    let (map, name) = action.name.split_once('/').ok_or_else(|| format!("{:?} is not named map/action", action.name))?;
                    let entry = InputAction { name: name.to_owned(), kind: action.kind, bindings: action.bindings.clone() };
                    match maps.iter_mut().find(|m| m.name == map) {
                        Some(found) => found.actions.push(entry),
                        None => maps.push(InputMapDef { name: map.to_owned(), actions: vec![entry] }),
                    }
                }
                Ok(Self::new(&flat.start, maps))
            }
            _ => Err(format!("not a version {VERSION} Input Map")),
        }
    }

    pub fn to_text(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default() + "\n"
    }
}

/// Reads an Input Map asset; `path` is relative to the project folder or absolute.
pub fn read_asset(session: &Session, path: &Path) -> Result<InputAsset, String> {
    let path = session.allowed(&session.script_dir().join(path), Access::Read).map_err(|e| e.to_string())?;
    let size = bayleaf_core::files::len(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if size > MAX_FILE_BYTES {
        return Err(format!("{} is larger than {} KiB", path.display(), MAX_FILE_BYTES / 1024));
    }
    let text = bayleaf_core::files::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    InputAsset::from_text(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Reads and checks an Input Map asset, for play mode.
pub fn load_maps(session: &Session, path: &Path) -> Result<Arc<InputMaps>, String> {
    let asset = read_asset(session, path)?;
    asset.maps().map(Arc::new).map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes an Input Map asset after checking it.
pub fn write_asset(session: &Session, path: &Path, asset: &InputAsset) -> Result<PathBuf, CommandError> {
    if path.extension().is_none_or(|e| e != INPUT_EXTENSION) {
        return Err(CommandError::BadParams(format!("Input Map files end in .{INPUT_EXTENSION}")));
    }
    asset.maps().map_err(CommandError::BadParams)?;
    let path = session.allowed(&session.script_dir().join(path), Access::Write)?;
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| CommandError::Said(crate::msg!("cannot make {folder}: {e}", folder = folder.display(), e = e)))?;
    }
    std::fs::write(&path, asset.to_text()).map_err(|e| CommandError::Said(crate::msg!("cannot write {path}: {e}", path = path.display(), e = e)))?;
    Ok(path)
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "input.asset",
            label: "Read Input Map",
            menu: "",
            shortcut: "",
            params: "{path}: a .binput file; returns {asset: {start, touch: {mouseFromTouch, touchFromMouse}, maps: [{name, actions: [{name, kind: \"trigger\" | \"held\" | \"value\", bindings: [key:W | mouse:Left | mouse:MoveX+ | pad:South | axis:LeftX+ | touch:Tap | screen:Jump | screen:Move/X+]}]}]}, maps, problem}; scripts name an action map/action",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: input_asset,
        },
        CommandSpec {
            id: "input.asset.set",
            label: "Change Input Map",
            menu: "",
            shortcut: "",
            params: "{path, asset: {start, touch?: {mouseFromTouch? = true, touchFromMouse? = false}, maps: [{name, actions: [{name, kind, bindings}]}]}}: checks the maps and actions (names of letters, digits and _, unique; known bindings) and writes the file; play mode reads it from its next start",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: input_asset_set,
        },
        CommandSpec {
            id: "input.map.set",
            label: "Set Input Map",
            menu: "",
            shortcut: "",
            params: "{map, object?}: makes a map active, in the project's Input Map or an object's own (Input Map component); play mode only",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::play::playing,
            run: input_map_set,
        },
        CommandSpec {
            id: "input.bindings",
            label: "Player Bindings",
            menu: "",
            shortcut: "",
            params: "{object?}; the actions of the project's Input Map (or of the object's own, an Input Map component) with the bindings a player has now (theirs, kept in the project's saves/input.json, an object's by its Input Map file, else the Input Map's): {actions: [{action: map/action, kind, bindings: [{binding, name}], defaults: [binding], changed, sharedWith: [{action, binding}]}], listening: map/action | null, rebound: {action, binding, sharedWith} | null, file, playing}; sharedWith lists the actions of the same map that share a binding (a conflict)",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: input_bindings,
        },
        CommandSpec {
            id: "input.bindings.set",
            label: "Set Player Bindings",
            menu: "",
            shortcut: "",
            params: "{action: Jump | map/action, bindings: [key:K | pad:South | ...], object?}: the player's bindings for an action of the project's Input Map (or of the object's own), in play mode at once; kept in the project's saves/input.json, an object's by its Input Map file, so every object with that file starts with them. Returns {action, bindings, sharedWith}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: input_bindings_set,
        },
        CommandSpec {
            id: "input.bindings.reset",
            label: "Reset Player Bindings",
            menu: "",
            shortcut: "",
            params: "{action?, object?}: gives the action (else every action) of the project's Input Map (or of the object's own) the Input Map's bindings again, and keeps that",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: input_bindings_reset,
        },
        CommandSpec {
            id: "input.bindings.listen",
            label: "Listen for a Binding",
            menu: "",
            shortcut: "",
            params: "{action, slot? = 0, object?} or {cancel: true, object?}: in play mode, for the project's Input Map (or the object's own), the next key, mouse button, gamepad button or stick pressed becomes the action's binding at slot (one past the last adds one); what is held now counts only once let go, Esc cancels, and no action reads meanwhile. input.bindings tells what it took",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::play::playing,
            run: input_bindings_listen,
        },
        CommandSpec {
            id: "input.state",
            label: "Input State",
            menu: "",
            shortcut: "",
            params: "none; in play mode the active map of the project's Input Map and of each object's own, with their maps; the fingers on the view and this step's gestures; and the gamepad's vibration: {canVibrate, last: {strong, weak, seconds, at} | null}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: input_state,
        },
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathParams {
    path: PathBuf,
}

fn input_asset(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PathParams = parse(params)?;
    let asset = read_asset(session, &p.path).map_err(CommandError::Failed)?;
    let (maps, problem) = match asset.maps() {
        Ok(maps) => (maps.maps().to_vec(), None),
        Err(problem) => (Vec::new(), Some(problem)),
    };
    Ok(json!({ "asset": { "start": asset.start, "touch": asset.touch, "maps": asset.maps }, "maps": maps, "problem": problem }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssetBody {
    #[serde(default)]
    start: String,
    #[serde(default)]
    touch: TouchSettings,
    maps: Vec<InputMapDef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetParams {
    path: PathBuf,
    asset: AssetBody,
}

fn input_asset_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SetParams = parse(params)?;
    let asset = InputAsset { touch: p.asset.touch, ..InputAsset::new(&p.asset.start, p.asset.maps) };
    let path = write_asset(session, &p.path, &asset)?;
    Ok(json!({ "path": path }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MapParams {
    map: String,
    #[serde(default)]
    object: Option<bayleaf_core::StableId>,
}

fn input_map_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: MapParams = parse(params)?;
    let play = session.play.as_mut().ok_or_else(|| CommandError::Said(crate::msg!("maps switch only in play mode")))?;
    let result = play.host.with_input(|set| match set.get_mut(p.object) {
        None => Err(match p.object {
            Some(id) => format!("{id} has no Input Map of its own"),
            None => "the project has no Input Map; choose one in Project Settings".to_owned(),
        }),
        Some(state) => {
            if state.set_active(&p.map) {
                Ok(())
            } else {
                Err(format!("there is no map {}; the maps are {}", p.map, state.maps().maps().join(", ")))
            }
        }
    });
    result.map_err(CommandError::BadParams)?;
    input_state(session, &Value::Null)
}

fn input_state(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    parse::<crate::play::NoParams>(params)?;
    let Some(play) = session.play.as_ref() else { return Ok(json!({ "playing": false })) };
    let describe = |state: &bayleaf_script::actions::InputState| json!({ "active": state.active(), "maps": state.maps().maps() });
    let (project, objects) = play.host.with_input(|set| {
        let objects: Vec<Value> = set
            .objects
            .iter()
            .map(|(id, state)| {
                let mut entry = describe(state);
                entry["object"] = json!(id);
                entry["name"] = json!(session.scene.name(*id));
                entry
            })
            .collect();
        (set.project.as_ref().map(describe), objects)
    });
    let input = &session.input;
    let (touches, gestures) = &play.touched;
    let touch = json!({
        "touches": touches.iter().map(|t| json!({ "id": t.id, "position": t.position })).collect::<Vec<_>>(),
        "gestures": {
            "tap": gestures.tap,
            "doubleTap": gestures.double_tap,
            "longPress": gestures.long_press,
            "swipe": gestures.swipe.map(|s| format!("{s:?}").to_ascii_lowercase()),
            "dragging": gestures.dragging,
            "drag": gestures.drag,
            "pinch": gestures.pinch,
            "rotate": gestures.rotate,
            "at": gestures.at,
        },
        "settings": session.touch_settings(),
    });
    let vibration = json!({ "canVibrate": input.pad.is_some() && input.pad_vibrates, "last": play.vibration });
    Ok(json!({ "playing": true, "project": project, "objects": objects, "touch": touch, "vibration": vibration }))
}

/// Where the player's bindings are kept between plays, relative to the project folder.
pub const BINDINGS_FILE: &str = "saves/input.json";
const BINDINGS_FORMAT: &str = "bayleaf.playerInput";
/// Version 2 adds the bindings of objects' own Input Maps (`maps`); a file without them is written
/// as version 1, which still reads.
const BINDINGS_VERSION: u32 = 2;
/// Largest player bindings file read, in bytes.
const MAX_BINDINGS_FILE: u64 = 256 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BindingsFile {
    format: String,
    version: u32,
    /// By action (`map/action`), its bindings as written.
    bindings: BTreeMap<String, Vec<String>>,
    /// Objects' own Input Maps: by the Input Map file their component names, by action.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    maps: BTreeMap<String, BTreeMap<String, Vec<String>>>,
}

/// The bindings a player chose, by action (`map/action`), as written: the project's Input Map's,
/// and objects' own by their Input Map file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerBindings {
    pub project: BTreeMap<String, Vec<String>>,
    pub maps: BTreeMap<String, BTreeMap<String, Vec<String>>>,
}

impl PlayerBindings {
    /// The bindings of the project's Input Map (`None`), or of objects with the Input Map file.
    pub fn of(&self, asset: Option<&str>) -> Option<&BTreeMap<String, Vec<String>>> {
        match asset {
            None => Some(&self.project),
            Some(asset) => self.maps.get(asset),
        }
    }

    /// Keeps these bindings for the project's Input Map (`None`) or the Input Map file.
    pub fn keep(&mut self, asset: Option<&str>, bindings: BTreeMap<String, Vec<String>>) {
        match asset {
            None => self.project = bindings,
            Some(asset) if bindings.is_empty() => {
                self.maps.remove(asset);
            }
            Some(asset) => {
                self.maps.insert(asset.to_owned(), bindings);
            }
        }
    }
}

fn bindings_path(session: &Session) -> Option<PathBuf> {
    session.project_dir().map(|dir| dir.join(BINDINGS_FILE))
}

/// The bindings the player chose in earlier plays, by action: empty when there is no project or
/// no choice yet; an error when the file does not read as one or may not be read.
pub fn read_player_bindings(session: &Session) -> Result<PlayerBindings, String> {
    let Some(path) = bindings_path(session) else { return Ok(PlayerBindings::default()) };
    let path = session.allowed(&path, Access::Read).map_err(|e| e.to_string())?;
    match bayleaf_core::files::len(&path) {
        Ok(len) if len > MAX_BINDINGS_FILE => return Err(format!("{} is larger than {} KiB", path.display(), MAX_BINDINGS_FILE / 1024)),
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(PlayerBindings::default()),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    }
    let text = bayleaf_core::files::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let file: BindingsFile = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    if file.format != BINDINGS_FORMAT || !(1..=BINDINGS_VERSION).contains(&file.version) {
        return Err(format!("{} is not a version 1 to {BINDINGS_VERSION} bindings file", path.display()));
    }
    Ok(PlayerBindings { project: file.bindings, maps: file.maps })
}

/// Keeps the player's bindings (those that differ from the Input Map's) for the next plays.
pub fn write_player_bindings(session: &Session, bindings: &PlayerBindings) -> Result<PathBuf, String> {
    let path = bindings_path(session).ok_or("the player's bindings are kept only in a project")?;
    let path = session.allowed(&path, Access::Write).map_err(|e| e.to_string())?;
    if let Some(folder) = path.parent() {
        bayleaf_core::files::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    let version = if bindings.maps.is_empty() { 1 } else { BINDINGS_VERSION };
    let file = BindingsFile { format: BINDINGS_FORMAT.to_owned(), version, bindings: bindings.project.clone(), maps: bindings.maps.clone() };
    let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    bayleaf_core::files::write(&path, text + "\n").map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// Gives `state` the player's kept bindings; returns what could not be given (an action the
/// Input Map no longer has, a binding that does not read). Loading them is no change to keep.
pub fn apply_player_bindings(state: &mut InputState, saved: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    let mut problems = Vec::new();
    for (action, bindings) in saved {
        if !action.contains('/') {
            problems.push(format!("{action} is not named map/action"));
            continue;
        }
        if let Err(problem) = state.set_bindings(action, bindings) {
            problems.push(format!("{action}: {problem}"));
        }
    }
    state.take_changed();
    problems
}

/// The project's Input Map (`object` `None`), or an object's own, as play starts it, with the
/// player's bindings; outside play, for the bindings commands. Also the Input Map file of an
/// object's own. `None` when there is no such map.
fn kept_state(session: &Session, object: Option<StableId>) -> Result<Option<(InputState, Option<String>)>, CommandError> {
    let (maps, asset) = match object {
        None => match crate::play::project_input(session).map_err(CommandError::Failed)? {
            Some(maps) => (maps, None),
            None => return Ok(None),
        },
        Some(id) => {
            let Some(component) = session.scene.get::<bayleaf_scene::components::InputMap>(id).filter(|c| !c.asset.is_empty()) else { return Ok(None) };
            (load_maps(session, Path::new(&component.asset)).map_err(CommandError::Failed)?, Some(component.asset.clone()))
        }
    };
    let mut state = InputState::new(maps);
    let saved = read_player_bindings(session).map_err(CommandError::Failed)?;
    if let Some(saved) = saved.of(asset.as_deref()) {
        apply_player_bindings(&mut state, saved);
    }
    Ok(Some((state, asset)))
}

/// What changed of the player's bindings: of the project's Input Map (`None`) or of objects with
/// an Input Map file, each with the bindings that differ from the file's.
pub(crate) type BindingChanges = Vec<(Option<String>, BTreeMap<String, Vec<String>>)>;

/// Keeps the changed bindings, with the other bindings kept as they were.
fn keep_overrides(session: &Session, changes: BindingChanges) -> Result<PathBuf, String> {
    // A file that does not read is written again from what changed.
    let mut kept = read_player_bindings(session).unwrap_or_default();
    for (asset, overrides) in changes {
        kept.keep(asset.as_deref(), overrides);
    }
    write_player_bindings(session, &kept)
}

/// The bindings that changed in play since this was last asked: of the project's Input Map and
/// of objects' own, by their Input Map file.
fn changed_in_play(session: &Session) -> BindingChanges {
    let Some(play) = session.play.as_ref() else { return Vec::new() };
    play.host.with_input(|set| {
        let bayleaf_script::actions::InputSet { project, objects, assets } = set;
        let mut changed: BindingChanges = project.as_mut().and_then(|s| s.take_changed().then(|| (None, s.overrides()))).into_iter().collect();
        let mut ids: Vec<StableId> = objects.keys().copied().collect();
        ids.sort_unstable();
        for id in ids {
            if let (Some(state), Some(asset)) = (objects.get_mut(&id), assets.get(&id))
                && state.take_changed()
            {
                changed.push((Some(asset.clone()), state.overrides()));
            }
        }
        changed
    })
}

/// Keeps the player's bindings when they changed in play (a rebinding, a reset).
pub(crate) fn keep_bindings(session: &mut Session) {
    let changes = changed_in_play(session);
    if changes.is_empty() || session.project_dir().is_none() {
        return;
    }
    crate::play::remember_bindings(session, &changes);
    if let Err(error) = keep_overrides(session, changes) {
        session.say(crate::Level::Error, crate::msg!("The player's bindings could not be kept for the next play: {error}", error = error));
    }
}

/// What a state's bindings are, as the bindings commands give them.
fn describe_bindings(state: &InputState, playing: bool) -> Value {
    let actions: Vec<Value> = state
        .maps()
        .actions()
        .iter()
        .map(|action| {
            let full = action.full_name();
            let defaults: Vec<String> = state
                .defaults()
                .actions()
                .iter()
                .find(|d| d.full_name() == full)
                .map(|d| d.bindings.iter().map(bayleaf_script::actions::Binding::text).collect())
                .unwrap_or_default();
            let bindings: Vec<String> = action.bindings.iter().map(bayleaf_script::actions::Binding::text).collect();
            json!({
                "action": full,
                "kind": action.kind,
                "changed": bindings != defaults,
                "bindings": action.bindings.iter().map(|b| json!({ "binding": b.text(), "name": b.label() })).collect::<Vec<_>>(),
                "defaults": defaults,
                "sharedWith": shared(&state.maps().conflicts(&full)),
            })
        })
        .collect();
    let rebound = state.rebound().map(|r| json!({ "action": r.action, "binding": r.binding, "sharedWith": shared(&r.conflicts) }));
    json!({ "actions": actions, "listening": state.listening(), "rebound": rebound, "file": BINDINGS_FILE, "playing": playing })
}

fn shared(conflicts: &[(String, String)]) -> Vec<Value> {
    conflicts.iter().map(|(action, binding)| json!({ "action": action, "binding": binding })).collect()
}

const NO_MAP: &str = "the project has no Input Map; choose one in Project Settings";

/// Why there is no Input Map to rebind: the project has none, or the object has none of its own.
fn no_map(object: Option<StableId>) -> String {
    match object {
        None => NO_MAP.to_owned(),
        Some(id) => format!("object {id} has no Input Map of its own"),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BindingsParams {
    #[serde(default)]
    object: Option<StableId>,
}

fn input_bindings(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: BindingsParams = parse(params)?;
    describe_target(session, p.object)
}

/// The bindings of the project's Input Map (`object` `None`) or of the object's own, as
/// `input.bindings` gives them.
fn describe_target(session: &Session, object: Option<StableId>) -> Result<Value, CommandError> {
    let none = || {
        CommandError::Said(match object {
            None => crate::msg!("the project has no Input Map; choose one in Project Settings"),
            Some(id) => crate::msg!("object {id} has no Input Map of its own", id = id),
        })
    };
    if let Some(play) = session.play.as_ref() {
        let described = play.host.with_input(|set| set.get_mut(object).map(|s| describe_bindings(s, true)));
        return described.ok_or_else(none);
    }
    let (state, _) = kept_state(session, object)?.ok_or_else(none)?;
    Ok(describe_bindings(&state, false))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BindingsSetParams {
    action: String,
    bindings: Vec<String>,
    #[serde(default)]
    object: Option<StableId>,
}

/// Changes the bindings of the project's Input Map (`object` `None`) or of the object's own as a
/// player would: live in play mode (kept by the step's end and at once here), else in the kept
/// file.
fn change_bindings<T>(session: &mut Session, object: Option<StableId>, change: impl FnOnce(&mut InputState) -> Result<T, String>) -> Result<T, CommandError> {
    if let Some(play) = session.play.as_ref() {
        let result = play.host.with_input(|set| set.get_mut(object).map(change));
        let result = result.ok_or_else(|| CommandError::BadParams(no_map(object)))?.map_err(CommandError::BadParams)?;
        // Kept now, so an agent reads the file at once.
        let changes = changed_in_play(session);
        if !changes.is_empty() {
            crate::play::remember_bindings(session, &changes);
            keep_overrides(session, changes).map_err(CommandError::Failed)?;
        }
        return Ok(result);
    }
    let (mut state, asset) = kept_state(session, object)?.ok_or_else(|| CommandError::BadParams(no_map(object)))?;
    let result = change(&mut state).map_err(CommandError::BadParams)?;
    if state.take_changed() {
        keep_overrides(session, vec![(asset, state.overrides())]).map_err(CommandError::Failed)?;
    }
    Ok(result)
}

fn input_bindings_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: BindingsSetParams = parse(params)?;
    if p.action.len() > 129 {
        return Err(CommandError::BadParams("an action is named map/action, at most 129 bytes".to_owned()));
    }
    let bindings = p.bindings.clone();
    let (action, conflicts) = change_bindings(session, p.object, move |state| state.set_bindings(&p.action, &p.bindings))?;
    Ok(json!({ "action": action, "bindings": bindings, "sharedWith": shared(&conflicts) }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BindingsResetParams {
    #[serde(default)]
    action: Option<String>,
    #[serde(default)]
    object: Option<StableId>,
}

fn input_bindings_reset(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: BindingsResetParams = parse(params)?;
    let action = p.action.clone();
    change_bindings(session, p.object, move |state| {
        if state.rebind(&RebindAsk::Reset(action.clone())) { Ok(()) } else { Err(format!("there is no action {}", action.unwrap_or_default())) }
    })?;
    describe_target(session, p.object)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListenParams {
    #[serde(default)]
    action: Option<String>,
    #[serde(default)]
    slot: usize,
    #[serde(default)]
    cancel: bool,
    #[serde(default)]
    object: Option<StableId>,
}

fn input_bindings_listen(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: ListenParams = parse(params)?;
    let ask = match (p.cancel, p.action) {
        (true, None) => RebindAsk::Cancel,
        (false, Some(action)) => RebindAsk::Listen(action, p.slot),
        _ => return Err(CommandError::BadParams("give an action to listen for, or cancel: true".to_owned())),
    };
    let play = session.play.as_ref().ok_or_else(|| CommandError::Said(crate::msg!("rebinding listens only in play mode")))?;
    let done = play.host.with_input(|set| set.get_mut(p.object).map(|s| (s.rebind(&ask), s.listening().map(str::to_owned))));
    match done {
        None => Err(CommandError::BadParams(no_map(p.object))),
        Some((false, _)) => Err(CommandError::BadParams(match ask {
            RebindAsk::Cancel => "rebinding was not listening".to_owned(),
            _ => format!("there is no action of that name, or slot {} is past the place after its last binding", p.slot),
        })),
        Some((true, listening)) => Ok(json!({ "listening": listening })),
    }
}

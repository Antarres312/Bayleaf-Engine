//! Save games: named slots that keep the state of a playing scene, beside the saved values
//! (`crate::saved`). A slot keeps each object with a Saved Object (the components and script
//! properties it names, its velocity), the copies of prefabs placed while playing, the objects
//! removed, and the game's and players' values. Slots live in the project's `saves/slots/` (an
//! exported game's own folder, as saved values do), one `<name>.bsave` file each. They are saved and
//! loaded while the game plays; listing and deleting work at any time.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use bayleaf_core::StableId;
use bayleaf_scene::Scene;
use bayleaf_scene::components::SavedObject;
use bayleaf_scene::save_game::{self, ObjectState, SaveGame, ScriptState, SpawnedCopy};
use bayleaf_script::Request;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::confine::Access;
use crate::{CommandError, CommandSpec, Level, Mutates, Prompt, Session, parse};

/// Where slots live, relative to the project folder.
pub const SLOTS_FOLDER: &str = "saves/slots";
/// Most slots listed; past them, the first by name.
const MAX_LISTED: usize = 256;
/// The size of a slot's picture, in pixels.
const PICTURE_SIZE: (u32, u32) = (160, 90);

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "save.slot.list",
            label: "List Save Games",
            menu: "",
            shortcut: "",
            params: "none; the project's save slots (saves/slots/<name>.bsave), newest first: {slots: [{name, label, scene, savedAt (RFC 3339, UTC), \
                     shown (as people read it), playTime, picture (whether it has one)} or {name, problem} for a file that cannot be read]}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::always,
            run: list_command,
        },
        CommandSpec {
            id: "save.slot.save",
            label: "Save Game",
            menu: "",
            shortcut: "",
            params: "{name, label?, picture? = false}: saves the playing game to the slot name (1 to 64 letters, digits, spaces, - _ and ., starting \
                     with a letter or digit), over a slot of that name: each object with a Saved Object as it says, the copies of prefabs placed and \
                     the objects removed, and the game's and players' values; with picture, a small picture of the game. Play mode only; returns \
                     {name, path, savedAt, objects, spawned, removed, picture, pictureProblem?}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::play::playing,
            run: save_command,
        },
        CommandSpec {
            id: "save.slot.load",
            label: "Load Game",
            menu: "",
            shortcut: "",
            params: "{name, keepScene? = false}: loads the slot: its scene starts again (with keepScene, the playing scene stays), its objects \
                     take the state it kept, and every script then gets the message gameLoaded. Play mode only; returns {name, scene, objects, \
                     problems: [text]} (objects the slot names that the scene does not have, components that could not be set)",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::play::playing,
            run: load_command,
        },
        CommandSpec {
            id: "save.slot.delete",
            label: "Delete Save Game",
            menu: "",
            shortcut: "",
            params: "{name}: deletes the slot's file; returns {removed} (false when there was none)",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: crate::always,
            run: delete_command,
        },
    ]
}

/// What save games need to know of the scene playing, kept by play mode.
#[derive(Clone, Debug, Default)]
pub(crate) struct PlayRecord {
    /// The scene file play mode started from: a slot of it starts that scene again as it was then,
    /// with edits not yet saved.
    pub(crate) started: Option<String>,
    /// The file of the scene playing now, relative to the project.
    pub(crate) scene: Option<String>,
    /// Copies of prefabs placed while playing: their top object and the prefab.
    pub(crate) spawned: Vec<(StableId, String)>,
    /// Objects the scene began with whose Saved Object keeps them removed once they are.
    pub(crate) stay_removed: Vec<StableId>,
}

impl PlayRecord {
    /// The record of the session's scene as it starts playing, read from `scene`.
    pub(crate) fn of(session: &Session, scene: Option<String>) -> Self {
        let stay_removed =
            in_order(&session.scene, None).into_iter().filter(|id| session.scene.get::<SavedObject>(*id).is_some_and(|s| s.stays_removed)).collect();
        Self { started: scene.clone(), scene, spawned: Vec::new(), stay_removed }
    }
}

/// The session's scene file relative to the project, when it is a scene file in the project.
pub(crate) fn scene_file(session: &Session) -> Option<String> {
    session.project_dir()?;
    let relative = crate::import::relative(session, session.scene_path()?);
    save_game::project_file(&relative, bayleaf_scene::doc::EXTENSION).then_some(relative)
}

/// The objects under `root` (or the whole scene) in hierarchy order, each before its children.
fn in_order(scene: &Scene, root: Option<StableId>) -> Vec<StableId> {
    let mut out = Vec::new();
    let mut stack: Vec<StableId> = match root {
        Some(root) => vec![root],
        None => scene.children(None).iter().rev().copied().collect(),
    };
    while let Some(id) = stack.pop() {
        out.push(id);
        stack.extend(scene.children(Some(id)).iter().rev());
    }
    out
}

/// The file of the slot `name`, not yet checked against the confinement.
fn slot_path(session: &Session, name: &str) -> Result<PathBuf, CommandError> {
    if let Some(problem) = save_game::slot_name_problem(name) {
        return Err(CommandError::BadParams(problem));
    }
    let project = session.project_dir().ok_or_else(|| CommandError::Said(crate::msg!("save games are kept only in a project")))?;
    Ok(project.join(SLOTS_FOLDER).join(format!("{name}.{}", save_game::SAVE_EXTENSION)))
}

/// A slot's file, read and checked.
fn read_file(path: &std::path::Path) -> Result<SaveGame, String> {
    let size = bayleaf_core::files::len(path)
        .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { "there is no such save".to_owned() } else { e.to_string() })?;
    if size > save_game::MAX_SAVE_BYTES {
        return Err(format!("the file is larger than {} MiB", save_game::MAX_SAVE_BYTES >> 20));
    }
    let text = bayleaf_core::files::read_to_string(path).map_err(|e| e.to_string())?;
    SaveGame::from_text(&text).map_err(|e| e.to_string())
}

/// A slot by its name: what it holds, or why it cannot be read.
type Listed = (String, Result<SaveGame, String>);

/// The project's slots by name, newest first, each read or with why it cannot be; none outside a
/// project or before anything was saved.
fn list(session: &Session) -> Result<Vec<Listed>, CommandError> {
    let Some(project) = session.project_dir() else { return Ok(Vec::new()) };
    let folder = session.allowed(&project.join(SLOTS_FOLDER), Access::Read)?;
    let entries = match bayleaf_core::files::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(CommandError::Failed(format!("{}: {error}", folder.display()))),
    };
    let mut names: Vec<String> = entries
        .iter()
        .filter(|path| path.extension().is_some_and(|e| e == save_game::SAVE_EXTENSION))
        .filter_map(|path| path.file_stem()?.to_str().map(str::to_owned))
        .filter(|name| save_game::valid_slot_name(name))
        .collect();
    names.sort();
    names.truncate(MAX_LISTED);
    let mut slots: Vec<Listed> = names
        .into_iter()
        .map(|name| {
            let read = session
                .allowed(&folder.join(format!("{name}.{}", save_game::SAVE_EXTENSION)), Access::Read)
                .map_err(|e| e.to_string())
                .and_then(|p| read_file(&p));
            (name, read)
        })
        .collect();
    let newest = |slot: &Listed| slot.1.as_ref().ok().and_then(|s| save_game::seconds_of(&s.saved_at)).unwrap_or(i64::MIN);
    slots.sort_by(|a, b| newest(b).cmp(&newest(a)).then_with(|| a.0.cmp(&b.0)));
    Ok(slots)
}

/// The slots scripts may list, load and delete: those that can be read, newest first.
pub(crate) fn slots_for_scripts(session: &Session) -> Vec<bayleaf_script::SlotInfo> {
    list(session)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(name, read)| read.ok().map(|save| bayleaf_script::SlotInfo { name, label: save.label, saved_at: save.saved_at }))
        .collect()
}

/// Tells the playing scripts the slots as they are now.
fn refresh_slots(session: &Session) {
    if let Some(play) = session.play.as_ref() {
        play.host.save_slots().set(slots_for_scripts(session));
    }
}

/// The playing game as a slot keeps it.
fn capture(session: &Session, label: &str, picture: Option<String>) -> Result<SaveGame, String> {
    let play = session.play.as_ref().ok_or("play mode is not running")?;
    let scene = &session.scene;
    // Copies of prefabs: those whose top object's Saved Object keeps them are placed again on a
    // load; the objects of the others are left out.
    let mut left_out = HashSet::new();
    let mut spawned = Vec::new();
    for (root, prefab) in play.saves.spawned.iter().filter(|(root, _)| scene.contains(*root)) {
        let ids = in_order(scene, Some(*root));
        let kept = scene.get::<SavedObject>(*root).is_some_and(|s| s.spawned)
            && save_game::project_file(prefab, "bprefab")
            && ids.len() <= save_game::MAX_COPY_OBJECTS;
        if kept {
            spawned.push(SpawnedCopy { prefab: prefab.clone(), parent: scene.parent(*root), ids });
        } else {
            left_out.extend(ids);
        }
    }
    let mut objects = Vec::new();
    for id in in_order(scene, None).into_iter().filter(|id| !left_out.contains(id)) {
        let Some(kept) = scene.get::<SavedObject>(id) else { continue };
        let components = scene
            .components(id)
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|(name, _)| kept.keeps_component(name))
            .map(|(name, value)| (name.to_owned(), value))
            .collect();
        let scripts = play
            .host
            .script_properties(id)
            .into_iter()
            .map(|(index, module, properties)| ScriptState {
                index,
                module,
                properties: properties.into_iter().filter(|(name, _)| kept.keeps_property(name)).collect(),
            })
            .filter(|script| !script.properties.is_empty())
            .collect();
        #[cfg(any(feature = "physics", feature = "physics2d"))]
        let (velocity, carried) = play.physics.as_ref().map_or((None, None), |p| (p.velocity(id), p.character_velocity(id)));
        #[cfg(not(any(feature = "physics", feature = "physics2d")))]
        let (velocity, carried) = (None, None);
        objects.push(ObjectState { id, components, scripts, velocity, carried });
    }
    let removed = play.saves.stay_removed.iter().copied().filter(|id| !scene.contains(*id)).collect();
    let (game, players) = play.host.with_state(|state| (state.game.clone(), state.players.clone()));
    let now =
        bayleaf_core::time::SystemTime::now().duration_since(bayleaf_core::time::UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let save = SaveGame {
        scene: play.saves.scene.clone(),
        saved_at: save_game::time_text(now),
        play_time: play.time.max(0.0),
        label: label.to_owned(),
        picture,
        game,
        players,
        objects,
        spawned,
        removed,
    };
    save.validate()?;
    Ok(save)
}

/// A small picture of the game as it is drawn, as base64 PNG.
fn picture_of(session: &mut Session) -> Result<String, String> {
    let (width, height) = PICTURE_SIZE;
    let drawn = crate::scene_cmds::scene_render(session, &json!({ "width": width, "height": height })).map_err(|e| e.to_string())?;
    let png = drawn["png"].as_str().ok_or("the picture was not drawn")?;
    if png.len() > save_game::MAX_PICTURE { Err("the picture is too large".to_owned()) } else { Ok(png.to_owned()) }
}

/// Saves the playing game to the slot `name`.
pub(crate) fn save(session: &mut Session, name: &str, label: &str, picture: bool) -> Result<Value, CommandError> {
    if !session.is_playing() {
        return Err(CommandError::Said(crate::msg!("play mode is not running")));
    }
    if !save_game::valid_label(label) {
        return Err(CommandError::BadParams(format!("the label must be at most {} bytes, without control characters", save_game::MAX_LABEL)));
    }
    let path = session.allowed(&slot_path(session, name)?, Access::Write)?;
    let (picture, picture_problem) = match picture.then(|| picture_of(session)) {
        Some(Ok(png)) => (Some(png), None),
        Some(Err(problem)) => (None, Some(problem)),
        None => (None, None),
    };
    let save = capture(session, label, picture).map_err(CommandError::Failed)?;
    if let Some(folder) = path.parent() {
        bayleaf_core::files::create_dir_all(folder).map_err(|e| CommandError::Failed(format!("{}: {e}", folder.display())))?;
    }
    bayleaf_core::files::write(&path, save.to_text()).map_err(|e| CommandError::Failed(format!("{}: {e}", path.display())))?;
    refresh_slots(session);
    if let Some(problem) = &picture_problem {
        session.say(Level::Info, crate::msg!("The save {name} has no picture: {problem}", name = name, problem = problem));
    }
    session.say(Level::Info, crate::msg!("Saved the game to {name}.", name = name));
    Ok(json!({
        "name": name,
        "path": path,
        "savedAt": save.saved_at,
        "objects": save.objects.len(),
        "spawned": save.spawned.len(),
        "removed": save.removed.len(),
        "picture": save.picture.is_some(),
        "pictureProblem": picture_problem,
    }))
}

/// Loads the slot `name` into the playing game.
pub(crate) fn load(session: &mut Session, name: &str, keep_scene: bool) -> Result<Value, CommandError> {
    if !session.is_playing() {
        return Err(CommandError::Said(crate::msg!("play mode is not running")));
    }
    let path = session.allowed(&slot_path(session, name)?, Access::Read)?;
    let save = read_file(&path).map_err(|e| CommandError::Failed(format!("{name}: {e}")))?;
    let problems = apply(session, &save, keep_scene).map_err(CommandError::Failed)?;
    session.say(Level::Info, crate::msg!("Loaded the save {name}.", name = name));
    for problem in &problems {
        session.say(Level::Error, crate::msg!("The save {name}: {problem}", name = name, problem = problem));
    }
    Ok(json!({ "name": name, "scene": save.scene, "objects": save.objects.len(), "problems": problems }))
}

/// Deletes the slot `name`; false when there was none.
pub(crate) fn delete(session: &mut Session, name: &str) -> Result<bool, CommandError> {
    let path = session.allowed(&slot_path(session, name)?, Access::Write)?;
    let removed = match bayleaf_core::files::remove_file(&path) {
        Ok(()) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => return Err(CommandError::Failed(format!("{}: {error}", path.display()))),
    };
    refresh_slots(session);
    if removed {
        session.say(Level::Info, crate::msg!("Deleted the save {name}.", name = name));
    }
    Ok(removed)
}

/// Gives the playing game the state `save` kept. Returns what could not be restored.
fn apply(session: &mut Session, save: &SaveGame, keep_scene: bool) -> Result<Vec<String>, String> {
    if !keep_scene && let Some(scene) = &save.scene {
        let started = session.play.as_ref().and_then(|p| p.saves.started.clone());
        match crate::play::started_scene(session).filter(|_| started.as_deref() == Some(scene.as_str())) {
            Some(loaded) => crate::play::replace_scene(session, scene, loaded)?,
            None => crate::play::load_scene_waiting(session, scene, false)?,
        };
    }
    let mut problems = Vec::new();
    // Copies of prefabs: those kept that the slot does not have go; those it has that are not here
    // are placed again with the ids they had.
    let wanted: HashSet<StableId> = save.spawned.iter().filter_map(|copy| copy.ids.first().copied()).collect();
    let placed = session.play.as_ref().map(|p| p.saves.spawned.clone()).unwrap_or_default();
    for (root, _) in placed {
        if !wanted.contains(&root) && session.scene.get::<SavedObject>(root).is_some_and(|s| s.spawned) {
            let _ = session.scene.delete_object(root);
        }
    }
    for copy in &save.spawned {
        let Some(root) = copy.ids.first() else { continue };
        if session.scene.contains(*root) {
            continue;
        }
        let parent = copy.parent.filter(|parent| session.scene.contains(*parent));
        if let Err(error) = crate::play::spawn_again(session, &copy.prefab, parent, &copy.ids) {
            problems.push(format!("a copy of {} could not be placed again: {error}", copy.prefab));
        }
    }
    for id in &save.removed {
        if session.scene.contains(*id) {
            let _ = session.scene.delete_object(*id);
        }
    }
    for object in &save.objects {
        if !session.scene.contains(object.id) {
            problems.push(format!("object {} is not in the scene", object.id));
            continue;
        }
        restore_components(&mut session.scene, object, &mut problems);
        if let Some(play) = session.play.as_mut() {
            for script in &object.scripts {
                play.host.set_script_properties(object.id, script.index, &script.module, &script.properties);
            }
        }
    }
    if let Some(play) = session.play.as_mut() {
        play.host.with_state(|state| {
            state.game = save.game.clone();
            state.players = save.players.clone();
            state.outcome = None;
        });
        play.told_outcome = false;
        play.time = save.play_time;
        play.saves.spawned.retain(|(id, _)| session.scene.contains(*id));
    }
    // Bodies start again where the objects are now, moving as they were.
    #[cfg(any(feature = "physics", feature = "physics2d"))]
    {
        crate::play::rebuild_physics(session);
        if let Some(physics) = session.play.as_mut().and_then(|p| p.physics.as_mut()) {
            for object in &save.objects {
                if let Some(velocity) = object.velocity {
                    physics.set_velocity(object.id, velocity);
                }
                if let Some(velocity) = object.carried {
                    physics.set_character_velocity(object.id, velocity, false);
                }
            }
        }
    }
    let input = Arc::clone(&session.input);
    if let Some(play) = session.play.as_mut() {
        play.host.broadcast(&mut session.scene, bayleaf_script::LOADED_MESSAGE, 0.0, play.time, &input);
    }
    crate::play::after_message(session);
    Ok(problems)
}

/// Sets the components an object's save kept; those its Saved Object keeps that the save did not
/// have are removed.
fn restore_components(scene: &mut Scene, object: &ObjectState, problems: &mut Vec<String>) {
    let id = object.id;
    for (name, value) in &object.components {
        let set = if scene.component(id, name).is_ok() {
            scene.set_component(id, name, value.clone())
        } else {
            scene.add_component(id, name).and_then(|()| scene.set_component(id, name, value.clone()))
        };
        if let Err(error) = set {
            problems.push(format!("object {id}: {error}"));
        }
    }
    let Some(kept) = scene.get::<SavedObject>(id).cloned() else { return };
    for (name, _) in scene.component_kinds(id) {
        if kept.keeps_component(name) && !object.components.contains_key(name) {
            let _ = scene.remove_component(id, name);
        }
    }
}

/// Does what a script asked of save games after its step; a refusal goes to the console.
pub(crate) fn script_request(session: &mut Session, request: Request) {
    let (by, name, failed) = match request {
        Request::SaveSlot { by, name, label, picture } => {
            let failed = save(session, &name, &label, picture).err();
            (by, name, failed.map(|e| (e, true)))
        }
        Request::LoadSlot { by, name } => {
            let failed = load(session, &name, false).err();
            (by, name, failed.map(|e| (e, false)))
        }
        Request::DeleteSlot { by, name } => {
            let failed = delete(session, &name).err();
            (by, name, failed.map(|e| (e, false)))
        }
        _ => return,
    };
    let Some((error, saving)) = failed else { return };
    let who = session.scene.name(by).unwrap_or("Object").to_owned();
    let message = if saving {
        crate::msg!("[{who}] could not save the game to {name}: {error}", who = who, name = name, error = error)
    } else {
        crate::msg!("[{who}] could not use the save {name}: {error}", who = who, name = name, error = error)
    };
    session.say(Level::Error, message);
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveParams {
    name: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    picture: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct LoadParams {
    name: String,
    #[serde(default)]
    keep_scene: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NameParams {
    name: String,
}

fn list_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    parse::<crate::play::NoParams>(params)?;
    let slots: Vec<Value> = list(session)?
        .into_iter()
        .map(|(name, read)| match read {
            Ok(save) => json!({
                "name": name,
                "label": save.label,
                "scene": save.scene,
                "savedAt": save.saved_at,
                "shown": save_game::time_shown(&save.saved_at),
                "playTime": save.play_time,
                "picture": save.picture.is_some(),
            }),
            Err(problem) => json!({ "name": name, "problem": problem }),
        })
        .collect();
    Ok(json!({ "slots": slots }))
}

fn save_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SaveParams = parse(params)?;
    save(session, &p.name, &p.label, p.picture)
}

fn load_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: LoadParams = parse(params)?;
    load(session, &p.name, p.keep_scene)
}

fn delete_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: NameParams = parse(params)?;
    Ok(json!({ "removed": delete(session, &p.name)? }))
}

#[cfg(test)]
mod tests;

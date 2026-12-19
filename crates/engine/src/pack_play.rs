//! Content packs while the game plays (`crate::pack` keeps them): a scene load that waits for its
//! packs, which arrive from worker threads while the scene playing goes on (a loading screen reads
//! how far they are); packs loaded and unloaded by hand, by scripts and agents; what scripts read
//! of them; and Play in the editor with packs as exported, where the game may read only what the
//! packs loaded hold, and a file asked for from a pack not loaded is an error in the console that
//! names the file and the packs holding it.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::play::playing;
use crate::{CommandError, CommandSpec, Level, Mutates, Prompt, Session, always, parse};

#[cfg(test)]
mod tests;

/// A scene load that waits for its packs: the scene, whether it is added, and the packs.
pub(crate) struct Waiting {
    pub(crate) scene: String,
    pub(crate) additive: bool,
    pub(crate) packs: Vec<String>,
}

/// A file the game keeps in memory: an image, a model or a sound, and its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub path: PathBuf,
    /// `image`, `model` or `sound`.
    pub kind: &'static str,
    pub bytes: u64,
}

/// What the game keeps in memory of one pack's files.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackMemory {
    /// The pack; `None` for files in no named pack (the base pack), and for every file when the
    /// game has no packs offered (in the editor without Play with Packs as Exported).
    pub pack: Option<String>,
    pub images: usize,
    pub models: usize,
    pub sounds: usize,
    pub bytes: u64,
}

/// What the playing game keeps in memory, by pack: the images and models the views said they
/// keep, and the sounds; the base pack's first, then by name.
pub(crate) fn memory(session: &Session) -> Vec<PackMemory> {
    let Some(play) = session.play.as_ref() else { return Vec::new() };
    let sounds = crate::sound::kept(session).into_iter().map(|(path, bytes)| Kept { path, kind: "sound", bytes });
    let mut by_pack: std::collections::BTreeMap<Option<String>, PackMemory> = std::collections::BTreeMap::new();
    for kept in play.kept.iter().cloned().chain(sounds) {
        let pack = crate::pack::holding_file(&kept.path).into_iter().next();
        let entry = by_pack.entry(pack.clone()).or_insert_with(|| PackMemory { pack, ..PackMemory::default() });
        match kept.kind {
            "image" => entry.images += 1,
            "model" => entry.models += 1,
            _ => entry.sounds += 1,
        }
        entry.bytes += kept.bytes;
    }
    by_pack.into_values().collect()
}

/// Most seconds `pack.wait` waits.
const MAX_WAIT: f64 = 60.0;

pub(crate) fn commands() -> Vec<CommandSpec> {
    let spec =
        |id, label, params, enabled, run| CommandSpec { id, label, menu: "", shortcut: "", params, prompt: Prompt::None, mutates: Mutates::No, enabled, run };
    vec![
        spec(
            "pack.load",
            "Load Pack",
            "{name}: while playing, starts loading the content pack named so (and the packs it builds on) on worker threads, held by hand until pack.unload; returns the pack's state {name, state, progress, bytes, files, holders, heldThrough, buildsOn, problem?} (state unloaded, loading, loaded or failed; progress 0 to 1) and offered. Packs load only in an exported game and in Play with packs as exported (play.packsAsExported): elsewhere every file is there, so the pack reads as loaded, with offered false and a note saying so",
            playing,
            load_command,
        ),
        spec(
            "pack.unload",
            "Unload Pack",
            "{name}: lets go of the content pack loaded with pack.load (and of the packs it builds on, as far as only that held them); a pack nothing holds any more is unloaded and its files freed. A pack loaded by hand itself and also below another pack loaded by hand stays until that one is unloaded too (stays says so). Refused while a loaded scene uses the pack, naming the scene, and for a pack held by hand only through one that builds on it. Returns {unloaded: [names], stays?}",
            playing,
            unload_command,
        ),
        spec(
            "pack.status",
            "Pack Status",
            "{name?}: how the game's content packs stand while playing: {offered, asExported, packs: [{name, state, progress, bytes, files, holders, heldThrough, buildsOn, problem?}], waiting: [{scene, additive, packs, progress}]}; waiting lists the scene loads that wait for their packs (the scene playing goes on meanwhile). With name, only that pack",
            playing,
            status_command,
        ),
        spec(
            "pack.wait",
            "Wait for Packs",
            "{name?, seconds?}: waits (at most seconds, default 10, up to 60) until the pack named so (else every pack being loaded) is loaded or failed, then starts the scene loads that waited for them; returns {done} and what pack.status returns",
            playing,
            wait_command,
        ),
        spec(
            "play.packsAsExported",
            "Play with Packs as Exported",
            "{on?}: turns Play with packs as exported on or off (or leaves it), from the next Play: the game then reads only the files of the base pack and of the packs loaded (those the scene lists, the pack holding it, and those loaded by hand), as the exported game does, and a file asked for from a pack not loaded is an error in the console that names the file and the packs holding it. Returns {on}",
            always,
            as_exported_command,
        ),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NameParams {
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MaybeName {
    #[serde(default)]
    name: Option<String>,
}

/// Refuses a name no pack could have, before anything looks for it.
fn checked(name: &str) -> Result<(), CommandError> {
    if name.is_empty() || name.len() > bayleaf_script::MAX_PACK_NAME_BYTES {
        return Err(CommandError::BadParams("name a pack".to_owned()));
    }
    Ok(())
}

/// The packs the project names, for a game played without them offered.
fn project_pack(session: &Session, name: &str) -> Result<(), CommandError> {
    let known = session.play.as_ref().is_some_and(|p| p.project_packs.iter().any(|n| n == name));
    if known { Ok(()) } else { Err(CommandError::Said(crate::msg!("the game has no pack named {name}", name = name))) }
}

/// What agents read of a pack the game plays without packs offered: every file is there.
fn all_there(name: &str) -> Value {
    json!({
        "name": name,
        "state": "loaded",
        "progress": 1.0,
        "offered": false,
        "note": "packs load only in an exported game and in Play with packs as exported (play.packsAsExported); here every file is there",
    })
}

fn load_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: NameParams = parse(params)?;
    checked(&p.name)?;
    if !crate::pack::offered(&session.script_dir()) {
        project_pack(session, &p.name)?;
        return Ok(all_there(&p.name));
    }
    let started = crate::pack::ask(&p.name, crate::pack::BY_HAND).map_err(CommandError::Failed)?;
    if !started.is_empty() {
        session.say(Level::Info, crate::msg!("Loading the packs {packs}.", packs = started.join(", ")));
    }
    let mut state = crate::pack::state(&p.name).map(|s| serde_json::to_value(s).unwrap_or_default()).unwrap_or_default();
    state["offered"] = json!(true);
    Ok(state)
}

fn unload_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: NameParams = parse(params)?;
    checked(&p.name)?;
    if !crate::pack::offered(&session.script_dir()) {
        project_pack(session, &p.name)?;
        return Ok(json!({ "unloaded": [], "offered": false, "note": all_there(&p.name)["note"] }));
    }
    let done = crate::pack::unload_by_hand(&p.name).map_err(CommandError::Failed)?;
    say_unloaded(session, &done.unloaded);
    let mut result = json!({ "unloaded": done.unloaded, "offered": true });
    if let Some(stays) = done.stays {
        session.say(Level::Info, crate::msg!("{why}.", why = stays));
        result["stays"] = json!(stays);
    }
    Ok(result)
}

fn say_unloaded(session: &mut Session, unloaded: &[String]) {
    if !unloaded.is_empty() {
        session.say(Level::Info, crate::msg!("Unloaded the packs {packs}.", packs = unloaded.join(", ")));
    }
}

fn status_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: MaybeName = parse(params)?;
    if let Some(name) = &p.name {
        checked(name)?;
    }
    settle(session);
    status(session, p.name.as_deref())
}

fn status(session: &Session, name: Option<&str>) -> Result<Value, CommandError> {
    let offered = crate::pack::offered(&session.script_dir());
    let packs: Vec<Value> = if offered {
        let states = crate::pack::states();
        if let Some(name) = name
            && !states.iter().any(|s| s.name == name)
        {
            return Err(CommandError::Said(crate::msg!("the game has no pack named {name}", name = name)));
        }
        states.into_iter().filter(|s| name.is_none_or(|n| n == s.name)).map(|s| serde_json::to_value(s).unwrap_or_default()).collect()
    } else {
        if let Some(name) = name {
            project_pack(session, name)?;
        }
        let names = session.play.as_ref().map(|p| p.project_packs.clone()).unwrap_or_default();
        names.iter().filter(|n| name.is_none_or(|w| w == n.as_str())).map(|n| all_there(n)).collect()
    };
    let waiting: Vec<Value> = session
        .play
        .as_ref()
        .map(|p| {
            p.waiting
                .iter()
                .map(|w| json!({ "scene": w.scene, "additive": w.additive, "packs": w.packs, "progress": crate::pack::progress(&w.packs) }))
                .collect()
        })
        .unwrap_or_default();
    let memory = serde_json::to_value(memory(session)).unwrap_or_default();
    Ok(json!({ "offered": offered, "asExported": crate::pack::as_exported(), "packs": packs, "waiting": waiting, "memory": memory }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WaitParams {
    #[serde(default)]
    name: Option<String>,
    #[serde(default = "ten")]
    seconds: f64,
}

fn ten() -> f64 {
    10.0
}

fn wait_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: WaitParams = parse(params)?;
    if !(p.seconds.is_finite() && (0.0..=MAX_WAIT).contains(&p.seconds)) {
        return Err(CommandError::BadParams(format!("seconds must be between 0 and {MAX_WAIT}")));
    }
    if let Some(name) = &p.name {
        checked(name)?;
    }
    let names: Vec<String> = p.name.iter().cloned().collect();
    let mut done = crate::pack::wait(&names, std::time::Duration::from_secs_f64(p.seconds));
    settle(session);
    // A scene whose own pack just came lists more packs: they are waited for too, in the time left.
    if done && names.is_empty() {
        done = crate::pack::wait(&[], std::time::Duration::from_secs_f64(p.seconds));
        settle(session);
    }
    let mut said = status(session, p.name.as_deref())?;
    said["done"] = json!(done);
    Ok(said)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AsExportedParams {
    #[serde(default)]
    on: Option<bool>,
}

fn as_exported_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: AsExportedParams = parse(params)?;
    if let Some(on) = p.on {
        session.packs_as_exported = on;
    }
    Ok(json!({ "on": session.packs_as_exported }))
}

/// As play starts: the names of the project's packs, for scripts; and with packs as exported,
/// the project's packs offered as the export makes them, with those the scene played needs
/// loaded before any script reads a file.
pub(crate) fn begin(session: &mut Session) -> Vec<String> {
    let names: Vec<String> = crate::packs::packs_of(session).list.into_iter().map(|p| p.name).collect();
    let dir = session.script_dir();
    if !session.packs_as_exported || crate::pack::offered(&dir) {
        return names;
    }
    let Some(project) = session.project_dir().map(std::path::Path::to_path_buf) else {
        session.say(Level::Info, crate::msg!("Play with packs as exported needs a project: every file is there."));
        return names;
    };
    let plan = match crate::packs::plan_in(&project) {
        Some((packs, _)) if packs.list.is_empty() => {
            session.say(Level::Info, crate::msg!("Play with packs as exported: the project has no packs, so every file is there."));
            return names;
        }
        Some((_, Ok(plan))) => plan,
        Some((_, Err(why))) => {
            session.say(Level::Error, crate::msg!("Play with packs as exported is off for this play: {why}", why = why));
            return names;
        }
        None => return names,
    };
    crate::pack::offer_as_exported(&project, &plan);
    let scene = session.scene_path().and_then(|p| crate::uses::relative_to(&project, p));
    match scene.as_deref().map(|scene| crate::pack::load_for_scene(&project, scene)) {
        Some(Ok(loaded)) if !loaded.is_empty() => {
            session.say(Level::Info, crate::msg!("Play with packs as exported: loaded the packs {packs}.", packs = loaded.join(", ")));
        }
        Some(Ok(_)) => session.say(Level::Info, crate::msg!("Play with packs as exported: the scene needs only the base pack.")),
        Some(Err(why)) => session.say(Level::Error, crate::msg!("Play with packs as exported: {why}", why = why)),
        None => session.say(Level::Info, crate::msg!("Play with packs as exported: the scene is not saved in the project, so it holds no pack.")),
    }
    names
}

/// As play stops: the packs offered for Play with packs as exported go, and every file is there
/// again.
pub(crate) fn end() {
    if crate::pack::as_exported() {
        crate::pack::withdraw();
    }
}

/// Whether the packs a scene waits for are there: asked again once they are, as the scene's own
/// pack brings the list of the others. `None` while one is still being read.
pub(crate) fn scene_ready(game: &std::path::Path, scene: &str, wanted: &mut Vec<String>) -> Option<Result<(), String>> {
    loop {
        match crate::pack::ready(wanted)? {
            Ok(()) => {}
            Err(why) => return Some(Err(why)),
        }
        let again = match crate::pack::ask_for_scene(game, scene) {
            Ok(again) => again,
            Err(why) => return Some(Err(why)),
        };
        if again.iter().all(|n| wanted.contains(n)) {
            return Some(Ok(()));
        }
        *wanted = again;
    }
}

/// Keeps a scene load until its packs are there. A load in place of the playing scene takes the
/// place of one that waited before it.
pub(crate) fn wait_for(session: &mut Session, scene: &str, additive: bool, packs: Vec<String>) {
    let dir = session.script_dir();
    let Some(play) = session.play.as_mut() else { return };
    let mut dropped = Vec::new();
    if !additive {
        play.waiting.retain(|w| {
            let keep = w.additive || w.scene == scene;
            if !keep {
                dropped.push(w.scene.clone());
            }
            keep
        });
    }
    play.waiting.retain(|w| !(w.scene == scene && w.additive == additive));
    play.waiting.push(Waiting { scene: scene.to_owned(), additive, packs: packs.clone() });
    for gone in dropped {
        crate::pack::release_all(&dir, &crate::pack::scene_holder(&gone));
    }
    session.say(Level::Info, crate::msg!("Loading the packs {packs} for {scene}…", packs = packs.join(", "), scene = scene));
}

/// What scripts read of the packs, as of now: each pack and how far it is (every pack the
/// project names reads as loaded when the game has none offered), and how far a waiting scene
/// load is.
pub(crate) fn refresh_for_scripts(session: &Session) {
    let Some(play) = session.play.as_ref() else { return };
    give_scripts(session, &play.host, &play.project_packs, &play.waiting);
}

/// [`refresh_for_scripts`] for a host that plays no scene yet, as play starts or a scene takes
/// the playing one's place.
pub(crate) fn give_scripts(session: &Session, host: &bayleaf_script::ScriptHost, project_packs: &[String], waiting: &[Waiting]) {
    let list = if crate::pack::offered(&session.script_dir()) {
        crate::pack::states().into_iter().map(|s| bayleaf_script::PackInfo { loaded: s.state == "loaded", progress: s.progress, name: s.name }).collect()
    } else {
        project_packs.iter().map(|n| bayleaf_script::PackInfo { name: n.clone(), progress: 1.0, loaded: true }).collect()
    };
    let wanted: Vec<String> = waiting.iter().flat_map(|w| w.packs.iter().cloned()).collect();
    let scene = (!waiting.is_empty()).then(|| crate::pack::progress(&wanted));
    host.packs().set(list, scene);
    host.packs().set_added(added_scenes());
}

/// The scenes of the packs the game found installed after it (added, or newer versions of packs
/// it was exported with), each with its pack, in the order the game found them; none outside an
/// exported game with packs.
pub(crate) fn added_scenes() -> Vec<bayleaf_script::AddedScene> {
    let Some(survey) = crate::installed::kept() else { return Vec::new() };
    survey
        .found
        .iter()
        .filter(|p| p.added || p.updated)
        .flat_map(|p| p.scenes.iter().map(|scene| bayleaf_script::AddedScene { scene: scene.clone(), pack: p.name.clone() }))
        .collect()
}

/// After a step: says which packs arrived (every script hears `packLoaded`), starts the scene
/// loads whose packs are all there, and says which files the game asked for from packs not
/// loaded.
pub(crate) fn settle(session: &mut Session) {
    if session.play.is_none() {
        return;
    }
    let dir = session.script_dir();
    let arrived = crate::pack::take_arrived();
    let mut came = false;
    for (name, outcome) in arrived {
        match outcome {
            Ok(()) => {
                came = true;
                session.say(Level::Info, crate::msg!("Loaded the pack {name}.", name = name));
            }
            Err(why) => session.say(Level::Error, crate::msg!("The pack {name} could not be loaded: {why}", name = name, why = why)),
        }
    }
    if came {
        refresh_for_scripts(session);
        let input = std::sync::Arc::clone(&session.input);
        if let Some(play) = session.play.as_mut() {
            play.host.broadcast(&mut session.scene, bayleaf_script::PACK_LOADED_MESSAGE, 0.0, play.time, &input);
        }
        crate::play::after_message(session);
    }
    let waiting = session.play.as_mut().map(|p| std::mem::take(&mut p.waiting)).unwrap_or_default();
    let mut still = Vec::new();
    for mut wait in waiting {
        match scene_ready(&dir, &wait.scene, &mut wait.packs) {
            None => still.push(wait),
            Some(Ok(())) => {
                // Those that wait on go back first: a scene taking the playing one's place lets
                // them go.
                if let Some(play) = session.play.as_mut() {
                    play.waiting.append(&mut still);
                }
                if let Err(why) = crate::play::load_scene_now(session, &wait.scene, wait.additive) {
                    session.say(Level::Error, crate::msg!("Could not load the scene {scene}: {why}", scene = wait.scene, why = why));
                }
            }
            Some(Err(why)) => {
                crate::pack::release_all(&dir, &crate::pack::scene_holder(&wait.scene));
                session.say(Level::Error, crate::msg!("Could not load the scene {scene}: {why}", scene = wait.scene, why = why));
            }
        }
    }
    if let Some(play) = session.play.as_mut() {
        play.waiting.append(&mut still);
    }
    refused(session);
}

/// Says in the console which files the game asked for from packs not loaded, once each.
pub(crate) fn refused(session: &mut Session) {
    for why in bayleaf_core::files::take_refused() {
        session.say(Level::Error, crate::msg!("{why}", why = why));
    }
}

/// A script's Load Pack or Unload Pack, after its step.
pub(crate) fn by_script(session: &mut Session, by: bayleaf_core::StableId, name: &str, load: bool) {
    let who = session.scene.name(by).unwrap_or("Object").to_owned();
    if !crate::pack::offered(&session.script_dir()) {
        let told = session.play.as_mut().is_some_and(|p| std::mem::replace(&mut p.told_packs, true));
        if !told {
            session.say(
                Level::Info,
                crate::msg!(
                    "[{who}] Packs load only in an exported game and in Play with packs as exported; here every file is there, so {name} reads as loaded.",
                    who = who,
                    name = name
                ),
            );
        }
        return;
    }
    let outcome = if load { crate::pack::ask(name, crate::pack::BY_HAND).map(|_| crate::pack::Unloaded::default()) } else { crate::pack::unload_by_hand(name) };
    match outcome {
        Ok(done) => {
            say_unloaded(session, &done.unloaded);
            if let Some(stays) = done.stays {
                session.say(Level::Info, crate::msg!("[{who}] {why}.", who = who, why = stays));
            }
        }
        Err(why) if load => session.say(Level::Error, crate::msg!("[{who}] could not load the pack {name}: {why}", who = who, name = name, why = why)),
        Err(why) => session.say(Level::Error, crate::msg!("[{who}] could not unload the pack {name}: {why}", who = who, name = name, why = why)),
    }
}

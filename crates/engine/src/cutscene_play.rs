//! Cutscenes in play mode: each Cutscene Player plays its `.btimeline` cutscene over the scene.
//!
//! While one plays it poses the objects of its parts, shows or hides them, starts their animation
//! clips, makes the camera of its cuts the one the game shows, plays its sounds and sends the
//! messages of its event tracks. Played through, each key of a sound, event or clip track happens
//! once, as the playhead passes it. Moved forward (`cutscene.seek`, a skip), it sends the messages
//! it passes over, in order, so the game's state matches, starts the clip in force, and plays none
//! of the sounds; moved back, it sends nothing. Its player object's scripts hear
//! `cutsceneStarted` when it starts and `cutsceneFinished` when it ends (the value 1 when it was
//! skipped).

use std::collections::HashMap;
use std::sync::Arc;

use bayleaf_core::StableId;
use bayleaf_scene::LiveCamera;
use bayleaf_scene::components::{CutsceneEnd, CutscenePlayer};
use bayleaf_scene::timeline::{self, Binding, Timeline};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{CommandError, CommandSpec, Level, Mutates, Prompt, Session, parse};

/// The message a Cutscene Player's scripts hear when its cutscene starts.
pub(crate) const STARTED: &str = "cutsceneStarted";
/// The message a Cutscene Player's scripts hear when its cutscene ends: the value is 1 when it was
/// skipped.
pub(crate) const FINISHED: &str = "cutsceneFinished";

/// Where a cutscene is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Stopped,
    Playing,
    Paused,
    /// At its end, still showing its last moment (an end of Hold).
    Holding,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Playing => "playing",
            Self::Paused => "paused",
            Self::Holding => "holding",
        }
    }
}

/// One Cutscene Player while the game plays.
struct Player {
    object: StableId,
    timeline: Arc<Timeline>,
    /// Seconds into the cutscene.
    time: f32,
    state: State,
    /// Whether the next step also passes the keys at `time` itself (it just started).
    fresh: bool,
    /// Whether it made the camera live, so it lets it go when it stops.
    camera_set: bool,
    /// Whether its problems were already reported.
    told: bool,
    /// The sounds it started at objects' places in the world, which a skip stops too.
    placed: Vec<u64>,
}

/// The Cutscene Players of the playing scene.
#[derive(Default)]
pub(crate) struct Players {
    players: Vec<Player>,
    /// Cutscene files read this play, by path: the cutscene, or why it could not be read.
    files: HashMap<String, Result<Arc<Timeline>, String>>,
    /// Objects with a Cutscene Player that were off in the world when they would have been read,
    /// and whether they were starting then: each is read, and starts if so, when it first comes on.
    waiting: Vec<(StableId, bool)>,
}

/// What a step or a request does to a cutscene, worked out before the scripts hear of it.
enum Happening {
    /// A message (or a function call) of an event key, to an object or to every object.
    Event { to: Option<StableId>, name: String, value: f32 },
    /// A sound key: the file and its volume, as the player object's, or from where its track
    /// places it.
    Sound { owner: StableId, sound: String, volume: f32, at: Option<timeline::SoundPlace> },
    /// A clip key: the object, the key.
    Clip { object: StableId, key: timeline::ClipKey },
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    let spec = |id, label, params, run| CommandSpec {
        id,
        label,
        menu: "",
        shortcut: "",
        params,
        prompt: Prompt::None,
        mutates: Mutates::No,
        enabled: crate::play::playing,
        run,
    };
    vec![
        spec("cutscene.play", "Play Cutscene", "{id}: in play mode, plays the cutscene of the object's Cutscene Player from its start", play_command),
        spec("cutscene.stop", "Stop Cutscene", "{id}: in play mode, stops the object's cutscene where it is; the scene's own camera shows again", stop_command),
        spec(
            "cutscene.pause",
            "Pause Cutscene",
            "{id, paused?}: in play mode, pauses the object's cutscene where it is (paused true, the default) or goes on with it",
            pause_command,
        ),
        spec(
            "cutscene.seek",
            "Move Cutscene To",
            "{id, time}: in play mode, moves the object's cutscene to time seconds; going forward sends the messages it passes, in order, and plays no sounds",
            seek_command,
        ),
        spec(
            "cutscene.skip",
            "Skip Cutscene",
            "{id}: in play mode, skips the object's cutscene to its end when its Cutscene Player lets it (Skippable): sends the messages it passes, stops its sounds",
            skip_command,
        ),
        spec(
            "cutscene.status",
            "Cutscene Status",
            "{id?}: in play mode, returns {cutscenes: [{id, cutscene, state, time, length, camera}]}: the object's, or every Cutscene Player's",
            status_command,
        ),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdParams {
    id: StableId,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PauseParams {
    id: StableId,
    #[serde(default = "yes")]
    paused: bool,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SeekParams {
    id: StableId,
    time: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusParams {
    #[serde(default)]
    id: Option<StableId>,
}

fn play_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: IdParams = parse(params)?;
    act(session, p.id, bayleaf_script::CutsceneAction::Play).map_err(CommandError::Said)?;
    status_of(session, p.id)
}

fn stop_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: IdParams = parse(params)?;
    act(session, p.id, bayleaf_script::CutsceneAction::Stop).map_err(CommandError::Said)?;
    status_of(session, p.id)
}

fn pause_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: PauseParams = parse(params)?;
    act(session, p.id, bayleaf_script::CutsceneAction::Pause(p.paused)).map_err(CommandError::Said)?;
    status_of(session, p.id)
}

fn seek_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SeekParams = parse(params)?;
    if !p.time.is_finite() {
        return Err(CommandError::BadParams("time must be a finite number of seconds".to_owned()));
    }
    act(session, p.id, bayleaf_script::CutsceneAction::Seek(p.time.max(0.0))).map_err(CommandError::Said)?;
    status_of(session, p.id)
}

fn skip_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: IdParams = parse(params)?;
    skip(session, p.id).map_err(CommandError::Said)?;
    status_of(session, p.id)
}

fn status_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: StatusParams = parse(params)?;
    match p.id {
        Some(id) => status_of(session, id),
        None => Ok(json!({ "cutscenes": statuses(session, None) })),
    }
}

fn status_of(session: &Session, id: StableId) -> Result<Value, CommandError> {
    let found = statuses(session, Some(id));
    if found.is_empty() {
        return Err(CommandError::Said(crate::msg!("it has no Cutscene Player that plays a cutscene")));
    }
    Ok(json!({ "cutscenes": found }))
}

fn statuses(session: &Session, only: Option<StableId>) -> Vec<Value> {
    let Some(play) = session.play.as_ref() else { return Vec::new() };
    play.cutscenes
        .players
        .iter()
        .filter(|p| only.is_none_or(|id| id == p.object))
        .map(|p| {
            let cutscene = session.scene.get::<CutscenePlayer>(p.object).map(|c| c.cutscene.clone()).unwrap_or_default();
            let camera = p.timeline.cutscene.as_ref().and_then(|c| c.shot_at(p.time)).filter(|_| p.state != State::Stopped).map(|s| s.camera);
            json!({ "id": p.object, "cutscene": cutscene, "state": p.state.name(), "time": p.time, "length": p.timeline.length, "camera": camera })
        })
        .collect()
}

/// The Cutscene Players whose cutscene plays (for scripts' `cutscene_playing`).
fn playing_now(session: &Session) -> Vec<StableId> {
    session.play.as_ref().map(|p| p.cutscenes.players.iter().filter(|p| p.state == State::Playing).map(|p| p.object).collect()).unwrap_or_default()
}

/// Tells the scripts which cutscenes play.
fn share(session: &mut Session) {
    let playing = playing_now(session);
    if let Some(play) = session.play.as_mut() {
        play.host.set_cutscenes(playing);
    }
}

/// Does what a script or a command asks of the Cutscene Player of `object`.
pub(crate) fn act(session: &mut Session, object: StableId, action: bayleaf_script::CutsceneAction) -> Result<(), crate::Message> {
    use bayleaf_script::CutsceneAction;
    if !session.play.as_ref().is_some_and(|p| p.cutscenes.players.iter().any(|c| c.object == object)) {
        // Added since play started, or its file changed name: it is read now.
        if let Some(problem) = start_under(session, Some(&[object]), false).into_iter().next() {
            return Err(problem);
        }
    }
    let Some(index) = index_of(session, object) else {
        if session.scene.contains(object) && !session.scene.is_active(object) {
            return Err(crate::msg!("it is off; its Cutscene Player is read when it comes on"));
        }
        return Err(crate::msg!("it has no Cutscene Player that plays a cutscene"));
    };
    match action {
        CutsceneAction::Play => begin(session, index),
        CutsceneAction::Stop => {
            halt(session, index);
            share(session);
        }
        CutsceneAction::Pause(paused) => {
            let Some(player) = player_mut(session, index) else { return Ok(()) };
            match (player.state, paused) {
                (State::Playing, true) => player.state = State::Paused,
                (State::Paused, false) => player.state = State::Playing,
                (State::Stopped, _) => return Err(crate::msg!("its cutscene is not playing")),
                _ => {}
            }
            share(session);
        }
        CutsceneAction::Seek(time) => {
            seek(session, index, time);
            share(session);
        }
    }
    Ok(())
}

fn index_of(session: &Session, object: StableId) -> Option<usize> {
    session.play.as_ref()?.cutscenes.players.iter().position(|p| p.object == object)
}

fn player_mut(session: &mut Session, index: usize) -> Option<&mut Player> {
    session.play.as_mut()?.cutscenes.players.get_mut(index)
}

/// Reads the Cutscene Players of `roots` and everything under them (the whole scene for `None`)
/// and, when `starting`, starts those that play on start. Returns what could not be read. Those of
/// objects off in the world wait, and are read (and start, as their Play On Start says) when their
/// object first comes on.
pub(crate) fn start_under(session: &mut Session, roots: Option<&[StableId]>, starting: bool) -> Vec<crate::Message> {
    // Each spawn asks: a scene without Cutscene Players is not walked.
    if !session.scene.any_has::<CutscenePlayer>() {
        return Vec::new();
    }
    let (on, off): (Vec<StableId>, Vec<StableId>) = session
        .scene
        .world_matrices()
        .into_iter()
        .map(|(id, _)| id)
        .filter(|id| roots.is_none_or(|roots| roots.iter().any(|r| r == id || session.scene.is_inside(*id, *r))))
        .filter(|id| session.scene.get::<CutscenePlayer>(*id).is_some_and(|c| !c.cutscene.is_empty()))
        .partition(|id| session.scene.is_active(*id));
    if let Some(play) = session.play.as_mut() {
        for id in off {
            match play.cutscenes.waiting.iter_mut().find(|(w, _)| *w == id) {
                Some((_, was_starting)) => *was_starting |= starting,
                None => play.cutscenes.waiting.push((id, starting)),
            }
        }
    }
    start_objects(session, on, starting)
}

/// Reads (and starts, if they were starting) the Cutscene Players that were waiting for their
/// objects to come on and now are.
fn start_waiting(session: &mut Session) {
    let Some(play) = session.play.as_mut() else { return };
    if play.cutscenes.waiting.is_empty() {
        return;
    }
    let came_on: Vec<(StableId, bool)> = play.cutscenes.waiting.iter().copied().filter(|(id, _)| session.scene.is_active(*id)).collect();
    play.cutscenes.waiting.retain(|(id, _)| session.scene.contains(*id) && !came_on.iter().any(|(on, _)| on == id));
    for starting in [true, false] {
        let objects: Vec<StableId> = came_on.iter().filter(|(_, s)| *s == starting).map(|(id, _)| *id).collect();
        if objects.is_empty() {
            continue;
        }
        for problem in start_objects(session, objects, starting) {
            session.say(Level::Error, problem);
        }
    }
}

/// Reads the Cutscene Players of `objects` and, when `starting`, starts those that play on start.
fn start_objects(session: &mut Session, objects: Vec<StableId>, starting: bool) -> Vec<crate::Message> {
    let found: Vec<(StableId, CutscenePlayer)> =
        objects.into_iter().filter_map(|id| Some((id, session.scene.get::<CutscenePlayer>(id).filter(|c| !c.cutscene.is_empty())?.clone()))).collect();
    let mut problems = Vec::new();
    let mut begun = Vec::new();
    for (object, component) in found {
        let timeline = match read(session, &component.cutscene) {
            Ok(timeline) => timeline,
            Err(why) => {
                let who = session.scene.name(object).unwrap_or("Object").to_owned();
                problems.push(crate::msg!("[{who}] cannot play {cutscene}: {why}", who = who, cutscene = component.cutscene, why = why));
                continue;
            }
        };
        let Some(play) = session.play.as_mut() else { return problems };
        play.cutscenes.players.retain(|p| p.object != object);
        play.cutscenes.players.push(Player {
            object,
            timeline,
            time: 0.0,
            state: State::Stopped,
            fresh: false,
            camera_set: false,
            told: false,
            placed: Vec::new(),
        });
        if starting && component.play_on_start {
            begun.push(object);
        }
    }
    for object in begun {
        if let Some(index) = index_of(session, object) {
            begin(session, index);
        }
    }
    problems
}

/// The cutscene at `relative` (to the project folder), read once per play.
fn read(session: &mut Session, relative: &str) -> Result<Arc<Timeline>, String> {
    if let Some(known) = session.play.as_ref().and_then(|p| p.cutscenes.files.get(relative)) {
        return known.clone();
    }
    let read = (|| {
        let path = session.allowed(&session.script_dir().join(relative), crate::confine::Access::Read).map_err(|e| e.to_string())?;
        let text = bayleaf_core::files::read_to_string(&path).map_err(|e| format!("cannot read it: {e}"))?;
        let timeline = Timeline::from_json(&text)?;
        if !timeline.is_cutscene() {
            return Err("it is a Keyframe Animation, not a cutscene".to_owned());
        }
        Ok(Arc::new(timeline))
    })();
    if let Some(play) = session.play.as_mut() {
        play.cutscenes.files.insert(relative.to_owned(), read.clone());
    }
    read
}

/// Starts player `index` from the start: its first moment shows at once, and its scripts hear it.
fn begin(session: &mut Session, index: usize) {
    let Some(player) = player_mut(session, index) else { return };
    player.time = 0.0;
    player.state = State::Playing;
    player.fresh = true;
    let object = player.object;
    pose(session, index);
    share(session);
    tell(session, object, STARTED, 0.0);
}

/// Stops player `index` where it is and lets its camera go.
fn halt(session: &mut Session, index: usize) {
    let Some(player) = player_mut(session, index) else { return };
    player.state = State::Stopped;
    player.fresh = false;
    let keyed_post = has_post(&player.timeline);
    if std::mem::replace(&mut player.camera_set, false) {
        session.scene.set_live_camera(None);
    }
    // Its post-processing tracks let the picture's own show again.
    if keyed_post {
        session.scene.set_post_keys(bayleaf_scene::post::PostKeys::default());
    }
}

fn has_post(timeline: &Timeline) -> bool {
    timeline.cutscene.as_ref().is_some_and(|c| !c.post.is_empty())
}

/// Sends `name` to the scripts of `object`.
fn tell(session: &mut Session, object: StableId, name: &str, value: f32) {
    let input = Arc::clone(&session.input);
    let Some(play) = session.play.as_mut() else { return };
    if session.scene.contains(object) {
        play.host.send(&mut session.scene, object, name, value, play.time, &input);
        crate::play::after_message(session);
    }
}

/// Shows player `index` at its time: its parts posed, shown or hidden, and its camera live.
fn pose(session: &mut Session, index: usize) {
    let Some(player) = session.play.as_ref().and_then(|p| p.cutscenes.players.get(index)) else { return };
    let (object, time, timeline) = (player.object, player.time, Arc::clone(&player.timeline));
    let (problems, shot) = show(&mut session.scene, &timeline, time);
    let Some(player) = session.play.as_mut().and_then(|p| p.cutscenes.players.get_mut(index)) else { return };
    if let Some(shot) = shot {
        session.scene.set_live_camera(Some(LiveCamera { camera: shot.camera, from: shot.from, blend: shot.blend }));
        player.camera_set = true;
    } else if std::mem::replace(&mut player.camera_set, false) {
        session.scene.set_live_camera(None);
    }
    if !problems.is_empty() && !std::mem::replace(&mut player.told, true) {
        let who = session.scene.name(object).unwrap_or("Object").to_owned();
        session.log(Level::Error, format!("[{who}] its cutscene cannot set everything: {}", problems.join("; ")));
    }
}

/// Poses the scene as `timeline` (a cutscene) has it at `time`: its parts' tracks, which of them
/// show, and the shot. Returns what could not be set, and the shot to show.
pub(crate) fn show(scene: &mut bayleaf_scene::Scene, timeline: &Timeline, time: f32) -> (Vec<String>, Option<timeline::Shot>) {
    let binding = Binding::same_ids(scene, timeline);
    let mut problems = timeline::apply(scene, &binding, &timeline.sample(time));
    problems.extend(timeline::apply_lights(scene, &binding, timeline, time));
    for part in &timeline.parts {
        if let (Some(on), Some(object)) = (part.active_at(time), binding.objects.get(&part.id)) {
            scene.set_off(*object, !on);
        }
    }
    // Only a cutscene that keys the picture changes it, so another playing beside it keeps its keys.
    if let Some(cutscene) = timeline.cutscene.as_ref().filter(|_| has_post(timeline)) {
        scene.set_post_keys(cutscene.post_at(time));
    }
    let shot = timeline.cutscene.as_ref().and_then(|c| c.shot_at(time)).filter(|s| scene.contains(s.camera));
    (problems, shot)
}

/// What a playhead going from `from` to `to` passes in `timeline`, owned by `owner`: events and,
/// when `sounds`, sounds; each clip track's last key passed.
fn passed(scene: &bayleaf_scene::Scene, timeline: &Timeline, owner: StableId, from: f32, to: f32, inclusive: bool, sounds: bool) -> Vec<(f32, Happening)> {
    let mut found = Vec::new();
    if let Some(cutscene) = &timeline.cutscene {
        for track in &cutscene.events {
            for key in timeline::passed(&track.keys, from, to, inclusive) {
                found.push((key.time, Happening::Event { to: key.target, name: key.message_name(), value: key.value }));
            }
        }
        if sounds {
            for track in &cutscene.sounds {
                for key in timeline::passed(&track.keys, from, to, inclusive) {
                    found.push((key.time, Happening::Sound { owner, sound: key.sound.clone(), volume: key.volume, at: track.at }));
                }
            }
        }
    }
    for part in &timeline.parts {
        let Some(clips) = &part.clips else { continue };
        if !scene.contains(part.id) {
            continue;
        }
        if let Some(key) = timeline::passed(clips, from, to, inclusive).last() {
            found.push((key.time, Happening::Clip { object: part.id, key: key.clone() }));
        }
    }
    // In time order; at one moment, in track order.
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found
}

/// Does what a cutscene passed: messages to scripts, sounds, clips. The sounds it starts at
/// objects' places are kept with its player, for a skip to stop.
fn happen(session: &mut Session, owner: StableId, happenings: Vec<(f32, Happening)>) {
    let who = session.scene.name(owner).unwrap_or("Object").to_owned();
    let mut placed = Vec::new();
    for (_, happening) in happenings {
        match happening {
            Happening::Event { to, name, value } => {
                let input = Arc::clone(&session.input);
                let Some(play) = session.play.as_mut() else { return };
                match to {
                    Some(to) if session.scene.contains(to) => play.host.send(&mut session.scene, to, &name, value, play.time, &input),
                    Some(_) => continue,
                    None => play.host.broadcast(&mut session.scene, &name, value, play.time, &input),
                }
                crate::play::after_message(session);
            }
            Happening::Sound { owner, sound, volume, at } => {
                let played = match at {
                    // Its object gone, the sound is not heard anywhere.
                    Some(at) if !session.scene.contains(at.object) => continue,
                    Some(at) => crate::sound::play_placed(session, &sound, volume, at.object, at.range).map(|id| placed.push(id)),
                    None => crate::sound::play_flat(session, &sound, volume, owner).map(|_| ()),
                };
                if let Err(why) = played {
                    session.say(Level::Error, crate::msg!("[{who}] cannot play the sound {sound}: {why}", who = who, sound = sound, why = why));
                }
            }
            Happening::Clip { object, key } => {
                let done = if key.state.is_empty() {
                    crate::animation::play_clip(session, object, &key.clip, key.fade, key.looping)
                } else {
                    crate::animation::go_to_state(session, object, &key.state, key.fade)
                };
                if let Err(why) = done {
                    let target = session.scene.name(object).unwrap_or("Object").to_owned();
                    session.say(Level::Error, crate::msg!("[{who}] cannot animate {target}: {why}", who = who, target = target, why = why));
                }
            }
        }
    }
    if !placed.is_empty()
        && let Some(index) = index_of(session, owner)
        && let Some(player) = player_mut(session, index)
    {
        player.placed.extend(placed);
    }
}

/// Moves player `index` to `time`: forward, it sends the messages it passes and starts the clips
/// in force, with no sounds. A stopped cutscene stays paused there.
fn seek(session: &mut Session, index: usize, time: f32) {
    let Some(player) = session.play.as_ref().and_then(|p| p.cutscenes.players.get(index)) else { return };
    let (object, from, fresh, timeline) = (player.object, player.time, player.fresh, Arc::clone(&player.timeline));
    let to = time.clamp(0.0, timeline.length);
    let happenings = if to > from || (fresh && to >= from) { passed(&session.scene, &timeline, object, from, to, fresh, false) } else { Vec::new() };
    let Some(player) = player_mut(session, index) else { return };
    player.time = to;
    player.fresh = false;
    player.state = match player.state {
        State::Stopped => State::Paused,
        State::Holding if to < timeline.length => State::Playing,
        state => state,
    };
    pose(session, index);
    happen(session, object, happenings);
}

/// Skips the cutscene of `object` to its end, if its Cutscene Player lets it.
pub(crate) fn skip(session: &mut Session, object: StableId) -> Result<(), crate::Message> {
    let Some(index) = index_of(session, object) else { return Err(crate::msg!("it has no Cutscene Player that plays a cutscene")) };
    let skippable = session.scene.get::<CutscenePlayer>(object).is_some_and(|c| c.skippable);
    if !skippable {
        return Err(crate::msg!("its Cutscene Player is not skippable"));
    }
    let Some(player) = session.play.as_ref().and_then(|p| p.cutscenes.players.get(index)) else { return Ok(()) };
    if !matches!(player.state, State::Playing | State::Paused) {
        return Err(crate::msg!("its cutscene is not playing"));
    }
    let length = player.timeline.length;
    let placed = player_mut(session, index).map(|p| std::mem::take(&mut p.placed)).unwrap_or_default();
    // Its sounds stop, those it placed in the world too; the messages it skips still arrive.
    let _ = crate::sound::stop_object(session, object);
    for sound in placed {
        let _ = crate::sound::stop_sound(session, sound);
    }
    seek(session, index, length);
    // What it sent may have changed the players; it is found again.
    if let Some(index) = index_of(session, object) {
        finish(session, index, true);
    }
    share(session);
    Ok(())
}

/// Player `index` reached its end: it stops (Once and a skipped Loop) or holds, and its scripts
/// hear it.
fn finish(session: &mut Session, index: usize, skipped: bool) {
    let Some(player) = session.play.as_ref().and_then(|p| p.cutscenes.players.get(index)) else { return };
    let object = player.object;
    let end = session.scene.get::<CutscenePlayer>(object).map_or(CutsceneEnd::Once, |c| c.end);
    if end == CutsceneEnd::Hold {
        if let Some(player) = player_mut(session, index) {
            player.state = State::Holding;
        }
    } else {
        halt(session, index);
    }
    tell(session, object, FINISHED, if skipped { 1.0 } else { 0.0 });
}

/// Moves every playing cutscene on by `dt` seconds: what it passes happens, then it shows where
/// it is. A skip action pressed skips those that let it.
pub(crate) fn step(session: &mut Session, dt: f32) {
    start_waiting(session);
    let Some(play) = session.play.as_mut() else { return };
    // Objects that went take their cutscene with them.
    let (mut gone_camera, mut gone_post) = (false, false);
    play.cutscenes.players.retain(|p| {
        let kept = session.scene.contains(p.object);
        gone_camera |= !kept && p.camera_set;
        gone_post |= !kept && p.state != State::Stopped && has_post(&p.timeline);
        kept
    });
    if gone_camera {
        session.scene.set_live_camera(None);
    }
    if gone_post {
        session.scene.set_post_keys(bayleaf_scene::post::PostKeys::default());
    }
    let objects: Vec<StableId> = play.cutscenes.players.iter().filter(|p| p.state == State::Playing).map(|p| p.object).collect();
    for object in objects {
        let Some(component) = session.scene.get::<CutscenePlayer>(object).cloned() else { continue };
        if component.skippable && !component.skip_action.is_empty() {
            let pressed = session.play.as_ref().is_some_and(|p| p.host.with_input(|set| set.of(object).is_some_and(|s| s.pressed(&component.skip_action))));
            if pressed {
                let _ = skip(session, object);
                continue;
            }
        }
        advance(session, object, f64::from(dt) * f64::from(component.speed), component.end);
    }
    share(session);
}

/// Moves the playing cutscene of `object` on by `seconds`.
fn advance(session: &mut Session, object: StableId, seconds: f64, end: CutsceneEnd) {
    let Some(index) = index_of(session, object) else { return };
    let Some(player) = session.play.as_ref().and_then(|p| p.cutscenes.players.get(index)) else { return };
    if player.state != State::Playing {
        return;
    }
    let (from, fresh, timeline) = (player.time, player.fresh, Arc::clone(&player.timeline));
    let length = timeline.length;
    let to = f64::from(from) + seconds;
    let mut happenings = Vec::new();
    let mut ended = false;
    let now = if to < f64::from(length) {
        happenings.extend(passed(&session.scene, &timeline, object, from, to as f32, fresh, true));
        to as f32
    } else if end == CutsceneEnd::Loop {
        // To the end, then on from the start (only once round, however long the step).
        happenings.extend(passed(&session.scene, &timeline, object, from, length, fresh, true));
        let wrapped = (to.rem_euclid(f64::from(length.max(timeline::SAME_TIME)))) as f32;
        happenings.extend(passed(&session.scene, &timeline, object, 0.0, wrapped, true, true).into_iter().map(|(t, h)| (t + length, h)));
        wrapped
    } else {
        happenings.extend(passed(&session.scene, &timeline, object, from, length, fresh, true));
        ended = true;
        length
    };
    let Some(player) = player_mut(session, index) else { return };
    player.time = now;
    player.fresh = false;
    pose(session, index);
    happen(session, object, happenings);
    if ended && let Some(index) = index_of(session, object) {
        finish(session, index, false);
    }
}

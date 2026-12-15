//! Editing a cutscene's scene tracks (`cutscene.track.*`, `cutscene.key.*`): its camera cuts, its
//! sound and event tracks, and its parts' On/Off and clip tracks. The cutscene is the timeline open
//! in the editor (`timeline.new` with `cutscene`, `timeline.open`); its parts' property tracks are
//! the `timeline.*` commands'. Each edit is an undo step of the timeline, like theirs.

use bayleaf_core::StableId;
use bayleaf_scene::timeline::{self, ActiveKey, ClipKey, Cut, EventKey, EventTrack, SoundKey, SoundTrack, Timed, Timeline};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, parse};

/// Whether the command `id` edits the open cutscene, so the pose on show stays.
pub(crate) fn keeps_pose(id: &str) -> bool {
    id.starts_with("cutscene.track.") || id.starts_with("cutscene.key.")
}

/// Drops the scene keys after `length` (a shorter cutscene). Returns how many went.
pub(crate) fn drop_after(timeline: &mut Timeline, length: f32) -> usize {
    fn cut<T: Timed>(keys: &mut Vec<T>, length: f32) -> usize {
        let before = keys.len();
        keys.retain(|k| k.time() <= length + timeline::SAME_TIME);
        before - keys.len()
    }
    let mut dropped = 0;
    if let Some(cutscene) = timeline.cutscene.as_mut() {
        dropped += cut(&mut cutscene.cuts, length);
        dropped += cutscene.sounds.iter_mut().map(|t| cut(&mut t.keys, length)).sum::<usize>();
        dropped += cutscene.events.iter_mut().map(|t| cut(&mut t.keys, length)).sum::<usize>();
    }
    for part in &mut timeline.parts {
        dropped += part.active.as_mut().map_or(0, |keys| cut(keys, length));
        dropped += part.clips.as_mut().map_or(0, |keys| cut(keys, length));
    }
    dropped
}

fn has_cutscene(session: &Session) -> Result<(), crate::Message> {
    if session.timeline().is_some_and(|d| d.timeline.is_cutscene()) {
        Ok(())
    } else {
        Err(crate::msg!("open or create a cutscene first (timeline.open, timeline.new with cutscene)"))
    }
}

fn spec(id: &'static str, label: &'static str, params: &'static str, run: crate::RunFn) -> CommandSpec {
    CommandSpec { id, label, menu: "", shortcut: "", params, prompt: Prompt::None, mutates: Mutates::Timeline, enabled: has_cutscene, run }
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        spec(
            "cutscene.track.add",
            "Add Cutscene Track",
            "{kind, name?, part?}: kind \"sound\" or \"event\" (a track of the cutscene, with name) or \"active\" or \"clips\" (a part's On/Off or clip track, for the scene object part, added too); returns {track}",
            track_add,
        ),
        spec(
            "cutscene.track.remove",
            "Remove Cutscene Track",
            "{track}: with its keys; track is {kind: \"sound\" or \"event\", index} or {kind: \"active\" or \"clips\", part}",
            track_remove,
        ),
        spec(
            "cutscene.key.set",
            "Set Cutscene Key",
            "{track, time?, ...}: places a key (at the playhead when time is left out) or changes the one there, keeping what is left out; track {kind: \"cuts\"} takes camera (a scene object) and blend (seconds); \"sound\" sound (a file) and volume (0 to 4); \"event\" message or function (a visual script's), target (a scene object; every object's scripts when left out) and value; \"active\" on; \"clips\" clip or state, fade and looping; returns {time}",
            key_set,
        ),
        spec("cutscene.key.remove", "Delete Cutscene Key", "{track, time}: the key at that moment", key_remove),
        spec(
            "cutscene.key.move",
            "Move Cutscene Key",
            "{track, time, to}: moves the key at time to the moment to; one already there is replaced; returns {time}",
            key_move,
        ),
    ]
}

/// A track of the open cutscene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TrackRef {
    /// The camera cuts.
    Cuts,
    /// A sound track, by its place.
    Sound { index: usize },
    /// An event track, by its place.
    Event { index: usize },
    /// A part's On/Off track.
    Active { part: StableId },
    /// A part's clip track.
    Clips { part: StableId },
}

fn failed(message: impl Into<String>) -> CommandError {
    CommandError::Failed(message.into())
}

fn bad(message: impl Into<String>) -> CommandError {
    CommandError::BadParams(message.into())
}

/// The open cutscene, to change.
fn cutscene_mut(session: &mut Session) -> Result<&mut Timeline, CommandError> {
    session.timeline.as_mut().map(|d| &mut d.timeline).filter(|t| t.is_cutscene()).ok_or_else(|| failed("open or create a cutscene first"))
}

/// Makes a change to the open cutscene, kept only when the cutscene is still sound after it.
fn change<T>(session: &mut Session, edit: impl FnOnce(&mut Timeline) -> Result<T, CommandError>) -> Result<T, CommandError> {
    let timeline = cutscene_mut(session)?;
    let before = timeline.clone();
    let result = edit(timeline);
    let checked = result.and_then(|r| timeline.validate().map(|()| r).map_err(CommandError::BadParams));
    if checked.is_err() {
        *timeline = before;
    }
    checked
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TrackAddParams {
    kind: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    part: Option<StableId>,
}

fn track_add(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: TrackAddParams = parse(params)?;
    let part = match (p.kind.as_str(), p.part) {
        ("sound" | "event", None) => None,
        ("sound" | "event", Some(_)) => return Err(bad("a sound or event track belongs to the cutscene: leave out part")),
        ("active" | "clips", Some(part)) => {
            if !session.scene.contains(part) {
                return Err(bad(format!("the scene has no object {part}")));
            }
            if p.name.is_some() {
                return Err(bad("a part's track is named after its object: leave out name"));
            }
            Some(part)
        }
        ("active" | "clips", None) => return Err(bad("give the part (a scene object) the track is for")),
        _ => return Err(bad("kind is \"sound\", \"event\", \"active\" or \"clips\"")),
    };
    let name = p.name.unwrap_or_default();
    let track = change(session, |timeline| {
        let count = timeline.parts.len();
        let cutscene = timeline.cutscene.get_or_insert_with(Default::default);
        Ok(match (p.kind.as_str(), part) {
            ("sound", _) => {
                cutscene.sounds.push(SoundTrack { name, keys: Vec::new() });
                TrackRef::Sound { index: cutscene.sounds.len() - 1 }
            }
            ("event", _) => {
                cutscene.events.push(EventTrack { name, keys: Vec::new() });
                TrackRef::Event { index: cutscene.events.len() - 1 }
            }
            (kind, Some(part)) => {
                if timeline.part(part).is_none() {
                    if count >= timeline::MAX_PARTS {
                        return Err(failed(format!("a timeline animates at most {} parts", timeline::MAX_PARTS)));
                    }
                    timeline.parts.push(timeline::Part::new(part));
                }
                let Some(entry) = timeline.part_mut(part) else { return Err(failed("the part went missing")) };
                if kind == "active" {
                    if entry.active.is_some() {
                        return Err(failed("the part already has an On/Off track"));
                    }
                    entry.active = Some(Vec::new());
                    TrackRef::Active { part }
                } else {
                    if entry.clips.is_some() {
                        return Err(failed("the part already has a clip track"));
                    }
                    entry.clips = Some(Vec::new());
                    TrackRef::Clips { part }
                }
            }
            _ => return Err(bad("kind is \"sound\", \"event\", \"active\" or \"clips\"")),
        })
    })?;
    Ok(json!({ "track": track }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TrackParams {
    track: TrackRef,
}

fn track_remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: TrackParams = parse(params)?;
    change(session, |timeline| {
        let missing = || failed("the cutscene has no such track");
        match p.track {
            TrackRef::Cuts => return Err(failed("the camera cuts stay: delete their keys instead")),
            TrackRef::Sound { index } => {
                let sounds = &mut timeline.cutscene.as_mut().ok_or_else(missing)?.sounds;
                if index >= sounds.len() {
                    return Err(missing());
                }
                sounds.remove(index);
            }
            TrackRef::Event { index } => {
                let events = &mut timeline.cutscene.as_mut().ok_or_else(missing)?.events;
                if index >= events.len() {
                    return Err(missing());
                }
                events.remove(index);
            }
            TrackRef::Active { part } => {
                timeline.part_mut(part).and_then(|p| p.active.take()).ok_or_else(missing)?;
            }
            TrackRef::Clips { part } => {
                timeline.part_mut(part).and_then(|p| p.clips.take()).ok_or_else(missing)?;
            }
        }
        Ok(())
    })?;
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeySetParams {
    track: TrackRef,
    #[serde(default)]
    time: Option<f32>,
    #[serde(default)]
    camera: Option<StableId>,
    #[serde(default)]
    blend: Option<f32>,
    #[serde(default)]
    sound: Option<String>,
    #[serde(default)]
    volume: Option<f32>,
    #[serde(default)]
    target: Option<Option<StableId>>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    function: Option<String>,
    #[serde(default)]
    value: Option<f32>,
    #[serde(default)]
    on: Option<bool>,
    #[serde(default)]
    clip: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    fade: Option<f32>,
    #[serde(default)]
    looping: Option<bool>,
}

impl KeySetParams {
    /// The names of the settings given that `kind`'s keys do not have.
    fn foreign(&self, kind: &TrackRef) -> Vec<&'static str> {
        let given = [
            ("camera", self.camera.is_some()),
            ("blend", self.blend.is_some()),
            ("sound", self.sound.is_some()),
            ("volume", self.volume.is_some()),
            ("target", self.target.is_some()),
            ("message", self.message.is_some()),
            ("function", self.function.is_some()),
            ("value", self.value.is_some()),
            ("on", self.on.is_some()),
            ("clip", self.clip.is_some()),
            ("state", self.state.is_some()),
            ("fade", self.fade.is_some()),
            ("looping", self.looping.is_some()),
        ];
        let own: &[&str] = match kind {
            TrackRef::Cuts => &["camera", "blend"],
            TrackRef::Sound { .. } => &["sound", "volume"],
            TrackRef::Event { .. } => &["target", "message", "function", "value"],
            TrackRef::Active { .. } => &["on"],
            TrackRef::Clips { .. } => &["clip", "state", "fade", "looping"],
        };
        given.into_iter().filter(|(name, on)| *on && !own.contains(name)).map(|(name, _)| name).collect()
    }
}

fn number(value: Option<f32>, what: &str) -> Result<Option<f32>, CommandError> {
    match value {
        Some(v) if !v.is_finite() => Err(bad(format!("{what} must be a finite number"))),
        other => Ok(other),
    }
}

/// Places `key` on `keys`, or changes the one at its moment with `edit`; a new one starts from
/// `fresh`, which is `None` when the key needs settings to be made.
fn put<T: Timed + Clone>(keys: &mut Vec<T>, time: f32, fresh: Option<T>, edit: impl FnOnce(&mut T)) -> Result<(), CommandError> {
    let mut key = match timeline::index_at(keys, time) {
        Some(at) => keys[at].clone(),
        None => {
            if keys.len() >= timeline::MAX_KEYS {
                return Err(failed(format!("a track has at most {} keys", timeline::MAX_KEYS)));
            }
            fresh.ok_or_else(|| bad("a new key needs its settings (see the command's help)"))?
        }
    };
    edit(&mut key);
    timeline::place_at(keys, key);
    Ok(())
}

fn key_set(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: KeySetParams = parse(params)?;
    let foreign = p.foreign(&p.track);
    if !foreign.is_empty() {
        return Err(bad(format!("this track's keys have no {}", foreign.join(", "))));
    }
    let blend = number(p.blend, "blend")?;
    let volume = number(p.volume, "volume")?;
    let value = number(p.value, "value")?;
    let fade = number(p.fade, "fade")?;
    if let Some(camera) = p.camera
        && !session.scene.contains(camera)
    {
        return Err(bad(format!("the scene has no object {camera}")));
    }
    if let Some(Some(target)) = p.target
        && !session.scene.contains(target)
    {
        return Err(bad(format!("the scene has no object {target}")));
    }
    let doc = session.timeline().ok_or_else(|| failed("open or create a cutscene first"))?;
    let time = p.time.unwrap_or(doc.playhead);
    timeline::check_time(time, doc.timeline.length).map_err(bad)?;
    let time = time.min(doc.timeline.length);
    change(session, |timeline| {
        let missing = || failed("the cutscene has no such track");
        match &p.track {
            TrackRef::Cuts => {
                let cuts = &mut timeline.cutscene.get_or_insert_with(Default::default).cuts;
                let fresh = p.camera.map(|camera| Cut { time, camera, blend: 0.0 });
                put(cuts, time, fresh, |key| {
                    key.camera = p.camera.unwrap_or(key.camera);
                    key.blend = blend.unwrap_or(key.blend);
                })
            }
            TrackRef::Sound { index } => {
                let track = timeline.cutscene.as_mut().and_then(|c| c.sounds.get_mut(*index)).ok_or_else(missing)?;
                let fresh = p.sound.clone().map(|sound| SoundKey { time, sound, volume: 1.0 });
                put(&mut track.keys, time, fresh, |key| {
                    key.sound = p.sound.clone().unwrap_or_else(|| key.sound.clone());
                    key.volume = volume.unwrap_or(key.volume);
                })
            }
            TrackRef::Event { index } => {
                let track = timeline.cutscene.as_mut().and_then(|c| c.events.get_mut(*index)).ok_or_else(missing)?;
                let fresh = (p.message.is_some() || p.function.is_some()).then(|| EventKey {
                    time,
                    target: None,
                    message: String::new(),
                    function: String::new(),
                    value: 0.0,
                });
                put(&mut track.keys, time, fresh, |key| {
                    // A message given takes the place of a function, and the other way round.
                    if let Some(message) = &p.message {
                        key.message.clone_from(message);
                        key.function.clear();
                    }
                    if let Some(function) = &p.function {
                        key.function.clone_from(function);
                        if p.message.is_none() {
                            key.message.clear();
                        }
                    }
                    key.target = p.target.unwrap_or(key.target);
                    key.value = value.unwrap_or(key.value);
                })
            }
            TrackRef::Active { part } => {
                let keys = timeline.part_mut(*part).and_then(|p| p.active.as_mut()).ok_or_else(missing)?;
                let fresh = Some(ActiveKey { time, on: true });
                put(keys, time, fresh, |key| key.on = p.on.unwrap_or(key.on))
            }
            TrackRef::Clips { part } => {
                let keys = timeline.part_mut(*part).and_then(|p| p.clips.as_mut()).ok_or_else(missing)?;
                let fresh =
                    (p.clip.is_some() || p.state.is_some()).then(|| ClipKey { time, clip: String::new(), state: String::new(), fade: 0.2, looping: false });
                put(keys, time, fresh, |key| {
                    // A clip given takes the place of a state, and the other way round.
                    if let Some(clip) = &p.clip {
                        key.clip.clone_from(clip);
                        key.state.clear();
                    }
                    if let Some(state) = &p.state {
                        key.state.clone_from(state);
                        if p.clip.is_none() {
                            key.clip.clear();
                        }
                    }
                    key.fade = fade.unwrap_or(key.fade);
                    key.looping = p.looping.unwrap_or(key.looping);
                })
            }
        }
    })?;
    Ok(json!({ "time": time }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyParams {
    track: TrackRef,
    time: f32,
}

/// Takes the key at `time` off `keys`.
fn take<T: Timed>(keys: &mut Vec<T>, time: f32) -> Result<T, CommandError> {
    let at = timeline::index_at(keys, time).ok_or_else(|| failed(format!("the track has no key at {time} s")))?;
    Ok(keys.remove(at))
}

/// Does `edit` with the keys of `track`, whatever their kind.
fn with_keys<R>(timeline: &mut Timeline, track: &TrackRef, edit: impl KeysEdit<R>) -> Result<R, CommandError> {
    let missing = || failed("the cutscene has no such track");
    match track {
        TrackRef::Cuts => edit.run(&mut timeline.cutscene.get_or_insert_with(Default::default).cuts),
        TrackRef::Sound { index } => edit.run(&mut timeline.cutscene.as_mut().and_then(|c| c.sounds.get_mut(*index)).ok_or_else(missing)?.keys),
        TrackRef::Event { index } => edit.run(&mut timeline.cutscene.as_mut().and_then(|c| c.events.get_mut(*index)).ok_or_else(missing)?.keys),
        TrackRef::Active { part } => edit.run(timeline.part_mut(*part).and_then(|p| p.active.as_mut()).ok_or_else(missing)?),
        TrackRef::Clips { part } => edit.run(timeline.part_mut(*part).and_then(|p| p.clips.as_mut()).ok_or_else(missing)?),
    }
}

/// An edit that works on keys of any kind.
trait KeysEdit<R> {
    fn run<T: Timed + Clone + Retime>(self, keys: &mut Vec<T>) -> Result<R, CommandError>;
}

/// A key whose moment can change.
trait Retime {
    fn set_time(&mut self, time: f32);
}

macro_rules! retime {
    ($($kind:ty),*) => {
        $(impl Retime for $kind {
            fn set_time(&mut self, time: f32) {
                self.time = time;
            }
        })*
    };
}
retime!(Cut, SoundKey, EventKey, ActiveKey, ClipKey);

struct Remove(f32);

impl KeysEdit<()> for Remove {
    fn run<T: Timed + Clone + Retime>(self, keys: &mut Vec<T>) -> Result<(), CommandError> {
        take(keys, self.0).map(|_| ())
    }
}

struct Move {
    from: f32,
    to: f32,
}

impl KeysEdit<()> for Move {
    fn run<T: Timed + Clone + Retime>(self, keys: &mut Vec<T>) -> Result<(), CommandError> {
        let mut key = take(keys, self.from)?;
        key.set_time(self.to);
        timeline::place_at(keys, key);
        Ok(())
    }
}

fn key_remove(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: KeyParams = parse(params)?;
    if !p.time.is_finite() {
        return Err(bad("time must be a finite number"));
    }
    change(session, |timeline| with_keys(timeline, &p.track, Remove(p.time)))?;
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveParams {
    track: TrackRef,
    time: f32,
    to: f32,
}

fn key_move(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: MoveParams = parse(params)?;
    if !p.time.is_finite() {
        return Err(bad("time must be a finite number"));
    }
    let length = session.timeline().map_or(0.0, |d| d.timeline.length);
    timeline::check_time(p.to, length).map_err(bad)?;
    let to = p.to.min(length);
    change(session, |timeline| with_keys(timeline, &p.track, Move { from: p.time, to }))?;
    Ok(json!({ "time": to }))
}

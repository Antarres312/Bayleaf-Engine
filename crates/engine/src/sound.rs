//! Sound in play mode (the `audio` feature, `crates/audio`): Audio Source components, scripts'
//! requests and the `audio.*` commands. Sounds are heard only in sessions that turn sound on (the
//! editor and the player); the others, such as the CLI, agents and tests, play them silently, in
//! time, so what plays and when stays the same. Builds without the feature say so instead.

use bayleaf_core::StableId;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::play::playing;
use crate::{CommandError, CommandSpec, Mutates, Prompt, Session, parse};

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "audio.playing",
            label: "Sounds Playing",
            menu: "",
            shortcut: "",
            params: "none; returns {heard, sounds: [{id, source, object, seconds, looping, volume, group}], groups: [{name, volume, level}]}: the sounds playing now (heard is false where play is silent), and each sound group's own volume and how loud it is heard now (with the groups it is in, mute, Sound Areas and ducking)",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: |s| playing(s),
            run: playing_command,
        },
        CommandSpec {
            id: "audio.play",
            label: "Play Sound",
            menu: "",
            shortcut: "",
            params: "{id}: plays the object's Audio Source; returns {sound}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: |s| playing(s),
            run: play_command,
        },
        CommandSpec {
            id: "audio.stop",
            label: "Stop Sound",
            menu: "",
            shortcut: "",
            params: "{id}: stops the sounds the object plays; returns {stopped}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: |s| playing(s),
            run: stop_command,
        },
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdParams {
    id: StableId,
}

fn playing_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    parse::<crate::play::NoParams>(params)?;
    imp::playing(session).map_err(CommandError::Failed)
}

fn play_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: IdParams = parse(params)?;
    let sound = imp::play_object(session, p.id).map_err(CommandError::Failed)?;
    Ok(json!({ "sound": sound }))
}

fn stop_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: IdParams = parse(params)?;
    let stopped = imp::stop_object(session, p.id).map_err(CommandError::Failed)?;
    Ok(json!({ "stopped": stopped }))
}

pub(crate) use imp::{kept, play_at, play_flat, play_object, play_placed, set_group_volumes, start_sources, stop_object, stop_sound, update};

#[cfg(feature = "audio")]
mod imp {
    use std::collections::HashMap;

    use bayleaf_audio::{AreaEffect, Audio, Echo, Effects, Filter, GroupSpec, Listener, Place, Start};
    use bayleaf_core::StableId;
    use bayleaf_core::math::DVec3;
    use bayleaf_scene::components::{AudioSource, EFFECTS_GROUP, SoundArea, SoundEcho, SoundFilter};
    use serde_json::{Value, json};

    use crate::Session;
    use crate::sound_groups::SoundGroup;

    /// Sound for a new play session: heard when the session turns sound on, the project uses the
    /// Sound module and there is a device. Its groups are the project's, at the volumes the
    /// game's settings left them.
    pub(crate) fn open(session: &Session) -> (Audio, Option<crate::Message>) {
        let (groups, _) = crate::sound_groups::starting(session);
        let specs: Vec<GroupSpec> = groups.iter().map(spec).collect();
        if !session.sound || !crate::modules::is_on(session, "audio") {
            let audio = Audio::silent(bayleaf_audio::SILENT_RATE);
            audio.with(|mixer| mixer.set_groups(specs));
            return (audio, None);
        }
        let audio = Audio::open();
        audio.with(|mixer| mixer.set_groups(specs));
        let why = audio.silent_because.clone().map(|why| crate::msg!("Sounds play silently: {why}.", why = why));
        (audio, why)
    }

    fn filter(filter: SoundFilter) -> Filter {
        Filter { on: filter.on, cutoff: filter.cutoff }
    }

    fn echo(echo: SoundEcho) -> Echo {
        Echo { on: echo.on, delay: echo.delay, feedback: echo.feedback, mix: echo.mix }
    }

    /// A project's group as the mixer takes it.
    pub(crate) fn spec(group: &SoundGroup) -> GroupSpec {
        GroupSpec {
            name: group.name.clone(),
            parent: group.parent.clone(),
            volume: group.volume,
            muted: group.muted,
            effects: Effects { high_pass: filter(group.high_pass), low_pass: filter(group.low_pass), echo: echo(group.echo) },
            duck: group.duck.as_ref().map(|d| bayleaf_audio::Duck { group: d.group.clone(), amount: d.amount, attack: d.attack, release: d.release }),
        }
    }

    /// What a Sound Area does to its group, as the mixer takes it.
    pub(crate) fn area_effect(area: &SoundArea) -> AreaEffect {
        let group = if area.group.is_empty() { crate::sound_groups::MASTER.to_owned() } else { area.group.clone() };
        AreaEffect {
            group,
            volume: area.volume,
            effects: Effects { high_pass: filter(area.high_pass), low_pass: filter(area.low_pass), echo: echo(area.echo) },
        }
    }

    /// How much of a Sound Area reaches `listener`: 1 inside its box, fading to 0 at its Fade
    /// Distance outside (world units, as the object's scale sizes the box).
    pub(crate) fn area_reach(area: &SoundArea, world: bayleaf_core::math::DMat4, listener: DVec3) -> f32 {
        let (scale, rotation, translation) = world.to_scale_rotation_translation();
        let half = DVec3::from(area.size.map(f64::from)) * scale.abs() * 0.5;
        let local = rotation.inverse() * (listener - translation);
        bayleaf_audio::area_weight(local.to_array(), half.to_array(), area.fade_distance)
    }

    /// Sets group volumes in the mixer, as the game's settings changed them.
    pub(crate) fn set_group_volumes(session: &mut Session, volumes: &[(String, f32)]) {
        let Some(audio) = session.play.as_ref().and_then(|p| p.audio.as_ref()) else { return };
        audio.with(|mixer| {
            for (name, volume) in volumes {
                mixer.set_group_volume(name, *volume);
            }
        });
    }

    fn audio(session: &mut Session) -> Result<&mut Audio, String> {
        session.play.as_mut().and_then(|p| p.audio.as_mut()).ok_or_else(|| "play mode is not running".to_owned())
    }

    /// The sound file of a project path, inside the readable folders: decoded once, or played
    /// straight from the file when its import settings say to stream it.
    fn clip(session: &mut Session, relative: &str) -> Result<bayleaf_audio::Sound, String> {
        let path = session.allowed(&session.script_dir().join(relative), crate::confine::Access::Read).map_err(|e| e.to_string())?;
        // A sound with a stand-in in the game's language plays as the stand-in's settings say.
        let settings = bayleaf_render::assets::import::ImportSettings::read_for(&bayleaf_core::files::stand_in(&path))?;
        let stream = settings.and_then(|s| s.sound).is_some_and(|s| s.stream);
        audio(session)?.sound(&path, stream)
    }

    /// Plays `object`'s Audio Source; returns the sound's id.
    pub(crate) fn play_object(session: &mut Session, object: StableId) -> Result<u64, String> {
        let source = session.scene.get::<AudioSource>(object).cloned().ok_or("it has no Audio Source")?;
        if source.clip.is_empty() {
            return Err("its Audio Source has no sound file".to_owned());
        }
        let clip = clip(session, &source.clip)?;
        let at = session.scene.world_matrix(object).map_or(DVec3::ZERO, |m| m.w_axis.truncate());
        let place = source.spatial.then_some(Place { at, range: f64::from(source.range) });
        let start = Start { volume: source.volume, looping: source.looping, place, group: &source.group };
        audio(session)?
            .with(|mixer| mixer.play_sound(&clip, &source.clip, Some(object), start))?
            .ok_or_else(|| format!("{} sounds already play", bayleaf_audio::MAX_VOICES))
    }

    pub(crate) fn stop_object(session: &mut Session, object: StableId) -> Result<usize, String> {
        Ok(audio(session)?.with(|mixer| mixer.stop(Some(object), None)))
    }

    /// Plays a sound file once from a world position.
    pub(crate) fn play_at(session: &mut Session, relative: &str, position: [f32; 3], volume: f32) -> Result<u64, String> {
        let clip = clip(session, relative)?;
        let place = Place { at: DVec3::from(position.map(f64::from)), range: 30.0 };
        let start = Start { volume, looping: false, place: Some(place), group: EFFECTS_GROUP };
        audio(session)?
            .with(|mixer| mixer.play_sound(&clip, relative, None, start))?
            .ok_or_else(|| format!("{} sounds already play", bayleaf_audio::MAX_VOICES))
    }

    /// Plays a sound file once, heard the same everywhere (a cutscene's sound), as `owner`'s: it
    /// stops with the sounds `owner` plays. It plays into the Effects group.
    pub(crate) fn play_flat(session: &mut Session, relative: &str, volume: f32, owner: StableId) -> Result<u64, String> {
        let clip = clip(session, relative)?;
        let start = Start { volume, looping: false, place: None, group: EFFECTS_GROUP };
        audio(session)?
            .with(|mixer| mixer.play_sound(&clip, relative, Some(owner), start))?
            .ok_or_else(|| format!("{} sounds already play", bayleaf_audio::MAX_VOICES))
    }

    /// Plays a sound file once from `object`'s place, following it as it moves, heard up to
    /// `range` away (a cutscene's sound placed in the world). It plays into the Effects group.
    pub(crate) fn play_placed(session: &mut Session, relative: &str, volume: f32, object: StableId, range: f32) -> Result<u64, String> {
        let clip = clip(session, relative)?;
        let at = session.scene.world_matrix(object).map(|m| m.w_axis.truncate()).ok_or("the object it plays at is not in the scene")?;
        let place = Place { at, range: f64::from(range) };
        let start = Start { volume, looping: false, place: Some(place), group: EFFECTS_GROUP };
        audio(session)?
            .with(|mixer| mixer.play_sound(&clip, relative, Some(object), start))?
            .ok_or_else(|| format!("{} sounds already play", bayleaf_audio::MAX_VOICES))
    }

    /// Stops the sound `id`; returns whether it was playing.
    pub(crate) fn stop_sound(session: &mut Session, id: u64) -> Result<bool, String> {
        Ok(audio(session)?.with(|mixer| mixer.stop(None, Some(id))) > 0)
    }

    /// Starts the Audio Sources that play on start: the whole scene's (`roots` `None`), or those of
    /// objects under `roots`. One off in the world waits, and starts when its object comes on.
    /// Returns what could not play.
    pub(crate) fn start_sources(session: &mut Session, roots: Option<&[StableId]>) -> Vec<crate::Message> {
        // Each spawn asks: a scene without Audio Sources is not walked.
        if !crate::modules::is_on(session, "audio") || !session.scene.any_has::<AudioSource>() {
            return Vec::new();
        }
        let (starting, waiting): (Vec<StableId>, Vec<StableId>) = session
            .scene
            .world_matrices()
            .into_iter()
            .map(|(id, _)| id)
            .filter(|id| roots.is_none_or(|roots| roots.iter().any(|r| r == id || session.scene.is_inside(*id, *r))))
            .filter(|id| session.scene.get::<AudioSource>(*id).is_some_and(|s| s.play_on_start && !s.clip.is_empty()))
            .partition(|id| session.scene.is_active(*id));
        if let Some(play) = session.play.as_mut() {
            play.sounds_waiting.extend(waiting);
        }
        start_now(session, starting)
    }

    /// Plays the sounds of these objects' Audio Sources; returns what could not play.
    fn start_now(session: &mut Session, starting: Vec<StableId>) -> Vec<crate::Message> {
        let mut problems = Vec::new();
        for id in starting {
            if let Err(why) = play_object(session, id) {
                let who = session.scene.name(id).unwrap_or("Object").to_owned();
                problems.push(crate::msg!("[{who}] cannot play its sound: {why}", who = who, why = why));
            }
        }
        problems
    }

    /// Moves the listener (the first camera) and the sounds of objects, drops the sounds of objects
    /// that are gone or off in the world, starts those waiting for their object to come on, gives
    /// the groups what the Sound Areas around the listener do to them, and, where play is silent,
    /// moves the sounds on by `seconds`.
    pub(crate) fn update(session: &mut Session, seconds: f64) {
        let Some(play) = session.play.as_mut() else { return };
        if !play.sounds_waiting.is_empty() {
            let came_on: Vec<StableId> = play.sounds_waiting.iter().copied().filter(|id| session.scene.is_active(*id)).collect();
            play.sounds_waiting.retain(|id| session.scene.contains(*id) && !came_on.contains(id));
            for problem in start_now(session, came_on) {
                session.say(crate::Level::Error, problem);
            }
        }
        let Some(play) = session.play.as_ref() else { return };
        let Some(audio) = play.audio.as_ref() else { return };
        let scene = &session.scene;
        // Only what is on in the world is heard, hears or changes the sound around it.
        let matrices = scene.active_world_matrices();
        // The camera the game shows hears: a cutscene's, else the first.
        let live = bayleaf_render::camera_object(scene).and_then(|id| scene.world_matrix(id));
        let listener = live
            .or_else(|| matrices.iter().find(|(id, _)| bayleaf_scene::components::screen_camera(scene, *id)).map(|(_, m)| *m))
            .map_or_else(Listener::default, |m| Listener { at: m.w_axis.truncate(), right: m.x_axis.truncate() });
        let owners: Vec<StableId> = audio.with(|mixer| mixer.voices().iter().filter_map(|v| v.owner).collect());
        let places: HashMap<StableId, DVec3> = matrices.iter().filter(|(id, _)| owners.contains(id)).map(|(id, m)| (*id, m.w_axis.truncate())).collect();
        let on: std::collections::HashSet<StableId> = matrices.iter().map(|(id, _)| *id).collect();
        audio.with(|mixer| mixer.place(listener, &places, |id| !on.contains(&id)));
        let areas: Vec<(AreaEffect, f32)> = matrices
            .iter()
            .filter_map(|(id, m)| scene.get::<SoundArea>(*id).map(|area| (area_effect(area), area_reach(area, *m, listener.at))))
            .filter(|(_, reach)| *reach > 0.0)
            .collect();
        audio.with(|mixer| mixer.set_areas(&areas));
        audio.advance(seconds);
        // Sounds no longer played, past the budget or with their pack unloaded, are let go now
        // and then: a check of their files each step would cost more than it saves.
        let budget = crate::project_cmds::MemoryBudgets::bytes(play.memory.sounds);
        let due = (play.time / TRIM_EVERY).floor() != ((play.time - seconds) / TRIM_EVERY).floor();
        if due && let Some(audio) = session.play.as_mut().and_then(|p| p.audio.as_mut()) {
            audio.trim(budget);
        }
    }

    /// The kept sounds, each with its bytes in memory.
    pub(crate) fn kept(session: &Session) -> Vec<(std::path::PathBuf, u64)> {
        session.play.as_ref().and_then(|p| p.audio.as_ref()).map(Audio::kept).unwrap_or_default()
    }

    /// Seconds of play between trims of the sounds kept.
    const TRIM_EVERY: f64 = 0.5;

    pub(crate) fn playing(session: &mut Session) -> Result<Value, String> {
        let audio = audio(session)?;
        let rate = audio.rate();
        let sounds: Vec<Value> = audio.with(|mixer| {
            mixer
                .voices()
                .iter()
                .map(|v| {
                    json!({ "id": v.id, "source": v.source, "object": v.owner, "seconds": v.seconds(rate), "looping": v.looping, "volume": v.volume, "group": v.group })
                })
                .collect()
        });
        let groups: Vec<Value> = audio
            .with(|mixer| mixer.group_levels().into_iter().map(|(name, volume, level)| json!({ "name": name, "volume": volume, "level": level })).collect());
        Ok(json!({ "heard": audio.is_heard(), "sounds": sounds, "groups": groups }))
    }
}

#[cfg(not(feature = "audio"))]
mod imp {
    use bayleaf_core::StableId;
    use serde_json::Value;

    use crate::Session;

    const NO_SOUND: &str = "this build of Bayleaf has no sound (the `audio` feature)";

    pub(crate) fn kept(_: &Session) -> Vec<(std::path::PathBuf, u64)> {
        Vec::new()
    }

    pub(crate) fn play_object(_: &mut Session, _: StableId) -> Result<u64, String> {
        Err(NO_SOUND.to_owned())
    }

    pub(crate) fn stop_object(_: &mut Session, _: StableId) -> Result<usize, String> {
        Err(NO_SOUND.to_owned())
    }

    pub(crate) fn play_at(_: &mut Session, _: &str, _: [f32; 3], _: f32) -> Result<u64, String> {
        Err(NO_SOUND.to_owned())
    }

    pub(crate) fn play_flat(_: &mut Session, _: &str, _: f32, _: StableId) -> Result<u64, String> {
        Err(NO_SOUND.to_owned())
    }

    pub(crate) fn play_placed(_: &mut Session, _: &str, _: f32, _: StableId, _: f32) -> Result<u64, String> {
        Err(NO_SOUND.to_owned())
    }

    pub(crate) fn stop_sound(_: &mut Session, _: u64) -> Result<bool, String> {
        Err(NO_SOUND.to_owned())
    }

    pub(crate) fn start_sources(_: &mut Session, _: Option<&[StableId]>) -> Vec<crate::Message> {
        Vec::new()
    }

    pub(crate) fn update(_: &mut Session, _: f64) {}

    pub(crate) fn set_group_volumes(_: &mut Session, _: &[(String, f32)]) {}

    pub(crate) fn playing(_: &mut Session) -> Result<Value, String> {
        Err(NO_SOUND.to_owned())
    }
}

#[cfg(feature = "audio")]
pub(crate) use imp::open;

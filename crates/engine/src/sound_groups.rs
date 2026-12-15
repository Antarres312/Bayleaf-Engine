//! Sound groups: the project's groups of sounds (Project Settings > Sound, `settings.sound`), each
//! with a volume, a mute, effects (high-pass, low-pass, echo) and ducking, nested under the master
//! group; the `sound.*` commands that change them; and the volumes a game's settings give them
//! while it plays, which scripts and agents set and which are kept for the next plays in the
//! project's `saves/sound.json`, beside the language. Every Audio Source names its group; mixing
//! is in `bayleaf_audio::groups`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use bayleaf_scene::components::{SoundEcho, SoundFilter, check_group_name};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::confine::Access;
use crate::project_cmds::{PROJECT_VERSION, ProjectFile, project_file_in};
use crate::{CommandError, CommandSpec, Level, Mutates, Prompt, Session, always, parse};

/// The group every other plays into; it is always the first.
pub const MASTER: &str = "Master";
/// Most groups a project has.
pub const MAX_GROUPS: usize = 32;
/// Longest time ducking takes to go down or come back, in seconds.
pub const MAX_DUCK_SECONDS: f32 = 10.0;

/// One group of sounds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SoundGroup {
    pub name: String,
    /// The group it plays into, by name; empty only for the master group.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub parent: String,
    /// 0 silent, 1 as mixed.
    #[serde(default = "one")]
    pub volume: f32,
    #[serde(default)]
    pub muted: bool,
    #[serde(default = "SoundFilter::low_pass")]
    pub low_pass: SoundFilter,
    #[serde(default = "SoundFilter::high_pass")]
    pub high_pass: SoundFilter,
    #[serde(default)]
    pub echo: SoundEcho,
    /// Lowers another group while this one has sounds playing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duck: Option<SoundDuck>,
}

fn one() -> f32 {
    1.0
}

impl SoundGroup {
    /// A group at full volume with no effects, in `parent`.
    pub fn new(name: &str, parent: &str) -> Self {
        Self {
            name: name.to_owned(),
            parent: parent.to_owned(),
            volume: 1.0,
            muted: false,
            low_pass: SoundFilter::low_pass(),
            high_pass: SoundFilter::high_pass(),
            echo: SoundEcho::default(),
            duck: None,
        }
    }
}

/// How a group lowers another while it has sounds playing, as voices lower the music.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SoundDuck {
    /// The group lowered, by name.
    pub group: String,
    /// How much lower, from 0 (not at all) to 1 (silent).
    pub amount: f32,
    /// Seconds to go down once a sound starts.
    pub attack: f32,
    /// Seconds to come back once the last one ends.
    pub release: f32,
}

impl Default for SoundDuck {
    fn default() -> Self {
        Self { group: "Music".to_owned(), amount: 0.5, attack: 0.2, release: 0.8 }
    }
}

/// The project's sound groups, the master group first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SoundSettings {
    pub groups: Vec<SoundGroup>,
}

impl Default for SoundSettings {
    /// Master, and Music, Effects and Voices in it, the voices lowering the music.
    fn default() -> Self {
        let mut voices = SoundGroup::new("Voices", MASTER);
        voices.duck = Some(SoundDuck::default());
        Self { groups: vec![SoundGroup::new(MASTER, ""), SoundGroup::new("Music", MASTER), SoundGroup::new("Effects", MASTER), voices] }
    }
}

impl SoundSettings {
    pub fn group(&self, name: &str) -> Option<&SoundGroup> {
        self.groups.iter().find(|g| g.name == name)
    }

    fn group_mut(&mut self, name: &str) -> Result<&mut SoundGroup, CommandError> {
        let names = self.names().join(", ");
        self.groups.iter_mut().find(|g| g.name == name).ok_or_else(|| CommandError::BadParams(format!("there is no sound group {name:?}; they are {names}")))
    }

    /// Adds a group at full volume with no effects, playing into `parent`.
    pub fn add(&mut self, name: &str, parent: &str) -> Result<(), String> {
        check_group_name("name", name)?;
        if self.groups.iter().any(|g| g.name.eq_ignore_ascii_case(name)) {
            return Err(format!("there is already a sound group {name:?}"));
        }
        self.groups.push(SoundGroup::new(name, parent));
        Ok(())
    }

    /// Removes a group (not the master): the groups in it play into its parent, and groups that
    /// ducked it stop.
    pub fn remove(&mut self, name: &str) -> Result<(), String> {
        if name == MASTER {
            return Err(format!("{MASTER} cannot be removed: every group plays into it"));
        }
        let parent = self.group(name).ok_or_else(|| format!("there is no sound group {name:?}"))?.parent.clone();
        self.groups.retain(|g| g.name != name);
        for group in &mut self.groups {
            if group.parent == name {
                group.parent.clone_from(&parent);
            }
            if group.duck.as_ref().is_some_and(|d| d.group == name) {
                group.duck = None;
            }
        }
        Ok(())
    }

    /// Renames a group (not the master), and where groups name it.
    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        if from == to {
            return Ok(());
        }
        if from == MASTER {
            return Err(format!("{MASTER} keeps its name"));
        }
        check_group_name("rename", to)?;
        if self.groups.iter().any(|g| g.name.eq_ignore_ascii_case(to) && g.name != from) {
            return Err(format!("there is already a sound group {to:?}"));
        }
        for group in &mut self.groups {
            if group.name == from {
                group.name = to.to_owned();
            }
            if group.parent == from {
                group.parent = to.to_owned();
            }
            if let Some(duck) = group.duck.as_mut().filter(|d| d.group == from) {
                duck.group = to.to_owned();
            }
        }
        Ok(())
    }

    /// Whether `group` is `ancestor` or plays into it through other groups.
    pub fn is_within(&self, group: &str, ancestor: &str) -> bool {
        let mut at = group;
        for _ in 0..=self.groups.len() {
            if at == ancestor {
                return true;
            }
            match self.group(at) {
                Some(g) if !g.parent.is_empty() => at = &g.parent,
                _ => return false,
            }
        }
        false
    }

    /// The groups' names, the master group first.
    pub fn names(&self) -> Vec<String> {
        self.groups.iter().map(|g| g.name.clone()).collect()
    }

    /// Whether the settings make a tree of groups under the master, with every number in range.
    pub fn check(&self) -> Result<(), String> {
        let Some(master) = self.groups.first() else { return Err("there must be a master group".to_owned()) };
        if master.name != MASTER || !master.parent.is_empty() {
            return Err(format!("the first group must be {MASTER}, in no other group"));
        }
        if self.groups.len() > MAX_GROUPS {
            return Err(format!("a project has at most {MAX_GROUPS} sound groups"));
        }
        for (i, group) in self.groups.iter().enumerate() {
            let name = &group.name;
            check_group_name("a group's name", name)?;
            if name.trim().is_empty() || name.trim() != name {
                return Err(format!("{name:?}: a group's name has letters and no spaces at its ends"));
            }
            if self.groups[..i].iter().any(|g| g.name.eq_ignore_ascii_case(name)) {
                return Err(format!("two groups are named {name:?}"));
            }
            if i > 0 {
                if group.parent == *name || self.group(&group.parent).is_none() {
                    return Err(format!("{name} must play into another of the project's groups"));
                }
                // Up the parents to the master, never round in a loop.
                let mut at = group;
                for _ in 0..=self.groups.len() {
                    match self.group(&at.parent) {
                        Some(parent) => at = parent,
                        None => break,
                    }
                }
                if !at.parent.is_empty() {
                    return Err(format!("{name} plays into itself through other groups"));
                }
            }
            if !(group.volume.is_finite() && (0.0..=1.0).contains(&group.volume)) {
                return Err(format!("{name}: volume must be between 0 and 1"));
            }
            group.low_pass.check(&format!("{name}: lowPass"))?;
            group.high_pass.check(&format!("{name}: highPass"))?;
            group.echo.check(&format!("{name}: echo"))?;
            if let Some(duck) = &group.duck {
                if duck.group == *name || self.group(&duck.group).is_none() {
                    return Err(format!("{name} must duck another of the project's groups"));
                }
                if !(duck.amount.is_finite() && (0.0..=1.0).contains(&duck.amount)) {
                    return Err(format!("{name}: duck.amount must be between 0 and 1"));
                }
                for (what, seconds) in [("attack", duck.attack), ("release", duck.release)] {
                    if !(seconds.is_finite() && (0.0..=MAX_DUCK_SECONDS).contains(&seconds)) {
                        return Err(format!("{name}: duck.{what} must be between 0 and {MAX_DUCK_SECONDS} seconds"));
                    }
                }
            }
        }
        Ok(())
    }

    /// The groups with `volumes` (a game's settings, by name) in place of their own.
    pub fn with_volumes(&self, volumes: &BTreeMap<String, f32>) -> Vec<SoundGroup> {
        self.groups
            .iter()
            .map(|g| {
                let mut g = g.clone();
                if let Some(v) = volumes.get(&g.name).filter(|v| v.is_finite()) {
                    g.volume = v.clamp(0.0, 1.0);
                }
                g
            })
            .collect()
    }
}

/// Where the game's group volumes are kept between plays, relative to the project folder.
pub const VOLUMES_FILE: &str = "saves/sound.json";
const VOLUMES_FORMAT: &str = "bayleaf.soundVolumes";
const VOLUMES_VERSION: u32 = 1;
/// Largest volumes file read, in bytes.
const MAX_VOLUMES_FILE: u64 = 64 << 10;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VolumesFile {
    format: String,
    version: u32,
    volumes: BTreeMap<String, f32>,
}

fn volumes_path(session: &Session) -> Option<PathBuf> {
    session.project_dir().map(|dir| dir.join(VOLUMES_FILE))
}

/// The group volumes the game's settings gave in an earlier play: empty when there is no project
/// or nothing kept yet.
pub fn read_volumes(session: &Session) -> Result<BTreeMap<String, f32>, String> {
    let Some(path) = volumes_path(session) else { return Ok(BTreeMap::new()) };
    let path = session.allowed(&path, Access::Read).map_err(|e| e.to_string())?;
    match bayleaf_core::files::len(&path) {
        Ok(len) if len > MAX_VOLUMES_FILE => return Err(format!("{} is larger than {MAX_VOLUMES_FILE} bytes", path.display())),
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    }
    let text = bayleaf_core::files::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let file: VolumesFile = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    if file.format != VOLUMES_FORMAT || file.version != VOLUMES_VERSION {
        return Err(format!("{} is not a version {VOLUMES_VERSION} sound volumes file", path.display()));
    }
    Ok(file.volumes)
}

/// Keeps the group volumes for the next plays.
pub fn write_volumes(session: &Session, volumes: &[(String, f32)]) -> Result<PathBuf, String> {
    let path = volumes_path(session).ok_or("sound volumes are kept only in a project")?;
    let path = session.allowed(&path, Access::Write).map_err(|e| e.to_string())?;
    if let Some(folder) = path.parent() {
        bayleaf_core::files::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    let file = VolumesFile { format: VOLUMES_FORMAT.to_owned(), version: VOLUMES_VERSION, volumes: volumes.iter().cloned().collect() };
    let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    bayleaf_core::files::write(&path, text + "\n").map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// The project's groups as a play starts: their volumes as the game's settings left them last
/// time; and why those could not be read, if they could not.
pub(crate) fn starting(session: &Session) -> (Vec<SoundGroup>, Option<crate::Message>) {
    let settings = crate::project_cmds::settings_of(session).sound;
    match read_volumes(session) {
        Ok(volumes) => (settings.with_volumes(&volumes), None),
        Err(problem) => (settings.groups, Some(crate::msg!("The sound volumes from the last play could not be read: {problem}", problem = problem))),
    }
}

/// The volumes scripts read and set, for a new script host.
pub(crate) fn for_play(groups: &[SoundGroup]) -> bayleaf_script::SharedVolumes {
    std::sync::Arc::new(bayleaf_script::SoundVolumes::new(groups.iter().map(|g| (g.name.clone(), g.volume)).collect()))
}

/// After scripts or an agent changed group volumes: the mixer follows, and the project keeps them
/// for the next plays.
pub(crate) fn keep_volumes(session: &mut Session) {
    let Some(volumes) = session.play.as_ref().map(|p| p.host.sound_volumes()) else { return };
    if !volumes.take_changed() {
        return;
    }
    let all = volumes.all();
    crate::sound::set_group_volumes(session, &all);
    if session.project_dir().is_none() {
        return;
    }
    if let Err(error) = write_volumes(session, &all) {
        session.say(Level::Error, crate::msg!("The sound volumes could not be kept for the next play: {error}", error = error));
    }
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    let in_project: fn(&Session) -> Result<(), crate::Message> =
        |s| if s.project_dir().is_some() { Ok(()) } else { Err(crate::msg!("open a project first; scenes outside a project use the default sound groups")) };
    vec![
        CommandSpec {
            id: "sound.groups",
            label: "Sound Groups",
            menu: "",
            shortcut: "",
            params: "none; returns {groups: [{name, parent, volume, muted, lowPass: {on, cutoff}, highPass: {on, cutoff}, echo: {on, delay, feedback, mix}, duck?: {group, amount, attack, release}}]}: the project's sound groups, Master first (the defaults outside a project)",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: always,
            run: groups_command,
        },
        CommandSpec {
            id: "sound.group.add",
            label: "Add Sound Group",
            menu: "",
            shortcut: "",
            params: "{name, parent?}: adds a sound group at full volume with no effects, playing into parent (Master when not given); returns {groups}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: in_project,
            run: add_command,
        },
        CommandSpec {
            id: "sound.group.remove",
            label: "Remove Sound Group",
            menu: "",
            shortcut: "",
            params: "{name}: removes a sound group (not Master); the groups in it play into its parent, and groups that ducked it stop; sounds that named it play into Master. Returns {groups}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: in_project,
            run: remove_command,
        },
        CommandSpec {
            id: "sound.group.set",
            label: "Change Sound Group",
            menu: "",
            shortcut: "",
            params: "{name, rename?, parent?, volume? (0 to 1), muted?, lowPass?: {on, cutoff (20 to 20000 Hz)}, highPass?: {on, cutoff}, echo?: {on, delay (0.01 to 2 s), feedback (0 to 0.9), mix (0 to 1)}, duck?: {group, amount (0 to 1), attack, release (0 to 10 s)} or null}: changes a sound group; renaming one (not Master) renames it where groups name it; play mode uses it from its next start. Returns {groups}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: in_project,
            run: set_command,
        },
        CommandSpec {
            id: "audio.group.setVolume",
            label: "Set Sound Group Volume",
            menu: "",
            shortcut: "",
            params: "{group, volume}: while playing, sets a sound group's volume (0 to 1) as the game's settings do: its sounds follow at once, scripts read it, and the game keeps it for its next plays. Returns {group, volume}",
            prompt: Prompt::None,
            mutates: Mutates::No,
            enabled: |s| crate::play::playing(s),
            run: set_volume_command,
        },
    ]
}

fn groups_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    parse::<crate::play::NoParams>(params)?;
    Ok(json!({ "groups": crate::project_cmds::settings_of(session).sound.groups }))
}

/// Reads the project's sound settings, changes them with `change`, checks and writes them.
fn change(session: &mut Session, change: impl FnOnce(&mut SoundSettings) -> Result<(), CommandError>) -> Result<Value, CommandError> {
    let dir = session.project_dir().ok_or_else(|| CommandError::Said(crate::msg!("open a project first")))?;
    let file = project_file_in(dir).ok_or_else(|| CommandError::Said(crate::msg!("the project file is gone")))?;
    let path = session.allowed(&file, Access::Write)?;
    let mut project = ProjectFile::read(&path)?;
    change(&mut project.settings.sound)?;
    project.settings.sound.check().map_err(CommandError::BadParams)?;
    project.version = PROJECT_VERSION;
    project.write(&path)?;
    Ok(json!({ "groups": project.settings.sound.groups }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddParams {
    name: String,
    #[serde(default)]
    parent: Option<String>,
}

fn add_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: AddParams = parse(params)?;
    change(session, |sound| sound.add(&p.name, p.parent.as_deref().unwrap_or(MASTER)).map_err(CommandError::BadParams))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NameParams {
    name: String,
}

fn remove_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: NameParams = parse(params)?;
    change(session, |sound| {
        sound.group_mut(&p.name)?;
        sound.remove(&p.name).map_err(CommandError::BadParams)
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SetParams {
    name: String,
    #[serde(default)]
    rename: Option<String>,
    #[serde(default)]
    parent: Option<String>,
    #[serde(default)]
    volume: Option<f32>,
    #[serde(default)]
    muted: Option<bool>,
    #[serde(default)]
    low_pass: Option<SoundFilter>,
    #[serde(default)]
    high_pass: Option<SoundFilter>,
    #[serde(default)]
    echo: Option<SoundEcho>,
    /// `null` stops it ducking; left out keeps it as it is.
    #[serde(default, deserialize_with = "some_or_null")]
    duck: Option<Option<SoundDuck>>,
}

/// A field that is there, `null` or not, as `Some`.
fn some_or_null<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Option<SoundDuck>>, D::Error> {
    Option::<SoundDuck>::deserialize(deserializer).map(Some)
}

fn set_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: SetParams = parse(params)?;
    change(session, |sound| {
        let group = sound.group_mut(&p.name)?;
        if let Some(parent) = p.parent {
            group.parent = parent;
        }
        if let Some(volume) = p.volume {
            group.volume = volume;
        }
        if let Some(muted) = p.muted {
            group.muted = muted;
        }
        if let Some(filter) = p.low_pass {
            group.low_pass = filter;
        }
        if let Some(filter) = p.high_pass {
            group.high_pass = filter;
        }
        if let Some(echo) = p.echo {
            group.echo = echo;
        }
        if let Some(duck) = p.duck {
            group.duck = duck;
        }
        match p.rename {
            Some(to) => sound.rename(&p.name, &to).map_err(CommandError::BadParams),
            None => Ok(()),
        }
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VolumeParams {
    group: String,
    volume: f32,
}

fn set_volume_command(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p: VolumeParams = parse(params)?;
    if !(p.volume.is_finite() && (0.0..=1.0).contains(&p.volume)) {
        return Err(CommandError::BadParams("volume must be between 0 and 1".to_owned()));
    }
    let volumes = session.play.as_ref().map(|p| p.host.sound_volumes()).ok_or_else(|| CommandError::Said(crate::msg!("play mode is not running")))?;
    if !volumes.set(&p.group, p.volume) {
        let names: Vec<String> = volumes.all().into_iter().map(|(name, _)| name).collect();
        return Err(CommandError::BadParams(format!("there is no sound group {:?}; they are {}", p.group, names.join(", "))));
    }
    keep_volumes(session);
    Ok(json!({ "group": p.group, "volume": volumes.volume(&p.group) }))
}

#[cfg(test)]
mod tests;

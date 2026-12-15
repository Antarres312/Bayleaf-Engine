//! Save games (`.bsave`): what a game kept of its playing scene in one named slot, so the player
//! can go on from there later. A slot holds the scene file that was playing, when it was saved
//! (UTC), how long the game had played, a label the game gives (`Chapter 2, the harbour`), an
//! optional small picture, the game's and players' values, and the state of each object that
//! carries a [`SavedObject`](crate::components::SavedObject): the components and script
//! properties it keeps, its physics velocities, the copies of prefabs placed while playing and the
//! objects removed. Objects are matched by their ids when the slot is loaded.
//!
//! The engine reads and writes slots (`bayleaf_engine::save_games`); this module only knows the
//! file's shape and checks it, so a slot that was changed by hand or broken cannot do harm.

use std::collections::BTreeMap;

use bayleaf_core::StableId;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::SceneError;
use crate::components::{PropertyValue, SavedObject, SceneComponent, Scripts};

/// File extension of save game slots.
pub const SAVE_EXTENSION: &str = "bsave";
/// `format` of save game slots.
pub const SAVE_FORMAT: &str = "bayleaf.save";
/// Current version of save game slots.
pub const VERSION: u32 = 1;
/// Longest slot name, in bytes.
pub const MAX_SLOT_NAME: usize = 64;
/// Longest label, in bytes.
pub const MAX_LABEL: usize = 256;
/// Largest picture, as the base64 text of a PNG file.
pub const MAX_PICTURE: usize = 256 * 1024;
/// Largest slot file read.
pub const MAX_SAVE_BYTES: u64 = 32 << 20;
/// Most objects, copies and removed objects one slot holds.
pub const MAX_SAVED_OBJECTS: usize = 100_000;
/// Most objects one placed copy of a prefab holds.
pub const MAX_COPY_OBJECTS: usize = 10_000;
/// Most game values and players' values, as the game's state holds them.
const MAX_VALUES: usize = 1024;
/// Most scripts of one object, as the scene holds them.
const MAX_SCRIPTS: usize = crate::components::MAX_SCRIPTS;

/// One slot: the scene, when, a label and picture, the game's values and its objects' state.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveGame {
    /// The scene file that was playing, relative to the project folder; `None` for a scene not
    /// saved to a file.
    #[serde(default)]
    pub scene: Option<String>,
    /// When it was saved, as RFC 3339 in UTC (`2026-12-15T10:30:00Z`).
    pub saved_at: String,
    /// Seconds the game had played.
    #[serde(default)]
    pub play_time: f64,
    /// What the game says of it, for a list of saves; may be empty.
    #[serde(default)]
    pub label: String,
    /// A small picture of the game when it was saved: a PNG file as base64 text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// The game's values.
    #[serde(default)]
    pub game: BTreeMap<String, f64>,
    /// Each player's values, by the player object.
    #[serde(default)]
    pub players: BTreeMap<StableId, BTreeMap<String, f64>>,
    /// The state of each object kept, parents first.
    #[serde(default)]
    pub objects: Vec<ObjectState>,
    /// The copies of prefabs placed while playing that are placed again, in the order placed.
    #[serde(default)]
    pub spawned: Vec<SpawnedCopy>,
    /// Objects of the scene that were removed while playing and stay removed.
    #[serde(default)]
    pub removed: Vec<StableId>,
}

/// What a slot keeps of one object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ObjectState {
    pub id: StableId,
    /// The components kept, by name, as the scene file writes them.
    #[serde(default)]
    pub components: BTreeMap<String, Value>,
    /// The properties kept of the object's scripts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scripts: Vec<ScriptState>,
    /// A physics body's velocity, world units per second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub velocity: Option<[f32; 3]>,
    /// The velocity a Character carries from step to step (jumps, falls, pushes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried: Option<[f32; 3]>,
}

/// The properties kept of one script of an object.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScriptState {
    /// Its place in the object's list of scripts.
    pub index: usize,
    /// Its module, as the object's list names it: a script that is no longer there is left alone.
    pub module: String,
    pub properties: BTreeMap<String, PropertyValue>,
}

/// A copy of a prefab placed while playing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpawnedCopy {
    /// The `.bprefab` file, relative to the project folder.
    pub prefab: String,
    /// The object it was placed under; `None` at the top of the scene.
    #[serde(default)]
    pub parent: Option<StableId>,
    /// The ids its objects had, its top object first, then the others as the prefab lists them.
    pub ids: Vec<StableId>,
}

/// A slot as its file writes it: the format and version first.
#[derive(Serialize)]
struct SaveText<'a> {
    format: &'a str,
    version: u32,
    #[serde(flatten)]
    save: &'a SaveGame,
}

/// Just the format and version, read first so an older or newer slot says so in words.
#[derive(Deserialize)]
struct Header {
    format: Option<String>,
    version: Option<u32>,
}

/// Whether `name` may name a slot: 1 to [`MAX_SLOT_NAME`] bytes of letters, digits, spaces and
/// `-`, `_` or `.`, starting with a letter or digit and not ending in a space or `.`, and not a name
/// Windows keeps for devices. So a slot is always a plain file in the slots folder, on every system.
pub fn valid_slot_name(name: &str) -> bool {
    let fine_chars = name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'));
    let starts = name.chars().next().is_some_and(char::is_alphanumeric);
    let ends = !name.ends_with([' ', '.']);
    let stem = name.split('.').next().unwrap_or(name).trim_end().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit());
    !name.is_empty() && name.len() <= MAX_SLOT_NAME && fine_chars && starts && ends && !device
}

/// Why `name` cannot name a slot, in words; `None` when it can.
pub fn slot_name_problem(name: &str) -> Option<String> {
    (!valid_slot_name(name)).then(|| {
        format!(
            "{name:?} cannot name a save slot: 1 to {MAX_SLOT_NAME} bytes of letters, digits, spaces, - _ and ., starting with a letter or digit, not ending in a space or ."
        )
    })
}

/// Whether `label` may label a slot: at most [`MAX_LABEL`] bytes, without control characters.
pub fn valid_label(label: &str) -> bool {
    label.len() <= MAX_LABEL && !label.chars().any(char::is_control)
}

/// `seconds` since 1970 (UTC) as RFC 3339, as a slot keeps its time.
pub fn time_text(seconds: i64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp(seconds, 0).unwrap_or_default().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// A slot's time as seconds since 1970 (UTC), to order slots by; `None` when it is not a time.
pub fn seconds_of(saved_at: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(saved_at).ok().map(|t| t.timestamp())
}

/// A slot's time as people read it: `2026-12-15 10:30 UTC`; the text itself when it is not a time.
pub fn time_shown(saved_at: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(saved_at)
        .map(|t| t.with_timezone(&chrono::Utc).format("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_else(|_| saved_at.to_owned())
}

/// Whether a path from a slot is a project file of this kind: relative, inside the project
/// (no `..`, no drive or root), with this extension.
pub fn project_file(path: &str, extension: &str) -> bool {
    let p = std::path::Path::new(path);
    path.len() <= 1024
        && !path.contains('\0')
        && !p.is_absolute()
        && !path.starts_with(['/', '\\'])
        && !path.contains(':')
        && p.components().all(|c| matches!(c, std::path::Component::Normal(_)))
        && p.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension))
}

fn check_values(what: &str, values: &BTreeMap<String, f64>) -> Result<(), String> {
    if values.len() > MAX_VALUES {
        return Err(format!("{what} hold more than {MAX_VALUES} values"));
    }
    match values.iter().find(|(name, value)| name.is_empty() || name.len() > 64 || !value.is_finite()) {
        Some((name, _)) => Err(format!("{what}: {name:?} needs a name of 1 to 64 bytes and a finite number")),
        None => Ok(()),
    }
}

fn finite(what: &str, id: StableId, value: Option<[f32; 3]>) -> Result<(), String> {
    match value {
        Some(v) if !v.iter().all(|n| n.is_finite() && n.abs() <= 1e9) => Err(format!("object {id}: its {what} must be three finite numbers")),
        _ => Ok(()),
    }
}

impl SaveGame {
    /// Checks every part, so loading it cannot ask the scene for something hostile: names, paths,
    /// numbers, sizes, and no object twice.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(scene) = &self.scene
            && !project_file(scene, crate::doc::EXTENSION)
        {
            return Err(format!("{scene:?} is not a scene file of the project"));
        }
        if chrono::DateTime::parse_from_rfc3339(&self.saved_at).is_err() {
            return Err(format!("savedAt {:?} is not a time such as 2026-12-15T10:30:00Z", self.saved_at));
        }
        if !(self.play_time.is_finite() && self.play_time >= 0.0) {
            return Err("playTime must be a finite number of seconds, 0 or more".to_owned());
        }
        if !valid_label(&self.label) {
            return Err(format!("the label must be at most {MAX_LABEL} bytes, without control characters"));
        }
        if let Some(picture) = &self.picture
            && (picture.len() > MAX_PICTURE || !picture.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=')))
        {
            return Err(format!("the picture must be a PNG file as base64 text of at most {} KiB", MAX_PICTURE / 1024));
        }
        check_values("the game's values", &self.game)?;
        if self.players.len() > MAX_VALUES {
            return Err(format!("more than {MAX_VALUES} players"));
        }
        for values in self.players.values() {
            check_values("a player's values", values)?;
        }
        if self.objects.len() > MAX_SAVED_OBJECTS || self.spawned.len() > MAX_SAVED_OBJECTS || self.removed.len() > MAX_SAVED_OBJECTS {
            return Err(format!("a save holds at most {MAX_SAVED_OBJECTS} objects, copies and removed objects"));
        }
        let mut seen = std::collections::HashSet::new();
        let registry = crate::registry::ComponentRegistry::builtin();
        for object in &self.objects {
            if !seen.insert(object.id) {
                return Err(format!("object {} is saved twice", object.id));
            }
            for name in object.components.keys() {
                if registry.find(name).is_none() || matches!(name.as_str(), SavedObject::NAME | Scripts::NAME) {
                    return Err(format!("object {}: {name:?} is not a component a save keeps", object.id));
                }
            }
            if object.scripts.len() > MAX_SCRIPTS {
                return Err(format!("object {}: more than {MAX_SCRIPTS} scripts", object.id));
            }
            for script in &object.scripts {
                if script.index >= MAX_SCRIPTS || script.module.is_empty() || script.module.len() > 1024 || script.module.contains('\0') {
                    return Err(format!("object {}: a script needs a place below {MAX_SCRIPTS} and a module path", object.id));
                }
                if script.properties.len() > crate::components::MAX_SAVED_NAMES {
                    return Err(format!("object {}: a script keeps at most {} properties", object.id, crate::components::MAX_SAVED_NAMES));
                }
                for (name, value) in &script.properties {
                    if !crate::components::valid_property_name(name) || !crate::components::fits_some_property(value) {
                        return Err(format!("object {}: {name:?} is not a script property a save keeps", object.id));
                    }
                }
            }
            finite("velocity", object.id, object.velocity)?;
            finite("carried velocity", object.id, object.carried)?;
        }
        let mut placed = std::collections::HashSet::new();
        for copy in &self.spawned {
            if !project_file(&copy.prefab, "bprefab") {
                return Err(format!("{:?} is not a prefab file of the project", copy.prefab));
            }
            if copy.ids.is_empty() || copy.ids.len() > MAX_COPY_OBJECTS {
                return Err(format!("a copy of {} needs 1 to {MAX_COPY_OBJECTS} ids", copy.prefab));
            }
            if let Some(id) = copy.ids.iter().find(|id| !placed.insert(**id)) {
                return Err(format!("object {id} is placed twice"));
            }
        }
        if let Some(id) = self.removed.iter().find(|id| placed.contains(*id)) {
            return Err(format!("object {id} is both placed and removed"));
        }
        Ok(())
    }

    /// The slot as its file holds it: pretty JSON, ending in a new line.
    pub fn to_text(&self) -> String {
        let file = SaveText { format: SAVE_FORMAT, version: VERSION, save: self };
        let mut text = serde_json::to_string_pretty(&file).unwrap_or_default();
        text.push('\n');
        text
    }

    /// Reads a slot's file. One from another program, or of a version this engine does not read,
    /// is refused with what it is, so the player can be told why it does not load.
    pub fn from_text(text: &str) -> Result<Self, SceneError> {
        let header: Header = serde_json::from_str(text).map_err(|e| SceneError::Format(format!("not a save game: {e}")))?;
        if header.format.as_deref() != Some(SAVE_FORMAT) {
            return Err(SceneError::Format(format!("not a save game (format {:?})", header.format.unwrap_or_default())));
        }
        match header.version {
            Some(v) if v > VERSION => {
                return Err(SceneError::Format(format!(
                    "this save is version {v}, from a newer version of the game's engine; this one reads save versions up to {VERSION}"
                )));
            }
            Some(v) if v >= 1 => {}
            other => {
                return Err(SceneError::Format(format!(
                    "save version {} is not one this engine ever wrote; it reads save versions up to {VERSION}",
                    other.map_or_else(|| "(none)".to_owned(), |v| v.to_string())
                )));
            }
        }
        let mut value: Value = serde_json::from_str(text).map_err(|e| SceneError::Format(e.to_string()))?;
        if let Some(fields) = value.as_object_mut() {
            fields.remove("format");
            fields.remove("version");
        }
        let save: SaveGame = serde_json::from_value(value).map_err(|e| SceneError::Format(e.to_string()))?;
        save.validate().map_err(SceneError::Format)?;
        Ok(save)
    }
}

#[cfg(test)]
mod tests;

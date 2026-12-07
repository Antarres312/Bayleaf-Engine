//! Enums (`.benum`): named lists of choices a whole project shares, such as a difficulty's Easy,
//! Normal and Hard. A text property, a data field or a visual script property takes its choices
//! from one (`choicesFrom`, the enum's path in the project): the Inspector then offers its names,
//! and the value kept is the name chosen (a whole number keeps the name's place instead, 0 first).
//! Renaming or removing a name leaves values that named it as they were; they read as a name the
//! enum no longer has, and the Inspector says so.
//!
//! An enum of flags (`flags: true`) lets a value hold any of its names at once, such as a weapon's
//! Fire and Ice: a whole number adds up their bits (the first name 1, the next 2, then 4, …) and a
//! text keeps their names, in the enum's order, joined by [`FLAG_SEPARATOR`].

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::SceneError;
use crate::data::{read_limited, write_replacing};

/// File extension of enums.
pub const EXTENSION: &str = "benum";
/// `format` of enum files.
pub const FORMAT: &str = "bayleaf.enum";
/// Current version of enum files: version 2 added `flags`.
pub const VERSION: u32 = 2;
/// Most names in one enum.
pub const MAX_VALUES: usize = 256;
/// Most names in an enum of flags: one bit each of a whole number, which is 32-bit and signed.
pub const MAX_FLAGS: usize = 31;
/// Between the names a text holds from an enum of flags.
pub const FLAG_SEPARATOR: &str = ", ";
/// Longest name, in characters.
pub const MAX_NAME: usize = 64;
/// Longest path an enum is named by, in bytes.
pub const MAX_PATH: usize = 512;

/// An enum: its names, in the order the Inspector offers them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnumList {
    #[serde(default)]
    pub values: Vec<String>,
    /// A value holds any of the names at once, not one of them.
    #[serde(default)]
    pub flags: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EnumFile {
    format: String,
    version: u32,
    #[serde(default)]
    values: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    flags: bool,
}

impl EnumList {
    /// The enum a new file starts with: two names to rename.
    pub fn starter() -> Self {
        Self { values: vec!["First".to_owned(), "Second".to_owned()], flags: false }
    }

    /// Checks the names: at most [`MAX_VALUES`] ([`MAX_FLAGS`] for flags), each 1 to [`MAX_NAME`]
    /// characters on one line, no spaces around it, no two alike, and for flags no comma.
    pub fn validate(&self) -> Result<(), String> {
        if self.values.len() > MAX_VALUES {
            return Err(format!("an enum has at most {MAX_VALUES} names"));
        }
        if self.flags && self.values.len() > MAX_FLAGS {
            return Err(format!("an enum of flags has at most {MAX_FLAGS} names, one bit of a whole number each"));
        }
        for (i, name) in self.values.iter().enumerate() {
            let fine = !name.is_empty() && name.trim() == name && name.chars().count() <= MAX_NAME && !name.chars().any(char::is_control);
            if !fine {
                return Err(format!("name {name:?} must be 1 to {MAX_NAME} characters on one line, with no spaces around it"));
            }
            if self.values[..i].contains(name) {
                return Err(format!("two names are {name}"));
            }
            if self.flags && name.contains(',') {
                return Err(format!("name {name:?} has a comma, which a text holding several flags puts between them"));
            }
        }
        Ok(())
    }

    pub fn to_text(&self) -> String {
        let file = EnumFile { format: FORMAT.to_owned(), version: VERSION, values: self.values.clone(), flags: self.flags };
        let mut text = serde_json::to_string_pretty(&file).unwrap_or_default();
        text.push('\n');
        text
    }

    pub fn from_text(text: &str) -> Result<Self, SceneError> {
        let file: EnumFile = serde_json::from_str(text).map_err(|e| SceneError::Format(e.to_string()))?;
        if file.format != FORMAT {
            return Err(SceneError::Format(format!("not an enum (format \"{}\")", file.format)));
        }
        if !(1..=VERSION).contains(&file.version) {
            return Err(SceneError::Format(format!("unsupported enum version {}", file.version)));
        }
        let list = Self { values: file.values, flags: file.flags };
        list.validate().map_err(SceneError::Format)?;
        Ok(list)
    }

    pub fn load(path: &Path) -> Result<Self, SceneError> {
        Self::from_text(&read_limited(path)?)
    }

    /// Writes the file through a temporary one, so a failed write keeps the old file.
    pub fn save(&self, path: &Path) -> Result<(), SceneError> {
        self.validate().map_err(SceneError::Format)?;
        write_replacing(path, &self.to_text())
    }
}

/// The whole number a flag at `place` (0 first) adds to a value: its own bit; none past [`MAX_FLAGS`].
pub fn flag_bit(place: usize) -> Option<i64> {
    (place < MAX_FLAGS).then(|| 1i64 << place)
}

/// The names of `names` a text holding flags has, by their places: the text split at commas, each
/// part trimmed. A part that is none of the names is left out.
pub fn flags_in_text(names: &[String], text: &str) -> Vec<usize> {
    let held: Vec<&str> = text.split(',').map(str::trim).collect();
    names.iter().enumerate().filter(|(_, name)| held.contains(&name.as_str())).map(|(place, _)| place).collect()
}

/// The parts of a text holding flags that are none of `names`, as they were written.
pub fn unknown_flags<'a>(names: &[String], text: &'a str) -> Vec<&'a str> {
    text.split(',').map(str::trim).filter(|part| !part.is_empty() && !names.iter().any(|n| n == part)).collect()
}

/// The text holding the names of `names` at `places`, in the enum's order.
pub fn flags_text(names: &[String], places: &[usize]) -> String {
    names.iter().enumerate().filter(|(place, _)| places.contains(place)).map(|(_, name)| name.as_str()).collect::<Vec<_>>().join(FLAG_SEPARATOR)
}

/// Checks a path an enum is named by (`choicesFrom`): a `.benum` file of at most [`MAX_PATH`] bytes.
pub fn check_path(path: &str) -> Result<(), String> {
    if path.len() <= MAX_PATH && path.to_ascii_lowercase().ends_with(&format!(".{EXTENSION}")) {
        Ok(())
    } else {
        Err(format!("choices come from a .{EXTENSION} file (a path of at most {MAX_PATH} characters), not {path:?}"))
    }
}

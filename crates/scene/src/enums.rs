//! Enums (`.benum`): named lists of choices a whole project shares, such as a difficulty's Easy,
//! Normal and Hard. A text property, a data field or a visual script property takes its choices
//! from one (`choicesFrom`, the enum's path in the project): the Inspector then offers its names,
//! and the value kept is the name chosen (a whole number keeps the name's place instead, 0 first).
//! Renaming or removing a name leaves values that named it as they were; they read as a name the
//! enum no longer has, and the Inspector says so.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::SceneError;
use crate::data::{read_limited, write_replacing};

/// File extension of enums.
pub const EXTENSION: &str = "benum";
/// `format` of enum files.
pub const FORMAT: &str = "bayleaf.enum";
/// Current version of enum files.
pub const VERSION: u32 = 1;
/// Most names in one enum.
pub const MAX_VALUES: usize = 256;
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
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EnumFile {
    format: String,
    version: u32,
    #[serde(default)]
    values: Vec<String>,
}

impl EnumList {
    /// The enum a new file starts with: two names to rename.
    pub fn starter() -> Self {
        Self { values: vec!["First".to_owned(), "Second".to_owned()] }
    }

    /// Checks the names: at most [`MAX_VALUES`], each 1 to [`MAX_NAME`] characters on one line,
    /// no spaces around it, and no two alike.
    pub fn validate(&self) -> Result<(), String> {
        if self.values.len() > MAX_VALUES {
            return Err(format!("an enum has at most {MAX_VALUES} names"));
        }
        for (i, name) in self.values.iter().enumerate() {
            let fine = !name.is_empty() && name.trim() == name && name.chars().count() <= MAX_NAME && !name.chars().any(char::is_control);
            if !fine {
                return Err(format!("name {name:?} must be 1 to {MAX_NAME} characters on one line, with no spaces around it"));
            }
            if self.values[..i].contains(name) {
                return Err(format!("two names are {name}"));
            }
        }
        Ok(())
    }

    pub fn to_text(&self) -> String {
        let file = EnumFile { format: FORMAT.to_owned(), version: VERSION, values: self.values.clone() };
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
        let list = Self { values: file.values };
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

/// Checks a path an enum is named by (`choicesFrom`): a `.benum` file of at most [`MAX_PATH`] bytes.
pub fn check_path(path: &str) -> Result<(), String> {
    if path.len() <= MAX_PATH && path.to_ascii_lowercase().ends_with(&format!(".{EXTENSION}")) {
        Ok(())
    } else {
        Err(format!("choices come from a .{EXTENSION} file (a path of at most {MAX_PATH} characters), not {path:?}"))
    }
}

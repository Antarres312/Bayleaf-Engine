//! Importers a plugin adds for kinds of files the engine does not read itself (`docs/plugins.md`).
//!
//! The manifest describes each (`importers`: [`ImporterDesc`]): the file extensions it takes and
//! its import settings, described by their fields as a component's are, so the editor and
//! `asset.importSettings.*` show, check and keep them without the plugin's code. The plugin's code
//! gives the import itself ([`crate::Plugin::importer`]): it reads the file brought in
//! ([`Import::source`], always readable to it) and writes what it makes of it as project files with
//! [`crate::Ctx::write_file`], which needs the project's files granted for writing.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::manifest::{ComponentDesc, FieldDesc};

/// Most importers and extensions a manifest may list.
const MAX_IMPORTERS: usize = 16;
const MAX_EXTENSIONS: usize = 16;

/// One importer a plugin adds, described as data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImporterDesc {
    /// Its name within the plugin: its id is the plugin's id, a dot, and this.
    pub name: String,
    /// Its name in the editor (`Spin List`).
    pub label: String,
    /// The extensions of the files it imports, in lower case without the dot.
    pub extensions: Vec<String>,
    #[serde(default)]
    pub description: String,
    /// Its import settings, as a component's fields.
    #[serde(default)]
    pub settings: Vec<FieldDesc>,
}

impl ImporterDesc {
    /// Its settings as a component of its fields, for checking and filling in values.
    pub fn fields(&self) -> ComponentDesc {
        ComponentDesc {
            name: self.name.clone(),
            label: self.label.clone(),
            menu: String::new(),
            description: self.description.clone(),
            fields: self.settings.clone(),
        }
    }

    /// Its settings with each at its default.
    pub fn default_settings(&self) -> Value {
        self.fields().default_value()
    }

    /// `value` as its settings hold it: each field checked, the missing at their defaults.
    pub fn check_settings(&self, value: &Value) -> Result<Value, String> {
        if value.is_null() {
            return Ok(self.default_settings());
        }
        self.fields().check(value)
    }

    /// Whether it imports files with the extension `extension` (any case).
    pub fn takes(&self, extension: &str) -> bool {
        self.extensions.iter().any(|e| e.eq_ignore_ascii_case(extension))
    }
}

/// Checks the importers a manifest describes, all together.
pub(crate) fn check_all(importers: &[ImporterDesc]) -> Result<(), String> {
    if importers.len() > MAX_IMPORTERS {
        return Err(format!("a plugin adds at most {MAX_IMPORTERS} importers"));
    }
    for (i, importer) in importers.iter().enumerate() {
        if !bayleaf_scene::registry::is_id_part(&importer.name) {
            return Err(format!("importer name {:?} needs a lowercase letter, then letters and digits", importer.name));
        }
        if importers[..i].iter().any(|o| o.name == importer.name) {
            return Err(format!("importer {:?} is listed twice", importer.name));
        }
        if importer.label.trim().is_empty() || importer.label.len() > 200 || importer.label.chars().any(char::is_control) {
            return Err(format!("importer {} needs a label of 1 to 200 characters", importer.name));
        }
        if importer.extensions.is_empty() || importer.extensions.len() > MAX_EXTENSIONS {
            return Err(format!("importer {} names 1 to {MAX_EXTENSIONS} extensions", importer.name));
        }
        for extension in &importer.extensions {
            let ok = !extension.is_empty() && extension.len() <= 16 && extension.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
            if !ok {
                return Err(format!("importer {}: an extension is lower-case letters and digits without the dot, not {extension:?}", importer.name));
            }
            if importers[..i].iter().any(|o| o.takes(extension)) {
                return Err(format!("two of the plugin's importers take .{extension} files"));
            }
        }
        crate::manifest::check_fields(&importer.fields())?;
    }
    Ok(())
}

/// A file being imported, as the plugin's import is given it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Import {
    /// The file, from the project folder with `/` between folders; [`crate::Ctx::read_file`] reads it
    /// whatever the plugin was granted.
    pub source: String,
    /// The folder it is in, from the project folder (empty for the project folder): where what it
    /// makes usually goes.
    pub folder: String,
    /// Its import settings, checked against the importer's fields and filled in.
    pub settings: Value,
}

impl Import {
    /// The path from the project folder of a file named `name` beside the file imported.
    pub fn beside(&self, name: &str) -> String {
        if self.folder.is_empty() { name.to_owned() } else { format!("{}/{name}", self.folder) }
    }

    /// The imported file's name without its folder and extension.
    pub fn stem(&self) -> &str {
        let name = self.source.rsplit('/').next().unwrap_or_default();
        name.rsplit_once('.').map_or(name, |(stem, _)| stem)
    }
}

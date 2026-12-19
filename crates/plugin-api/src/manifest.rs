//! A plugin's manifest, `plugin.json` beside its crate (`docs/plugins.md`): its id, name and version,
//! the API versions it works with, the modules it needs, the way it suggests running in the editor,
//! what it asks to reach when isolated, and its components described by their fields, so the
//! editor shows, checks, undoes and saves them without the plugin's code.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// What a manifest's `format` says.
pub const FORMAT: &str = "bayleaf.plugin";
/// The manifest's own format version: 2 added `nodes`, `importers` and `writeProjectFiles`, 3 a
/// tool's `surface`, 4 a node kind's `upgrades` and the network's `hosts`, 5 `claims`.
pub const MANIFEST_VERSION: u32 = 5;
/// Most command prefixes a plugin may claim.
const MAX_CLAIMED_PREFIXES: usize = 8;
/// Most components, fields of a component and choices of a field a manifest may list.
const MAX_COMPONENTS: usize = 64;
const MAX_FIELDS: usize = 64;
const MAX_CHOICES: usize = 256;
/// Longest name, label or line of text in a manifest.
const MAX_TEXT: usize = 200;
/// Longest text a component's text field may hold.
pub const MAX_FIELD_TEXT: usize = 4096;

/// A plugin's `plugin.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub format: String,
    /// The manifest's format version ([`MANIFEST_VERSION`]).
    pub manifest: u32,
    /// The author's prefix, a dot, and the plugin's name: `example.spinner`.
    pub id: String,
    /// Its name in the editor.
    pub name: String,
    /// Its own version (Semantic Versioning).
    pub version: String,
    #[serde(default)]
    pub description: String,
    /// Who wrote it.
    #[serde(default)]
    pub author: String,
    /// The `bayleaf-plugin-api` versions it works with: `"0.1"` takes every 0.1.x, `"1"` every 1.x.
    pub api: Vec<String>,
    /// The engine's modules it needs on, by id.
    #[serde(default)]
    pub needs: Vec<String>,
    /// How it suggests running in the editor.
    #[serde(default)]
    pub editor: Suggested,
    /// What it asks to reach when it runs isolated, beyond its own components.
    #[serde(default)]
    pub reach: Reach,
    /// Its components.
    #[serde(default)]
    pub components: Vec<ComponentDesc>,
    /// Its graph node kinds (`crate::nodes`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<crate::nodes::NodeDesc>,
    /// Its importers for kinds of files (`crate::importers`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub importers: Vec<crate::importers::ImporterDesc>,
    /// Its editor parts: Inspector cards, panels and Scene view tools ([`crate::ui`]).
    #[serde(default, skip_serializing_if = "crate::ui::EditorParts::is_empty")]
    pub ui: crate::ui::EditorParts,
    /// Keys and command ids outside its id, which only a plugin the engine ships as one of its
    /// modules may have (manifest version 5).
    #[serde(default, skip_serializing_if = "Claims::is_empty")]
    pub claims: Claims,
}

/// What a plugin the engine ships as one of its own modules keeps of the names it had as a module:
/// its components' keys without the plugin's id (`terrain`), the prefixes of its commands' ids
/// (`terrain.sculpt`), and the module whose entry in a project's `modules` turns it on. The engine
/// allows them only for the plugins it names, built in; a plugin added to a project from its folder
/// (isolated or built in) never may.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Claims {
    /// The engine's module it is, by id: on in a project's `modules`, the plugin runs.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub module: String,
    /// Its components, by name, whose key in scene files is the name alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<String>,
    /// The prefixes its commands' ids may start with. A command named `prefix.name` in its code has
    /// that id; one with a plain name has the first prefix, a dot and its name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<String>,
}

impl Claims {
    /// Whether it claims nothing.
    pub fn is_empty(&self) -> bool {
        self.module.is_empty() && self.components.is_empty() && self.commands.is_empty()
    }

    /// Whether everything it claims, `allowed` allows.
    pub fn within(&self, allowed: &Claims) -> bool {
        (self.module.is_empty() || self.module == allowed.module)
            && self.components.iter().all(|c| allowed.components.contains(c))
            && self.commands.iter().all(|c| allowed.commands.contains(c))
    }
}

/// How a plugin suggests running in the editor (`"editor"` in its manifest).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Suggested {
    /// Isolated, as WebAssembly: no rebuild of the editor, reloaded as it changes.
    #[default]
    Wasm,
    /// Built into the editor, for systems that touch many objects every frame.
    Builtin,
}

/// What an isolated plugin asks to reach beyond its own components; the person grants each when
/// turning the plugin on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Reach {
    /// Reading the project's files.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub project_files: bool,
    /// Writing the project's files (an importer's output, a command's).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub write_project_files: bool,
    /// The network: HTTP requests through the engine ([`crate::net`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub network: bool,
    /// With the network, the hosts requests may go to (`api.example.com`, `api.example.com:8443`,
    /// `*.example.com`): in a manifest those the plugin asks for (none: the person lists them), in
    /// a grant those the project lists for it (manifest version 4).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    /// Other modules' components, by key, to read and change.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<String>,
}

impl Reach {
    /// Whether this asks for nothing.
    pub fn is_empty(&self) -> bool {
        !self.project_files && !self.write_project_files && !self.network && self.hosts.is_empty() && self.components.is_empty()
    }

    /// Whether everything `self` holds, `asked` asks for: hosts only with the network, and only
    /// those it names when it names any.
    pub fn within(&self, asked: &Reach) -> bool {
        (!self.project_files || asked.project_files)
            && (!self.write_project_files || asked.write_project_files)
            && (!self.network || asked.network)
            && (self.hosts.is_empty() || asked.network)
            && (asked.hosts.is_empty() || self.hosts.iter().all(|h| asked.hosts.iter().any(|a| a.eq_ignore_ascii_case(h))))
            && self.components.iter().all(|c| asked.components.contains(c))
    }
}

/// One component a plugin adds, described by its fields.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ComponentDesc {
    /// Its name within the plugin: the key in scene files is the plugin's id, a dot, and this.
    pub name: String,
    /// Its name in the editor.
    pub label: String,
    /// Where Add Component lists it (`Motion/Spin`); its label at the top when empty.
    #[serde(default)]
    pub menu: String,
    #[serde(default)]
    pub description: String,
    pub fields: Vec<FieldDesc>,
}

/// One field of a component.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FieldDesc {
    /// Its key in the component's value (camelCase).
    pub name: String,
    #[serde(rename = "type")]
    pub kind: FieldType,
    /// The value a new component starts with; the type's own when not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    /// The lowest and highest value of a number or a whole number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// The choices of a choice field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    /// Said on hover and to screen readers.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hint: String,
}

/// The type of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FieldType {
    Number,
    Whole,
    Bool,
    Text,
    /// One of the field's choices, as text.
    Choice,
    /// Three numbers.
    Vector,
    /// Red, green, blue and alpha, each 0 to 1.
    Color,
    /// An object of the scene, by its id (empty for none).
    Object,
    /// A file of the project, by its path from the project folder (empty for none).
    File,
}

impl FieldDesc {
    /// The value a new component starts with.
    pub fn default_value(&self) -> Value {
        if let Some(value) = &self.default {
            return self.check(value).unwrap_or_else(|_| value.clone());
        }
        match self.kind {
            FieldType::Number => Value::from(self.min.unwrap_or(0.0).max(0.0).min(self.max.unwrap_or(f64::MAX))),
            FieldType::Whole => Value::from(self.min.unwrap_or(0.0).max(0.0).min(self.max.unwrap_or(f64::MAX)) as i64),
            FieldType::Bool => Value::Bool(false),
            FieldType::Text | FieldType::Object | FieldType::File => Value::String(String::new()),
            FieldType::Choice => Value::String(self.choices.first().cloned().unwrap_or_default()),
            FieldType::Vector => serde_json::json!([0.0, 0.0, 0.0]),
            FieldType::Color => serde_json::json!([1.0, 1.0, 1.0, 1.0]),
        }
    }

    /// `value` as this field holds it: numbers kept within the field's range, the rest checked.
    pub fn check(&self, value: &Value) -> Result<Value, String> {
        let name = &self.name;
        let number = |v: &Value| v.as_f64().filter(|n| n.is_finite()).ok_or_else(|| format!("{name} takes a finite number, not {v}"));
        let clamp = |n: f64| n.max(self.min.unwrap_or(f64::MIN)).min(self.max.unwrap_or(f64::MAX));
        Ok(match self.kind {
            FieldType::Number => Value::from(clamp(number(value)?)),
            FieldType::Whole => {
                let n = number(value)?;
                if n.fract() != 0.0 {
                    return Err(format!("{name} takes a whole number, not {value}"));
                }
                Value::from(clamp(n).clamp(i64::MIN as f64, i64::MAX as f64) as i64)
            }
            FieldType::Bool => Value::Bool(value.as_bool().ok_or_else(|| format!("{name} takes true or false, not {value}"))?),
            FieldType::Text | FieldType::File | FieldType::Object => {
                let text = value.as_str().ok_or_else(|| format!("{name} takes text, not {value}"))?;
                if text.len() > MAX_FIELD_TEXT || text.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
                    return Err(format!("{name} takes at most {MAX_FIELD_TEXT} bytes of text without control characters"));
                }
                if self.kind == FieldType::Object && !text.is_empty() && bayleaf_core::StableId::parse_hex(text).is_err() {
                    return Err(format!("{name} takes an object's id, not {text:?}"));
                }
                if self.kind == FieldType::File && (text.starts_with('/') || text.contains('\\') || text.contains(':') || text.split('/').any(|p| p == "..")) {
                    return Err(format!("{name} takes a path inside the project with / between folders, not {text:?}"));
                }
                Value::String(text.to_owned())
            }
            FieldType::Choice => {
                let text = value.as_str().filter(|t| self.choices.iter().any(|c| c == t));
                Value::String(text.ok_or_else(|| format!("{name} takes one of {}, not {value}", self.choices.join(", ")))?.to_owned())
            }
            FieldType::Vector | FieldType::Color => {
                let count = if self.kind == FieldType::Vector { 3 } else { 4 };
                let items = value.as_array().filter(|items| items.len() == count).ok_or_else(|| format!("{name} takes {count} numbers, not {value}"))?;
                let numbers: Result<Vec<f64>, String> = items.iter().map(number).collect();
                let numbers = numbers?;
                if self.kind == FieldType::Color {
                    Value::from(numbers.into_iter().map(|n| n.clamp(0.0, 1.0)).collect::<Vec<_>>())
                } else {
                    Value::from(numbers.into_iter().map(clamp).collect::<Vec<_>>())
                }
            }
        })
    }
}

impl ComponentDesc {
    /// The value a new component starts with: each field's default.
    pub fn default_value(&self) -> Value {
        Value::Object(self.fields.iter().map(|f| (f.name.clone(), f.default_value())).collect())
    }

    /// `value` as the component holds it: a map of its fields, each checked, the missing ones at
    /// their defaults. Refuses fields it does not have.
    pub fn check(&self, value: &Value) -> Result<Value, String> {
        let given = value.as_object().ok_or_else(|| format!("{} takes a map of its fields, not {value}", self.label))?;
        if let Some(unknown) = given.keys().find(|k| !self.fields.iter().any(|f| f.name == **k)) {
            let names: Vec<&str> = self.fields.iter().map(|f| f.name.as_str()).collect();
            return Err(format!("{} has no field {unknown:?}; its fields are {}", self.label, names.join(", ")));
        }
        let mut out = Map::new();
        for field in &self.fields {
            let value = match given.get(&field.name) {
                Some(value) => field.check(value)?,
                None => field.default_value(),
            };
            out.insert(field.name.clone(), value);
        }
        Ok(Value::Object(out))
    }
}

/// Whether `api` (a manifest's entry: `"0.1"`, `"1"`, or a full version) takes the API version
/// `version`: the same major version from 1 on, the same major and minor before (Semantic
/// Versioning: 0.x versions may break at each minor version), and a patch no newer than the
/// engine's when it names one.
pub fn takes(api: &str, version: &str) -> bool {
    let parse = |text: &str| -> Option<Vec<u64>> { text.trim().split('.').map(|p| p.parse().ok()).collect() };
    let (Some(wanted), Some(have)) = (parse(api), parse(version)) else { return false };
    if wanted.is_empty() || wanted.len() > 3 || have.len() != 3 {
        return false;
    }
    let same = if wanted[0] == 0 { 2 } else { 1 };
    if wanted.len() < same || wanted[..same] != have[..same] {
        return false;
    }
    // A full version is the oldest it works with.
    wanted.len() < 3 || wanted[2] <= have[2]
}

impl Manifest {
    /// Reads a manifest from its text, checked ([`Manifest::check`]).
    pub fn parse(text: &str) -> Result<Self, String> {
        let manifest: Manifest = serde_json::from_str(text).map_err(|e| format!("plugin.json does not read: {e}"))?;
        manifest.check()?;
        Ok(manifest)
    }

    /// Checks what the manifest says, apart from what only the engine knows (its modules).
    pub fn check(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!("plugin.json's format is {:?}, not {FORMAT:?}", self.format));
        }
        if self.manifest == 0 || self.manifest > MANIFEST_VERSION {
            return Err(format!("plugin.json is manifest version {}; this engine reads up to {MANIFEST_VERSION}", self.manifest));
        }
        check_id(&self.id)?;
        let text = |what: &str, value: &str, empty: bool| {
            if (!empty && value.trim().is_empty()) || value.len() > MAX_TEXT * 4 || value.chars().any(char::is_control) {
                Err(format!("the plugin's {what} needs 1 to {} characters without control characters", MAX_TEXT * 4))
            } else {
                Ok(())
            }
        };
        text("name", &self.name, false)?;
        text("description", &self.description, true)?;
        text("author", &self.author, true)?;
        if self.version.split('.').count() != 3 || self.version.split('.').any(|p| p.parse::<u64>().is_err()) {
            return Err(format!("the plugin's version {:?} is not MAJOR.MINOR.PATCH", self.version));
        }
        if self.api.is_empty() {
            return Err("the plugin names no bayleaf-plugin-api version it works with (\"api\": [\"0.1\"])".to_owned());
        }
        if self.components.len() > MAX_COMPONENTS {
            return Err(format!("a plugin adds at most {MAX_COMPONENTS} components"));
        }
        for (i, component) in self.components.iter().enumerate() {
            if !bayleaf_scene::registry::is_id_part(&component.name) {
                return Err(format!("component name {:?} needs a lowercase letter, then letters and digits", component.name));
            }
            if self.components[..i].iter().any(|c| c.name == component.name) {
                return Err(format!("component {:?} is listed twice", component.name));
            }
            let key = format!("{}.{}", self.id, component.name);
            if !bayleaf_scene::registry::is_plugin_key(&key) {
                return Err(format!("the key {key:?} is too long"));
            }
            text("component label", &component.label, false)?;
            text("component description", &component.description, true)?;
            if !component.menu.is_empty() {
                bayleaf_core::menu_path(&component.menu)?;
            }
            check_fields(component)?;
        }
        crate::nodes::check_all(&self.nodes)?;
        crate::importers::check_all(&self.importers)?;
        self.ui.check(&self.components)?;
        for key in &self.reach.components {
            if key.is_empty() || key.contains('.') && !bayleaf_scene::registry::is_plugin_key(key) {
                return Err(format!("{key:?} is not a component's key"));
            }
        }
        if !self.reach.hosts.is_empty() && !self.reach.network {
            return Err("the plugin lists hosts in reach without asking for the network (\"network\": true)".to_owned());
        }
        crate::net::check_hosts(&self.reach.hosts)?;
        self.check_claims()
    }

    fn check_claims(&self) -> Result<(), String> {
        let claims = &self.claims;
        if !claims.module.is_empty() && !bayleaf_scene::registry::is_id_part(&claims.module) {
            return Err(format!("the module {:?} it claims is not a module's id", claims.module));
        }
        for (i, name) in claims.components.iter().enumerate() {
            if !self.components.iter().any(|c| c.name == *name) || claims.components[..i].contains(name) {
                return Err(format!("it claims the key {name:?}, which is not one of its components' names (or is listed twice)"));
            }
        }
        if claims.commands.len() > MAX_CLAIMED_PREFIXES {
            return Err(format!("a plugin claims at most {MAX_CLAIMED_PREFIXES} command prefixes"));
        }
        for (i, prefix) in claims.commands.iter().enumerate() {
            if !bayleaf_scene::registry::is_id_part(prefix) || prefix.len() > 64 || claims.commands[..i].contains(prefix) {
                return Err(format!("the command prefix {prefix:?} it claims needs a lowercase letter, then letters and digits (once each)"));
            }
        }
        Ok(())
    }

    /// The key in scene files of this plugin's component `name`: the plugin's id, a dot and the
    /// name, or the name alone when the plugin claims it ([`Claims`]).
    pub fn key(&self, name: &str) -> String {
        if self.claims.components.iter().any(|c| c == name) { name.to_owned() } else { format!("{}.{name}", self.id) }
    }

    /// The component with the key `key`, if this plugin adds it.
    pub fn component(&self, key: &str) -> Option<&ComponentDesc> {
        if self.claims.components.iter().any(|c| c == key) {
            return self.components.iter().find(|c| c.name == key);
        }
        let name = key.strip_prefix(&self.id)?.strip_prefix('.')?;
        self.components.iter().find(|c| c.name == name && !self.claims.components.contains(&c.name))
    }

    /// The id of this plugin's command `name` (as its code names it): the plugin's id, a dot and
    /// the name; with claimed prefixes ([`Claims`]), a name `prefix.name` as it is and a plain name
    /// after the first prefix.
    pub fn command_id(&self, name: &str) -> String {
        match self.claims.commands.first() {
            _ if name.contains('.') => name.to_owned(),
            Some(prefix) => format!("{prefix}.{name}"),
            None => format!("{}.{name}", self.id),
        }
    }

    /// Whether `name` is a name this plugin's code may give a command: a lowercase letter, then
    /// letters and digits, or one of its claimed prefixes, a dot and such a name.
    pub fn takes_command_name(&self, name: &str) -> bool {
        match name.split_once('.') {
            None => bayleaf_scene::registry::is_id_part(name),
            Some((prefix, rest)) => self.claims.commands.iter().any(|p| p == prefix) && bayleaf_scene::registry::is_id_part(rest),
        }
    }

    /// Whether the command id `id` is one this plugin's commands would have (its id's or a claimed
    /// prefix's), whether or not it has that command.
    pub fn owns_command_id(&self, id: &str) -> bool {
        id.strip_prefix(&self.id).is_some_and(|rest| rest.starts_with('.'))
            || id.split_once('.').is_some_and(|(prefix, _)| self.claims.commands.iter().any(|p| p == prefix))
    }

    /// Its node kind `kind` (the plugin's id, a dot and its name).
    pub fn node(&self, kind: &str) -> Option<&crate::nodes::NodeDesc> {
        let name = kind.strip_prefix(&self.id)?.strip_prefix('.')?;
        self.nodes.iter().find(|n| n.name == name)
    }

    /// Its importer for files with the extension `extension`.
    pub fn importer_for(&self, extension: &str) -> Option<&crate::importers::ImporterDesc> {
        self.importers.iter().find(|i| i.takes(extension))
    }

    /// Whether this plugin works with the API version `version`.
    pub fn takes_api(&self, version: &str) -> bool {
        self.api.iter().any(|api| takes(api, version))
    }
}

/// Checks a plugin's id: its author's prefix and its name, each a lowercase letter followed by
/// letters and digits, separated by a dot (`example.spinner`).
pub fn check_id(id: &str) -> Result<(), String> {
    let parts: Vec<&str> = id.split('.').collect();
    if parts.len() == 2 && parts.iter().all(|p| bayleaf_scene::registry::is_id_part(p)) && id.len() <= 64 {
        Ok(())
    } else {
        Err(format!("plugin id {id:?} needs its author's prefix and its name, each a lowercase letter then letters and digits: author.plugin"))
    }
}

pub(crate) fn check_fields(component: &ComponentDesc) -> Result<(), String> {
    if component.fields.len() > MAX_FIELDS {
        return Err(format!("a component has at most {MAX_FIELDS} fields"));
    }
    for (i, field) in component.fields.iter().enumerate() {
        let at = format!("{}.{}", component.name, field.name);
        if !bayleaf_scene::registry::is_id_part(&field.name) || field.name.len() > 64 {
            return Err(format!("field name {:?} needs a lowercase letter, then letters and digits", field.name));
        }
        if component.fields[..i].iter().any(|f| f.name == field.name) {
            return Err(format!("field {at} is listed twice"));
        }
        if field.min.is_some_and(|m| !m.is_finite())
            || field.max.is_some_and(|m| !m.is_finite())
            || matches!((field.min, field.max), (Some(a), Some(b)) if a > b)
        {
            return Err(format!("field {at} has a range that is not two finite numbers, the lower first"));
        }
        if (field.kind == FieldType::Choice) != !field.choices.is_empty() || field.choices.len() > MAX_CHOICES {
            return Err(format!("field {at}: a choice field lists 1 to {MAX_CHOICES} choices, and only it does"));
        }
        if field.choices.iter().any(|c| c.is_empty() || c.len() > MAX_TEXT || c.chars().any(char::is_control)) {
            return Err(format!("field {at} has a choice that is empty, too long or holds control characters"));
        }
        if field.hint.len() > MAX_TEXT * 4 {
            return Err(format!("field {at}'s hint is too long"));
        }
        if let Some(default) = &field.default {
            let checked = field.check(default).map_err(|e| format!("field {at}'s default: {e}"))?;
            if matches!(field.kind, FieldType::Number | FieldType::Whole) && checked.as_f64() != default.as_f64() {
                return Err(format!("field {at}'s default is outside its range"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Manifest, takes};

    fn manifest() -> serde_json::Value {
        json!({
            "format": "bayleaf.plugin", "manifest": 1, "id": "test.thing", "name": "Thing", "version": "1.2.3", "api": ["0.1"],
            "components": [{"name": "spin", "label": "Spin", "fields": [
                {"name": "speed", "type": "number", "default": 90, "min": -720, "max": 720},
                {"name": "axis", "type": "choice", "choices": ["x", "y", "z"], "default": "y"},
                {"name": "on", "type": "bool"},
                {"name": "count", "type": "whole", "min": 0, "max": 10}
            ]}]
        })
    }

    #[test]
    fn api_versions_follow_semantic_versioning() {
        assert!(takes("0.1", "0.1.0") && takes("0.1", "0.1.7"));
        assert!(!takes("0.1", "0.2.0"), "before 1.0 a minor version may break");
        assert!(takes("1", "1.4.0") && !takes("1", "2.0.0"));
        assert!(takes("0.1.2", "0.1.5") && !takes("0.1.5", "0.1.2"), "a full version is the oldest it works with");
        for odd in ["", "x", "0", "1.2.3.4", "-1"] {
            assert!(!takes(odd, "0.1.0"), "{odd:?}");
        }
    }

    #[test]
    fn components_are_checked_and_filled_from_their_fields() {
        let m = Manifest::parse(&manifest().to_string()).unwrap();
        let spin = m.component("test.thing.spin").unwrap();
        assert_eq!(spin.default_value(), json!({"speed": 90.0, "axis": "y", "on": false, "count": 0}));
        assert_eq!(spin.check(&json!({"speed": 5000})).unwrap()["speed"], json!(720.0), "numbers are kept within their range");
        assert_eq!(spin.check(&json!({})).unwrap()["axis"], json!("y"), "a missing field takes its default");
        for bad in [json!({"axis": "w"}), json!({"speed": "fast"}), json!({"other": 1}), json!({"count": 1.5}), json!([1]), json!({"speed": null})] {
            assert!(spin.check(&bad).is_err(), "{bad}");
        }
        assert!(m.component("test.other.spin").is_none() && m.component("test.thing.nothing").is_none());
    }

    #[test]
    fn a_manifest_with_a_bad_id_name_or_field_is_refused_with_the_reason() {
        let with = |path: &[&str], value: serde_json::Value| {
            let mut m = manifest();
            let mut at = &mut m;
            for p in &path[..path.len() - 1] {
                at = match p.parse::<usize>() {
                    Ok(i) => &mut at[i],
                    Err(_) => &mut at[*p],
                };
            }
            at[path[path.len() - 1]] = value;
            Manifest::parse(&m.to_string())
        };
        assert!(with(&["id"], json!("thing")).is_err_and(|e| e.contains("author")), "an id without its author's prefix");
        assert!(with(&["id"], json!("Test.thing")).is_err());
        assert!(with(&["version"], json!("1.0")).is_err());
        assert!(with(&["api"], json!([])).is_err());
        assert!(with(&["format"], json!("other")).is_err());
        assert!(with(&["components", "0", "name"], json!("a.b")).is_err());
        assert!(with(&["components", "0", "fields", "0", "min"], json!(1000)).is_err(), "a range the wrong way round");
        assert!(with(&["components", "0", "fields", "1", "choices"], json!([])).is_err());
        assert!(with(&["components", "0", "fields", "1", "default"], json!("w")).is_err());
        assert!(with(&["unknown"], json!(1)).is_err(), "unknown keys are refused");
    }

    #[test]
    fn claimed_keys_and_prefixes_name_the_plugins_parts_and_only_those() {
        let mut m = manifest();
        m["claims"] = json!({"module": "terrain", "components": ["spin"], "commands": ["terrain", "scatter"]});
        let m = Manifest::parse(&m.to_string()).unwrap();
        assert_eq!(m.key("spin"), "spin");
        assert!(m.component("spin").is_some() && m.component("test.thing.spin").is_none(), "a claimed key has one spelling");
        assert_eq!(m.command_id("sculpt"), "terrain.sculpt", "a plain name goes after the first prefix");
        assert_eq!(m.command_id("scatter.paint"), "scatter.paint");
        assert!(m.takes_command_name("scatter.paint") && !m.takes_command_name("other.paint") && !m.takes_command_name("a.b.c"));
        assert!(m.owns_command_id("scatter.paint") && m.owns_command_id("test.thing.x") && !m.owns_command_id("scene.open"));
        let plain = Manifest::parse(&manifest().to_string()).unwrap();
        assert_eq!((plain.key("spin"), plain.command_id("go")), ("test.thing.spin".to_owned(), "test.thing.go".to_owned()));
        assert!(!plain.takes_command_name("terrain.sculpt"), "without claims a command's name has no dot");
        for bad in
            [json!({"components": ["other"]}), json!({"commands": ["Terrain"]}), json!({"module": "a.b"}), json!({"commands": ["x", "x"]}), json!({"what": 1})]
        {
            let mut m = manifest();
            m["claims"] = bad.clone();
            assert!(Manifest::parse(&m.to_string()).is_err(), "{bad}");
        }
    }
}

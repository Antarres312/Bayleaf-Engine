//! A plugin's manifest, `plugin.json` beside its crate (`docs/plugins.md`): its id, name and version,
//! the API versions it works with, the modules it needs, the way it suggests running in the editor,
//! what it asks to reach when isolated, and its components described by their fields, so the
//! editor shows, checks, undoes and saves them without the plugin's code.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// What a manifest's `format` says.
pub const FORMAT: &str = "bayleaf.plugin";
/// The manifest's own format version: 2 added `nodes`, `importers` and `writeProjectFiles`, 3 a
/// tool's `surface`, 4 a node kind's `upgrades` and the network's `hosts`, 5 `claims`, 6 the
/// `list`, `pair` and `numbers` field types, 7 a file field's `files`.
pub const MANIFEST_VERSION: u32 = 7;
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
/// Most records a `list` field holds.
pub const MAX_RECORDS: usize = 256;
/// Most numbers a `numbers` field holds in all (its entries times their width).
pub const MAX_NUMBERS: usize = 2_000_000;
/// Most numbers in one entry of a `numbers` field.
pub const MAX_WIDTH: u32 = 16;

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
    /// A `list` field's records' fields (none of them a list).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldDesc>,
    /// The fewest and most records of a `list`, or entries of `numbers`; values outside are
    /// refused, not cut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fewest: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub most: Option<u32>,
    /// The numbers in each entry of a `numbers` field: 1 (the default) for a list of numbers, more
    /// for a list of lists that long (`[layer, x, y, z, turn, scale]` is 6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// A `pair` whose first number is never more than its second (a smallest and largest size).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ordered: bool,
    /// A `file` field's kinds of file, by extension without the dot (`heights`, `png`): the
    /// Inspector offers the project's files of those kinds, and a file of another kind is refused.
    /// Empty: any file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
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
    /// Records, each a map of the field's own `fields` (manifest version 6).
    List,
    /// Two numbers (a width and a depth, a smallest and a largest size).
    Pair,
    /// A long list of numbers, or of entries of `width` numbers each, at most [`MAX_NUMBERS`] in
    /// all: what tools and commands make (painted things, recorded points), shown by its count.
    Numbers,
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
            FieldType::Pair => {
                let n = self.min.unwrap_or(0.0).max(0.0).min(self.max.unwrap_or(f64::MAX));
                serde_json::json!([n, n])
            }
            FieldType::Numbers => Value::Array(Vec::new()),
            FieldType::List => Value::Array((0..self.fewest.unwrap_or(0)).map(|_| self.record_default()).collect()),
        }
    }

    /// Whether a `file` field takes the file at `path`: one of its kinds, or any without them.
    pub fn takes_file(&self, path: &str) -> bool {
        let extension = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
        self.files.is_empty() || extension.is_some_and(|e| self.files.contains(&e))
    }

    /// A new record of a `list` field: each of its fields' defaults.
    pub fn record_default(&self) -> Value {
        Value::Object(self.fields.iter().map(|f| (f.name.clone(), f.default_value())).collect())
    }

    /// The most entries a `numbers` field holds, or records a `list` does.
    pub fn most_entries(&self) -> usize {
        let cap = match self.kind {
            FieldType::List => MAX_RECORDS,
            _ => MAX_NUMBERS / self.width.unwrap_or(1).clamp(1, MAX_WIDTH) as usize,
        };
        self.most.map_or(cap, |m| (m as usize).min(cap))
    }

    /// A record of a `list` field as it holds it: its fields checked, the missing ones at their
    /// defaults (a record saved before a field was added reads with it), unknown ones refused.
    fn check_record(&self, at: usize, value: &Value) -> Result<Value, String> {
        let name = &self.name;
        let given = value.as_object().ok_or_else(|| format!("{name}'s record {} takes a map of its fields, not {value}", at + 1))?;
        if let Some(unknown) = given.keys().find(|k| !self.fields.iter().any(|f| f.name == **k)) {
            return Err(format!("{name}'s records have no field {unknown:?}"));
        }
        let mut out = Map::new();
        for field in &self.fields {
            let value = match given.get(&field.name) {
                Some(value) => field.check(value).map_err(|e| format!("{name}'s record {}: {e}", at + 1))?,
                None => field.default_value(),
            };
            out.insert(field.name.clone(), value);
        }
        Ok(Value::Object(out))
    }

    /// How many entries `items` has, refused outside the field's fewest and most.
    fn count_checked(&self, items: &[Value]) -> Result<(), String> {
        let (fewest, most) = (self.fewest.unwrap_or(0) as usize, self.most_entries());
        if items.len() < fewest || items.len() > most {
            let what = if self.kind == FieldType::List { "records" } else { "entries" };
            return Err(format!("{} takes {fewest} to {most} {what}, not {}", self.name, items.len()));
        }
        Ok(())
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
                if self.kind == FieldType::File && !text.is_empty() && !self.takes_file(text) {
                    return Err(format!(
                        "{name} takes a file of the kinds {}, not {text:?}",
                        self.files.iter().map(|e| format!(".{e}")).collect::<Vec<_>>().join(", ")
                    ));
                }
                Value::String(text.to_owned())
            }
            FieldType::Choice => {
                let text = value.as_str().filter(|t| self.choices.iter().any(|c| c == t));
                Value::String(text.ok_or_else(|| format!("{name} takes one of {}, not {value}", self.choices.join(", ")))?.to_owned())
            }
            FieldType::List => {
                let items = value.as_array().ok_or_else(|| format!("{name} takes a list of records, not {value}"))?;
                self.count_checked(items)?;
                Value::Array(items.iter().enumerate().map(|(i, item)| self.check_record(i, item)).collect::<Result<_, _>>()?)
            }
            FieldType::Numbers => {
                let items = value.as_array().ok_or_else(|| format!("{name} takes a list of numbers, not a {}", kind_of(value)))?;
                self.count_checked(items)?;
                let width = self.width.unwrap_or(1) as usize;
                let finite = |v: &Value| v.as_f64().filter(|n| n.is_finite()).map(clamp);
                let entry = |(i, item): (usize, &Value)| -> Result<Value, String> {
                    if width == 1 {
                        return finite(item).map(Value::from).ok_or_else(|| format!("{name}'s entry {} is not a finite number", i + 1));
                    }
                    let parts = item.as_array().filter(|p| p.len() == width);
                    let numbers: Option<Vec<f64>> = parts.and_then(|p| p.iter().map(finite).collect());
                    numbers.map(Value::from).ok_or_else(|| format!("{name}'s entry {} is not {width} finite numbers", i + 1))
                };
                Value::Array(items.iter().enumerate().map(entry).collect::<Result<_, _>>()?)
            }
            FieldType::Pair => {
                let items = value.as_array().filter(|items| items.len() == 2).ok_or_else(|| format!("{name} takes two numbers, not {value}"))?;
                let (a, b) = (clamp(number(&items[0])?), clamp(number(&items[1])?));
                if self.ordered && a > b {
                    return Err(format!("{name} takes two numbers, the first no more than the second, not {value}"));
                }
                Value::from(vec![a, b])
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

/// What kind of JSON value `value` is, for a reason that should not print a long one.
fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "true or false",
        Value::Number(_) => "number",
        Value::String(_) => "text",
        Value::Array(_) => "list",
        Value::Object(_) => "map",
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
    check_field_list(&component.name, &component.fields, true)
}

/// Checks `fields` of `owner` (a component, or a list field's records, which hold no lists).
fn check_field_list(owner: &str, fields: &[FieldDesc], lists: bool) -> Result<(), String> {
    if fields.len() > MAX_FIELDS {
        return Err(format!("{owner} has at most {MAX_FIELDS} fields"));
    }
    for (i, field) in fields.iter().enumerate() {
        let at = format!("{owner}.{}", field.name);
        check_shape(&at, field, lists)?;
        if !bayleaf_scene::registry::is_id_part(&field.name) || field.name.len() > 64 {
            return Err(format!("field name {:?} needs a lowercase letter, then letters and digits", field.name));
        }
        if fields[..i].iter().any(|f| f.name == field.name) {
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

/// Checks what a field of each type may say: a list's record fields, entries' counts and widths,
/// a pair's order, each only where it means something.
fn check_shape(at: &str, field: &FieldDesc, lists: bool) -> Result<(), String> {
    let kind = field.kind;
    if kind == FieldType::List && !lists {
        return Err(format!("field {at}: a list's records hold no lists"));
    }
    if (kind == FieldType::List) != !field.fields.is_empty() {
        return Err(format!("field {at}: a list field describes its records' fields, and only it does"));
    }
    if kind == FieldType::List {
        check_field_list(at, &field.fields, false)?;
    }
    let counted = matches!(kind, FieldType::List | FieldType::Numbers);
    if !counted && (field.fewest.is_some() || field.most.is_some()) {
        return Err(format!("field {at}: only a list or numbers field has fewest and most"));
    }
    let cap = field.most_entries();
    if field.most.is_some_and(|m| m as usize > cap) || field.fewest.is_some_and(|f| f as usize > field.most.map_or(cap, |m| m as usize)) {
        return Err(format!("field {at}: fewest and most are at most {cap}, the fewest first"));
    }
    if field.width.is_some_and(|w| kind != FieldType::Numbers || !(1..=MAX_WIDTH).contains(&w)) {
        return Err(format!("field {at}: only a numbers field has a width, 1 to {MAX_WIDTH}"));
    }
    if field.ordered && kind != FieldType::Pair {
        return Err(format!("field {at}: only a pair is ordered"));
    }
    if !field.files.is_empty() && kind != FieldType::File {
        return Err(format!("field {at}: only a file field names kinds of file"));
    }
    let extension = |e: &String| (1..=16).contains(&e.len()) && e.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    if field.files.len() > 16 || !field.files.iter().all(extension) {
        return Err(format!("field {at}: files are at most 16 extensions, each lowercase letters and digits without the dot"));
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

    fn with_fields(fields: serde_json::Value) -> Result<Manifest, String> {
        let mut m = manifest();
        m["components"][0]["fields"] = fields;
        Manifest::parse(&m.to_string())
    }

    fn layered() -> serde_json::Value {
        json!([
            {"name": "layers", "type": "list", "fewest": 1, "most": 4, "fields": [
                {"name": "name", "type": "text", "default": "Grass"},
                {"name": "scale", "type": "pair", "ordered": true, "min": 0, "max": 1000, "default": [0.8, 1.2]},
                {"name": "kind", "type": "choice", "choices": ["soft", "hard"]}
            ]},
            {"name": "size", "type": "pair", "min": 0.01, "max": 100000, "default": [64, 64]},
            {"name": "painted", "type": "numbers", "width": 6, "most": 1000},
            {"name": "weights", "type": "numbers", "min": 0, "max": 1}
        ])
    }

    #[test]
    fn lists_of_records_pairs_and_long_lists_of_numbers_are_checked_and_filled() {
        let m = with_fields(layered()).unwrap();
        let c = m.component("test.thing.spin").unwrap();
        let fresh = c.default_value();
        assert_eq!(fresh["layers"], json!([{"name": "Grass", "scale": [0.8, 1.2], "kind": "soft"}]), "the fewest records, each at its defaults");
        assert_eq!((&fresh["size"], &fresh["painted"]), (&json!([64.0, 64.0]), &json!([])));
        // A record saved before a field was added reads with that field's default.
        let old = c.check(&json!({"layers": [{"name": "Rock"}]})).unwrap();
        assert_eq!(old["layers"][0], json!({"name": "Rock", "scale": [0.8, 1.2], "kind": "soft"}));
        let kept = c.check(&json!({"size": [0, 5e9], "weights": [-1, 0.5, 2], "painted": [[0, 1, 2, 3, 4, 5]]})).unwrap();
        assert_eq!((&kept["size"], &kept["weights"]), (&json!([0.01, 100000.0]), &json!([0.0, 0.5, 1.0])), "numbers kept within the range");
        assert_eq!(kept["painted"], json!([[0.0, 1.0, 2.0, 3.0, 4.0, 5.0]]));
        let hostile = [
            json!({"layers": []}),
            json!({"layers": vec![json!({}); 5]}),
            json!({"layers": [{"name": 3}]}),
            json!({"layers": [{"other": 1}]}),
            json!({"layers": [{"scale": [2, 1]}]}),
            json!({"layers": [[1]]}),
            json!({"layers": "Grass"}),
            json!({"size": [1]}),
            json!({"size": [1, "2"]}),
            json!({"size": [1, null]}),
            json!({"painted": [[0, 1, 2, 3, 4]]}),
            json!({"painted": [0, 1, 2, 3, 4, 5]}),
            json!({"painted": vec![json!([0, 0, 0, 0, 0, 1]); 1001]}),
            json!({"painted": [[0, 1, 2, 3, 4, {"deep": [[[[1]]]]}]]}),
            json!({"weights": [[1]]}),
            json!({"weights": vec![json!(0.5); super::MAX_NUMBERS + 1]}),
            json!({"weights": {"0": 1}}),
        ];
        for bad in hostile {
            let why = c.check(&bad).unwrap_err();
            assert!(why.len() < 300, "a reason stays short however long the value: {why}");
        }
    }

    #[test]
    fn a_field_says_only_what_its_type_takes() {
        assert!(with_fields(layered()).is_ok());
        for bad in [
            json!([{"name": "a", "type": "list"}]),
            json!([{"name": "a", "type": "list", "fields": [{"name": "b", "type": "list", "fields": [{"name": "c", "type": "bool"}]}]}]),
            json!([{"name": "a", "type": "number", "fields": [{"name": "c", "type": "bool"}]}]),
            json!([{"name": "a", "type": "list", "most": 300, "fields": [{"name": "c", "type": "bool"}]}]),
            json!([{"name": "a", "type": "list", "fewest": 3, "most": 2, "fields": [{"name": "c", "type": "bool"}]}]),
            json!([{"name": "a", "type": "numbers", "width": 0}]),
            json!([{"name": "a", "type": "numbers", "width": 17}]),
            json!([{"name": "a", "type": "pair", "width": 2}]),
            json!([{"name": "a", "type": "number", "most": 2}]),
            json!([{"name": "a", "type": "vector", "ordered": true}]),
            json!([{"name": "a", "type": "pair", "ordered": true, "default": [2, 1]}]),
            json!([{"name": "a", "type": "numbers", "width": 2, "most": 1000001}]),
            json!([{"name": "a", "type": "list", "fields": [{"name": "c", "type": "bool"}, {"name": "c", "type": "bool"}]}]),
        ] {
            assert!(with_fields(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_file_field_of_named_kinds_takes_only_those() {
        let m = with_fields(json!([{"name": "map", "type": "file", "files": ["heights", "png"]}])).unwrap();
        let c = m.component("test.thing.spin").unwrap();
        for good in ["", "maps/a.heights", "B.PNG"] {
            assert!(c.check(&json!({"map": good})).is_ok(), "{good}");
        }
        for bad in ["a.jpg", "heights", "a.heights.txt", "../a.png"] {
            assert!(c.check(&json!({"map": bad})).is_err(), "{bad}");
        }
        for bad in [
            json!([{"name": "a", "type": "text", "files": ["png"]}]),
            json!([{"name": "a", "type": "file", "files": [".png"]}]),
            json!([{"name": "a", "type": "file", "files": ["PNG"]}]),
            json!([{"name": "a", "type": "file", "files": [""]}]),
        ] {
            assert!(with_fields(bad.clone()).is_err(), "{bad}");
        }
    }
}

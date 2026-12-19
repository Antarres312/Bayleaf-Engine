//! Graph nodes a plugin adds (`docs/plugins.md`, "The node framework").
//!
//! A plugin's node kinds are described as data in its manifest (`nodes`: [`NodeDesc`]), so the
//! editor lists them, graphs keep them and the Inspector edits their settings without the plugin's
//! code, as it does a plugin's components. How each compiles is the plugin's code: it gives a
//! [`Compile`] for each kind in [`crate::Plugin::node`], which is the domain's own code with places
//! for the node's inputs and settings (`{in:speed}`, `{setting:rate}`): WebAssembly text for visual
//! scripts, WGSL for materials, and the motions, conditions, tasks and values of animation states and
//! behaviour trees as JSON. The engine fills the places in when it compiles a graph.
//!
//! A compile step is data the plugin's code gives when it is loaded, not code that runs while a
//! graph compiles: the engine compiles a plugin's nodes without calling into the plugin, the same
//! way built in and isolated, so both give the same results and the sandbox is not needed in the
//! middle of a compile.
//!
//! A kind's version goes with its nodes. When a kind changes, its description says how a node made
//! at an older version is brought up to date ([`UpgradeDesc`], `upgrades` in the manifest): data,
//! as the rest of the description, so a graph is upgraded when it is read, whether the plugin runs
//! or not, the same isolated and built in.
//!
//! [`register`] wraps `bayleaf_graph::register` for a plugin, with its id as the set's owner.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError, RwLock};

use bayleaf_graph::{Catalog, KindSet, Node, NodeDef, PinDef, PinDefault, PinType, SettingDef, SettingKind};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The graph domains a plugin adds nodes to.
pub const DOMAINS: [&str; 4] = ["material", "script", "animation", "behaviour"];
/// Most node kinds, pins and settings of a kind, choices of a setting and search words a manifest
/// may list.
const MAX_NODES: usize = 64;
const MAX_PINS: usize = 32;
const MAX_SETTINGS: usize = 32;
const MAX_CHOICES: usize = 64;
const MAX_WORDS: usize = 16;
/// Longest name, label or word; longest description.
const MAX_TEXT: usize = 200;
const MAX_DESCRIPTION: usize = 2000;
/// Longest piece of code a compile step gives, and deepest a JSON step nests.
pub const MAX_CODE: usize = 4096;
const MAX_DEPTH: usize = 32;

/// One node kind a plugin adds, described as data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NodeDesc {
    /// The graphs it goes into: `material`, `script`, `animation` or `behaviour`.
    pub domain: String,
    /// Its name within the plugin: the kind's id in graph files is the plugin's id, a dot, and this.
    pub name: String,
    /// Its name in the editor.
    pub label: String,
    /// Where the Add Node menu lists it.
    pub category: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub inputs: Vec<PinDesc>,
    #[serde(default)]
    pub outputs: Vec<PinDesc>,
    #[serde(default)]
    pub settings: Vec<SettingDesc>,
    /// More words the Add Node search finds it by.
    #[serde(default)]
    pub search: Vec<String>,
    /// The kind's version, from 1; nodes saved at a newer version are refused.
    #[serde(default = "one")]
    pub version: u32,
    /// How a node made at an older version is brought up to this one, a step for each version
    /// that needs one (manifest version 4).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub upgrades: Vec<UpgradeDesc>,
}

/// What brings a node of a plugin's kind up to the version `to` from the one before, as data: the
/// node's values (its settings and the values of inputs without a link) renamed, removed or
/// changed. Applied in this order: `rename`, `remove`, `replace`, `scale`, `fill`, `set`. Links
/// keep their pins: a kind keeps its pins' names across versions (a new pin, not a renamed one).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpgradeDesc {
    /// The version this step brings a node to, from 2 to the kind's version.
    pub to: u32,
    /// Values kept under another name: the old name to the new.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rename: BTreeMap<String, String>,
    /// Values no longer kept.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<String>,
    /// Text values (a choice's) renamed: for a value's name, its old text to the new.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub replace: BTreeMap<String, BTreeMap<String, String>>,
    /// Numbers (or each part of a vector or colour) multiplied, as when a unit changes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scale: BTreeMap<String, f64>,
    /// Values given where the node keeps none, so older nodes keep working as they did when a new
    /// setting's default would change them.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub fill: Map<String, Value>,
    /// Values set whatever the node kept.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub set: Map<String, Value>,
}

/// Most changes one upgrade step makes.
const MAX_UPGRADE_CHANGES: usize = 64;

impl UpgradeDesc {
    /// Every name the step changes a value of, after it: what the kind has to have at `to`.
    fn targets(&self) -> impl Iterator<Item = &String> {
        self.rename.values().chain(self.replace.keys()).chain(self.scale.keys()).chain(self.fill.keys()).chain(self.set.keys())
    }

    fn changes(&self) -> usize {
        self.rename.len() + self.remove.len() + self.replace.values().map(BTreeMap::len).sum::<usize>() + self.scale.len() + self.fill.len() + self.set.len()
    }

    fn check(&self, desc: &NodeDesc, at: &str) -> Result<(), String> {
        let at = format!("{at}'s upgrade to version {}", self.to);
        if self.to < 2 || self.to > desc.version {
            return Err(format!("{at}: an upgrade goes to a version from 2 to the kind's ({})", desc.version));
        }
        if self.changes() == 0 || self.changes() > MAX_UPGRADE_CHANGES {
            return Err(format!("{at} makes 1 to {MAX_UPGRADE_CHANGES} changes"));
        }
        for name in self.rename.keys().chain(self.rename.values()).chain(&self.remove).chain(self.targets()) {
            check_name("value", name).map_err(|e| format!("{at}: {e}"))?;
        }
        if self.scale.values().any(|f| !f.is_finite()) {
            return Err(format!("{at}: a scale is a finite number"));
        }
        let texts = self.replace.values().flat_map(|m| m.iter()).flat_map(|(a, b)| [a, b]);
        if texts.into_iter().any(|t| t.len() > bayleaf_graph::MAX_TEXT || t.chars().any(char::is_control)) {
            return Err(format!("{at}: a replaced text is too long or holds control characters"));
        }
        if self.fill.values().chain(self.set.values()).any(|v| v.to_string().len() > MAX_CODE) {
            return Err(format!("{at}: a value it gives is longer than {MAX_CODE} bytes"));
        }
        // The last step leaves what the kind has now: each value it changes is one of its settings
        // or inputs (the graph checks the values themselves when it reads the node).
        if self.to == desc.version
            && let Some(name) = self.targets().find(|n| desc.setting(n).is_none() && desc.input(n).is_none_or(|p| p.ty == PinType::Flow))
        {
            return Err(format!("{at} gives {name}, which is neither a setting nor an input of the kind"));
        }
        Ok(())
    }

    /// Brings `node`'s values to this step's version.
    fn apply(&self, node: &mut Node) {
        let values = &mut node.values;
        for (old, new) in &self.rename {
            if let Some(value) = values.remove(old) {
                values.insert(new.clone(), value);
            }
        }
        for name in &self.remove {
            values.remove(name);
        }
        for (name, texts) in &self.replace {
            if let Some(Value::String(text)) = values.get_mut(name)
                && let Some(new) = texts.get(text.as_str())
            {
                *text = new.clone();
            }
        }
        for (name, factor) in &self.scale {
            let times = |v: &mut Value| {
                if let Some(n) = v.as_f64() {
                    let scaled = n * factor;
                    if scaled.is_finite()
                        && let Some(number) = serde_json::Number::from_f64(scaled)
                    {
                        *v = Value::Number(number);
                    }
                }
            };
            match values.get_mut(name) {
                Some(Value::Array(parts)) => parts.iter_mut().for_each(times),
                Some(value) => times(value),
                None => {}
            }
        }
        for (name, value) in &self.fill {
            values.entry(name.clone()).or_insert_with(|| value.clone());
        }
        for (name, value) in &self.set {
            values.insert(name.clone(), value.clone());
        }
    }
}

/// Each plugin kind's upgrade steps, by kind id, from its description as last made into a kind.
static UPGRADES: RwLock<BTreeMap<String, Vec<UpgradeDesc>>> = RwLock::new(BTreeMap::new());

/// The upgrade of every plugin kind ([`NodeDef::upgrade`]): the steps its description gives past
/// the version the node was made at, in order.
fn upgrade_node(node: &mut Node, from: u32) {
    let upgrades = UPGRADES.read().unwrap_or_else(PoisonError::into_inner);
    let Some(steps) = upgrades.get(&node.kind) else { return };
    for step in steps.iter().filter(|s| s.to > from) {
        step.apply(node);
    }
}

fn one() -> u32 {
    1
}

/// An input or output of a node kind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PinDesc {
    pub name: String,
    pub label: String,
    /// What it carries, as graph files name pin types: `float`, `int`, `bool`, `vec3`, `color`,
    /// `object`, `text`, `flow` (scripts), `motion` (animation states), `behaviour` (trees).
    #[serde(rename = "type")]
    pub ty: PinType,
    /// An input's value while nothing is linked into it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
}

/// A setting of a node kind: a value on the node that is not a pin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingDesc {
    pub name: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: SettingType,
    /// Its value on a new node; the type's own when not given (the first choice of a choice).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    /// The range editors keep a number to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f32>,
    /// The unit a number is shown in (`s`, `°`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit: String,
    /// The choices of a choice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    /// For text naming a project file: the extensions it takes, without the dot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

/// The type of a node kind's setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SettingType {
    Number,
    Color,
    Vector,
    Text,
    /// Text that names something: letters, digits and `_`.
    Name,
    Choice,
}

/// The pin types a domain's plugin kinds may have.
pub fn pin_types(domain: &str) -> &'static [PinType] {
    match domain {
        "material" => &[PinType::Float, PinType::Vec3, PinType::Color],
        "script" => &[PinType::Flow, PinType::Float, PinType::Int, PinType::Bool, PinType::Vec3, PinType::Color, PinType::Object],
        "animation" => &[PinType::Motion, PinType::Float, PinType::Bool],
        "behaviour" => &[PinType::Behaviour, PinType::Float, PinType::Int, PinType::Bool, PinType::Vec3, PinType::Color, PinType::Object, PinType::Text],
        _ => &[],
    }
}

/// Whether `text` is 1 to `max` characters without control characters.
fn plain(text: &str, max: usize) -> bool {
    !text.trim().is_empty() && text.len() <= max && !text.chars().any(char::is_control)
}

fn check_name(what: &str, name: &str) -> Result<(), String> {
    let ok = name.len() <= 64 && name.chars().next().is_some_and(|c| c.is_ascii_lowercase()) && name.chars().all(|c| c.is_ascii_alphanumeric());
    if ok { Ok(()) } else { Err(format!("{what} {name:?} needs a lowercase letter, then letters and digits")) }
}

impl PinDesc {
    fn check(&self, domain: &str, at: &str) -> Result<(), String> {
        check_name("pin", &self.name)?;
        if !plain(&self.label, MAX_TEXT) {
            return Err(format!("{at}: pin {} needs a label of 1 to {MAX_TEXT} characters", self.name));
        }
        if !pin_types(domain).contains(&self.ty) {
            return Err(format!("{at}: pin {} is of a type {domain} graphs' plugin nodes do not have ({})", self.name, self.ty.label()));
        }
        if self.default.is_some() && self.pin_default().is_none() {
            return Err(format!("{at}: pin {}'s default does not fit its type", self.name));
        }
        Ok(())
    }

    /// The default as the graph keeps it.
    fn pin_default(&self) -> Option<PinDefault> {
        let Some(value) = &self.default else { return Some(PinDefault::None) };
        let triple = || -> Option<[f32; 3]> {
            let items = value.as_array().filter(|a| a.len() == 3)?;
            let mut out = [0.0; 3];
            for (slot, item) in out.iter_mut().zip(items) {
                *slot = item.as_f64().filter(|n| n.is_finite())? as f32;
            }
            Some(out)
        };
        match self.ty {
            PinType::Float => value.as_f64().filter(|n| n.is_finite() && n.abs() <= f64::from(f32::MAX)).map(|n| PinDefault::Float(n as f32)),
            PinType::Int => value.as_i64().and_then(|n| i32::try_from(n).ok()).map(PinDefault::Int),
            PinType::Bool => value.as_bool().map(PinDefault::Bool),
            PinType::Vec3 => triple().map(PinDefault::Vec3),
            PinType::Color => triple().map(PinDefault::Color),
            PinType::Text => value.as_str().filter(|t| t.len() <= bayleaf_graph::MAX_TEXT).map(|t| PinDefault::Text(intern(t))),
            _ => None,
        }
    }
}

impl SettingDesc {
    fn check(&self, at: &str) -> Result<(), String> {
        check_name("setting", &self.name)?;
        if !plain(&self.label, MAX_TEXT) || (!self.unit.is_empty() && !plain(&self.unit, 16)) {
            return Err(format!("{at}: setting {} needs a label of 1 to {MAX_TEXT} characters and a short unit", self.name));
        }
        if (self.kind == SettingType::Choice) == self.choices.is_empty() || self.choices.len() > MAX_CHOICES {
            return Err(format!("{at}: a choice setting lists 1 to {MAX_CHOICES} choices, and only it does ({})", self.name));
        }
        if self.choices.iter().any(|c| !plain(c, MAX_TEXT)) {
            return Err(format!("{at}: setting {} has a choice that is empty, too long or holds control characters", self.name));
        }
        if (self.min.is_some() || self.max.is_some()) && (self.kind != SettingType::Number || self.min.is_none() || self.max.is_none()) {
            return Err(format!("{at}: only a number setting has a range, from min to max, both given ({})", self.name));
        }
        if !self.files.is_empty() && self.kind != SettingType::Text {
            return Err(format!("{at}: only a text setting names files ({})", self.name));
        }
        if self.kind().is_none() {
            return Err(format!("{at}: setting {}'s default does not fit its type", self.name));
        }
        Ok(())
    }

    /// The setting's kind as the graph keeps it, with its default.
    fn kind(&self) -> Option<SettingKind> {
        let value = self.default.as_ref();
        let triple = |fallback: [f32; 3]| -> Option<[f32; 3]> {
            let Some(value) = value else { return Some(fallback) };
            let items = value.as_array().filter(|a| a.len() == 3)?;
            let mut out = [0.0; 3];
            for (slot, item) in out.iter_mut().zip(items) {
                *slot = item.as_f64().filter(|n| n.is_finite())? as f32;
            }
            Some(out)
        };
        let text = || -> Option<&'static str> {
            match value {
                None => Some(""),
                Some(v) => v.as_str().filter(|t| t.len() <= bayleaf_graph::MAX_TEXT).map(intern),
            }
        };
        Some(match self.kind {
            SettingType::Number => {
                let default = match value {
                    None => self.min.unwrap_or(0.0).max(0.0).min(self.max.unwrap_or(f32::MAX)),
                    Some(v) => v.as_f64().filter(|n| n.is_finite() && n.abs() <= f64::from(f32::MAX))? as f32,
                };
                SettingKind::Float(default)
            }
            SettingType::Color => SettingKind::Color(triple([1.0, 1.0, 1.0])?),
            SettingType::Vector => SettingKind::Vec3(triple([0.0, 0.0, 0.0])?),
            SettingType::Text => SettingKind::Text(text()?),
            SettingType::Name => {
                let name = text()?;
                if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    return None;
                }
                SettingKind::Name(name)
            }
            SettingType::Choice => {
                // The default goes first: a choice's default is its first.
                let mut choices: Vec<&'static str> = self.choices.iter().map(|c| intern(c)).collect();
                if let Some(default) = value {
                    let at = choices.iter().position(|c| Some(*c) == default.as_str())?;
                    let chosen = choices.remove(at);
                    choices.insert(0, chosen);
                }
                SettingKind::Choice(Box::leak(choices.into_boxed_slice()))
            }
        })
    }

    fn def(&self) -> Option<SettingDef> {
        let mut def = SettingDef::new(intern(&self.name), intern(&self.label), self.kind()?);
        if let (Some(low), Some(high)) = (self.min, self.max) {
            def = def.ranged(low, high, intern(&self.unit));
        } else {
            def.unit = intern(&self.unit);
        }
        if !self.files.is_empty() {
            let files: Vec<&'static str> = self.files.iter().map(|f| intern(&f.to_ascii_lowercase())).collect();
            def = def.file(Box::leak(files.into_boxed_slice()));
        }
        Some(def)
    }
}

impl NodeDesc {
    /// The kind's id in graph files: the plugin's id, a dot, and its name.
    pub fn kind(&self, plugin: &str) -> String {
        format!("{plugin}.{}", self.name)
    }

    /// Checks what the description says; the rest (ranges holding defaults, names given once) the
    /// graph's own checks catch when the kind is made ([`NodeDesc::def`]).
    pub fn check(&self) -> Result<(), String> {
        check_name("node kind", &self.name)?;
        let at = format!("node {}", self.name);
        if !DOMAINS.contains(&self.domain.as_str()) {
            return Err(format!("{at}: {:?} is no graph domain; plugins add nodes to {}", self.domain, DOMAINS.join(", ")));
        }
        if !plain(&self.label, MAX_TEXT) || !plain(&self.category, MAX_TEXT) {
            return Err(format!("{at} needs a label and a category of 1 to {MAX_TEXT} characters"));
        }
        if self.description.len() > MAX_DESCRIPTION || self.description.chars().any(char::is_control) {
            return Err(format!("{at}'s description is too long or holds control characters"));
        }
        if self.inputs.len() > MAX_PINS || self.outputs.len() > MAX_PINS || self.settings.len() > MAX_SETTINGS || self.search.len() > MAX_WORDS {
            return Err(format!("{at} has more than {MAX_PINS} inputs or outputs, {MAX_SETTINGS} settings or {MAX_WORDS} search words"));
        }
        if self.search.iter().any(|w| !plain(w, MAX_TEXT)) {
            return Err(format!("{at} has a search word that is empty or too long"));
        }
        if self.version == 0 {
            return Err(format!("{at}: a kind's version starts at 1"));
        }
        if self.upgrades.len() >= self.version as usize {
            return Err(format!("{at}: a kind at version {} has at most one upgrade for each version from 2", self.version));
        }
        for (i, upgrade) in self.upgrades.iter().enumerate() {
            upgrade.check(self, &at)?;
            if self.upgrades[..i].iter().any(|u| u.to >= upgrade.to) {
                return Err(format!("{at}: its upgrades go up in order, one for each version"));
            }
        }
        for pin in self.inputs.iter().chain(&self.outputs) {
            pin.check(&self.domain, &at)?;
        }
        if self.outputs.iter().any(|p| p.default.is_some()) {
            return Err(format!("{at}: only inputs have defaults"));
        }
        for setting in &self.settings {
            setting.check(&at)?;
        }
        let def = self.def("check.plugin").ok_or_else(|| format!("{at} does not read as a node kind"))?;
        if let Some(problem) = bayleaf_graph::check_def(&def).into_iter().next() {
            return Err(format!("{at}: {problem}"));
        }
        Ok(())
    }

    /// The kind as graphs know it, its id the plugin's id, a dot and its name; `None` when a
    /// default does not fit its type. Made once for each description: reading a plugin again gives
    /// the same kind back.
    pub fn def(&self, plugin: &str) -> Option<NodeDef> {
        static MADE: Mutex<Vec<(String, NodeDesc, NodeDef)>> = Mutex::new(Vec::new());
        let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
        // The kind's upgrade steps, as this description gives them (a plugin read again may give
        // others).
        let keep_upgrades = || {
            let mut upgrades = UPGRADES.write().unwrap_or_else(PoisonError::into_inner);
            upgrades.insert(self.kind(plugin), self.upgrades.clone());
        };
        if let Some((_, _, def)) = made.iter().find(|(p, d, _)| p == plugin && d == self) {
            keep_upgrades();
            return Some(*def);
        }
        let pins = |pins: &[PinDesc]| -> Option<&'static [PinDef]> {
            let made: Option<Vec<PinDef>> = pins.iter().map(|p| Some(PinDef::with(intern(&p.name), intern(&p.label), p.ty, p.pin_default()?))).collect();
            Some(Box::leak(made?.into_boxed_slice()))
        };
        let settings: Option<Vec<SettingDef>> = self.settings.iter().map(SettingDesc::def).collect();
        let search: Vec<&'static str> = self.search.iter().map(|w| intern(w)).collect();
        let def = NodeDef {
            kind: intern(&self.kind(plugin)),
            label: intern(&self.label),
            category: intern(&self.category),
            description: intern(&self.description),
            inputs: pins(&self.inputs)?,
            outputs: pins(&self.outputs)?,
            settings: Box::leak(settings?.into_boxed_slice()),
            search: Box::leak(search.into_boxed_slice()),
            version: self.version,
            upgrade: Some(upgrade_node),
            ..NodeDef::BASE
        };
        keep_upgrades();
        made.push((plugin.to_owned(), self.clone(), def));
        Some(def)
    }

    fn input(&self, name: &str) -> Option<&PinDesc> {
        self.inputs.iter().find(|p| p.name == name)
    }

    fn setting(&self, name: &str) -> Option<&SettingDesc> {
        self.settings.iter().find(|s| s.name == name)
    }
}

/// Text kept for the rest of the program, once for each distinct text.
fn intern(text: &str) -> &'static str {
    bayleaf_scene::registry::intern(text)
}

/// How a plugin's node kind compiles, in its domain's own terms (see the module).
#[derive(Clone, Debug, PartialEq)]
pub struct Compile {
    domain: &'static str,
    step: Map<String, Value>,
}

impl Compile {
    /// A visual script kind: [`Compile::value`] gives each output as WebAssembly text, and
    /// [`Compile::action`] what running it does.
    pub fn script() -> Self {
        Self { domain: "script", step: Map::new() }
    }

    /// A material kind: [`Compile::value`] gives each output as a WGSL expression.
    pub fn material() -> Self {
        Self { domain: "material", step: Map::new() }
    }

    /// An animation states kind: [`Compile::motion`] or [`Compile::condition`].
    pub fn animation() -> Self {
        Self { domain: "animation", step: Map::new() }
    }

    /// A behaviour tree kind: [`Compile::task`] or [`Compile::data`].
    pub fn behaviour() -> Self {
        Self { domain: "behaviour", step: Map::new() }
    }

    /// The domain it compiles in.
    pub fn domain(&self) -> &'static str {
        self.domain
    }

    /// What the output `output` gives: code that leaves its value, with `{in:pin}` for an input
    /// (`{in:pin.x}` for one part of a vector in scripts), `{setting:name}` for a setting (a
    /// choice as its place in the list, from 0), and in materials `{time}` for the seconds the game
    /// has run. A script's vector output gives a list of three pieces of code, one for each part.
    pub fn value(mut self, output: &str, code: impl Into<Value>) -> Self {
        let values = self.step.entry("values").or_insert_with(|| json!({}));
        values[output] = code.into();
        self
    }

    /// What running a script kind's node does, as WebAssembly instructions; the actions linked to
    /// its `then` output run after them.
    pub fn action(mut self, code: &str) -> Self {
        self.step.insert("action".to_owned(), json!(code));
        self
    }

    /// The motion an animation states kind gives at its motion output: `"{in:pin}"` (the motion
    /// linked in), `{"clip": text, "speed"?: number, "looping"?: bool}`, `{"mix": [[motion, at], ...],
    /// "by": number}` or `{"layer": {"base", "top", "joint"?, "weight"?}}`; a number is a number,
    /// `"{in:pin}"` or `"{setting:name}"`.
    pub fn motion(mut self, motion: Value) -> Self {
        self.step.insert("motion".to_owned(), motion);
        self
    }

    /// The condition an animation states kind gives at its true/false output: `true`, `false`,
    /// `"{in:pin}"`, `{"compare": [amount, test, amount]}` (an amount is a number, `"seconds"`,
    /// `"runs"`, `"{in:pin}"` or `"{setting:name}"`; a test `Greater`, `Less`, `At Least`, `At Most`,
    /// `Equal` or `Not Equal`), `{"and": [a, b]}`, `{"or": [a, b]}` or `{"not": c}`.
    pub fn condition(mut self, condition: Value) -> Self {
        self.step.insert("condition".to_owned(), condition);
        self
    }

    /// What a behaviour tree task does: `{"wait": {"seconds", "random"?}}`, `{"moveTo": {"target"?,
    /// "position"?, "speed"?, "within"?}}`, `{"lookAt": {"target"?, "position"?, "turnSpeed"?}}`,
    /// `{"setValue": {"name", "value"}}` or `{"sendEvent": {"event", "to"?, "value"?, "heard"?}}`; a
    /// value is `"{in:pin}"`, `"{setting:name}"`, a number, true or false, or text.
    pub fn task(mut self, task: Value) -> Self {
        self.step.insert("task".to_owned(), task);
        self
    }

    /// What a behaviour tree data kind gives: `{"distance": [a, b]}` (output `distance`),
    /// `{"compare": [a, test, b]}`, `{"and": [a, b]}`, `{"or": [a, b]}`, `{"not": a}` (output
    /// `result`), `{"positionOf": object}` (outputs `position`, `found`) or `{"thisObject": output}`
    /// (outputs `object`, `position`); values as [`Compile::task`]'s, or a data step of these
    /// nested, read at the output its value names (`thisObject`'s) or at its first.
    pub fn data(mut self, data: Value) -> Self {
        self.step.insert("data".to_owned(), data);
        self
    }

    /// As the plugin describes it to the engine.
    pub fn to_json(&self) -> Value {
        json!({"domain": self.domain, "step": self.step})
    }
}

/// One place in a compile step's code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// An input, and the part of a vector (`x`, `y`, `z`) when one is named.
    Input(String, Option<char>),
    /// A setting, and the part of a vector or colour.
    Setting(String, Option<char>),
    /// The seconds the game has run (materials).
    Time,
}

/// The pieces of `code`: text as it is, and places to fill in.
pub fn places(code: &str) -> Result<Vec<Result<String, Place>>, String> {
    let mut out = Vec::new();
    let mut rest = code;
    while let Some(open) = rest.find('{') {
        out.push(Ok(rest[..open].to_owned()));
        let close = rest[open..].find('}').ok_or_else(|| format!("a {{ without its }} in {code:?}"))? + open;
        let inside = &rest[open + 1..close];
        let split = |name: &str| -> (String, Option<char>) {
            match name.rsplit_once('.') {
                Some((head, part)) if matches!(part, "x" | "y" | "z") => (head.to_owned(), part.chars().next()),
                _ => (name.to_owned(), None),
            }
        };
        let place = if inside == "time" {
            Place::Time
        } else if let Some(name) = inside.strip_prefix("in:") {
            let (name, part) = split(name);
            Place::Input(name, part)
        } else if let Some(name) = inside.strip_prefix("setting:") {
            let (name, part) = split(name);
            Place::Setting(name, part)
        } else {
            return Err(format!("{{{inside}}} is no place: use {{in:pin}}, {{setting:name}} or {{time}}"));
        };
        out.push(Err(place));
        rest = &rest[close + 1..];
    }
    out.push(Ok(rest.to_owned()));
    Ok(out)
}

/// Checks a place against the kind: its input or setting is there, and a part names a vector's.
fn check_place(desc: &NodeDesc, place: &Place) -> Result<(), String> {
    match place {
        Place::Input(name, part) => {
            let pin = desc.input(name).ok_or_else(|| format!("{{in:{name}}}: {} has no input {name}", desc.label))?;
            parts(&desc.domain, &format!("in:{name}"), matches!(pin.ty, PinType::Vec3 | PinType::Color), *part)
        }
        Place::Setting(name, part) => {
            let setting = desc.setting(name).ok_or_else(|| format!("{{setting:{name}}}: {} has no setting {name}", desc.label))?;
            parts(&desc.domain, &format!("setting:{name}"), matches!(setting.kind, SettingType::Vector | SettingType::Color), *part)
        }
        Place::Time if desc.domain == "material" => Ok(()),
        Place::Time => Err("{time} is for materials".to_owned()),
    }
}

/// Checks the part a place names: only a vector has parts, and a script reads a vector by them
/// (its values are three numbers, not one).
fn parts(domain: &str, place: &str, vector: bool, part: Option<char>) -> Result<(), String> {
    if part.is_some() && !vector {
        return Err(format!("{{{place}}}: only a vector or colour has parts (.x, .y, .z)"));
    }
    if domain == "script" && vector && part.is_none() {
        return Err(format!("{{{place}}}: a script reads a vector by its parts ({{{place}.x}})"));
    }
    Ok(())
}

/// The words that may follow `(` in a script kind's code besides instructions with a dot
/// (`f32.add`, `local.get`).
const SCRIPT_WORDS: [&str; 11] = ["call", "select", "if", "then", "else", "block", "loop", "br", "br_if", "drop", "nop"];
/// Words a material kind's code may not hold: it is an expression, not statements.
const WGSL_WORDS: [&str; 12] = ["var", "let", "const", "fn", "struct", "return", "loop", "for", "while", "if", "switch", "discard"];

/// Checks code for `domain` with its places taken out: an expression or instructions with their
/// brackets in pairs, which cannot reach outside the node (no declarations, no statements, no
/// comments or strings).
fn check_code(domain: &str, desc: &NodeDesc, code: &str) -> Result<(), String> {
    if code.len() > MAX_CODE {
        return Err(format!("its code is longer than {MAX_CODE} bytes"));
    }
    let mut bare = String::new();
    for piece in places(code)? {
        match piece {
            Ok(text) => bare.push_str(&text),
            Err(place) => {
                check_place(desc, &place)?;
                bare.push_str(" x ");
            }
        }
    }
    let mut depth: i32 = 0;
    for c in bare.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return Err(format!("a bracket closes before it opens in {code:?}"));
        }
    }
    if depth != 0 {
        return Err(format!("a bracket is not closed in {code:?}"));
    }
    let words = |text: &str| -> Vec<String> {
        text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '$')).filter(|w| !w.is_empty()).map(str::to_owned).collect()
    };
    match domain {
        "script" => {
            if bare.contains([';', '"', '{', '}', '\\', '@']) {
                return Err(format!("a script kind's code holds instructions only: no comments, text, braces or @ ({code:?})"));
            }
            for after in bare.split('(').skip(1) {
                let word = words(after).into_iter().next().unwrap_or_default();
                if !(word.contains('.') && !word.starts_with('$') || SCRIPT_WORDS.contains(&word.as_str())) {
                    return Err(format!("({word} is not an instruction a node's code may use"));
                }
            }
        }
        _ => {
            if bare.contains([';', '"', '\'', '{', '}', '\\', '@', '`', '#']) || bare.contains("//") || bare.contains("/*") {
                return Err(format!("a material kind's code is one expression: no statements, braces, comments or attributes ({code:?})"));
            }
            if let Some(word) = words(&bare).into_iter().find(|w| WGSL_WORDS.contains(&w.as_str())) {
                return Err(format!("a material kind's code is one expression, without {word}"));
            }
        }
    }
    Ok(())
}

/// Checks a JSON step of animation states or behaviour trees: its code places name the kind's
/// inputs and settings, and it nests no deeper than it may.
fn check_json(desc: &NodeDesc, value: &Value, depth: usize) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err(format!("its step nests deeper than {MAX_DEPTH}"));
    }
    match value {
        Value::String(text) => {
            if text.len() > MAX_CODE {
                return Err(format!("its step holds text longer than {MAX_CODE} bytes"));
            }
            for piece in places(text)? {
                if let Err(place) = piece {
                    check_place(desc, &place)?;
                }
            }
            Ok(())
        }
        Value::Array(items) => items.iter().try_for_each(|v| check_json(desc, v, depth + 1)),
        Value::Object(map) => map.values().try_for_each(|v| check_json(desc, v, depth + 1)),
        _ => Ok(()),
    }
}

/// Checks the compile step `compile` (as [`Compile::to_json`] gives it) against the kind it
/// compiles: of the kind's domain, giving every output it has and nothing it lacks, with code that
/// keeps to the node.
pub fn check_compile(desc: &NodeDesc, compile: &Value) -> Result<(), String> {
    let at = format!("node {}", desc.name);
    let fail = |why: String| format!("{at}: {why}");
    if compile["domain"].as_str() != Some(desc.domain.as_str()) {
        return Err(fail(format!("its code compiles it for {} graphs, its manifest puts it in {} graphs", compile["domain"], desc.domain)));
    }
    let step = compile["step"].as_object().ok_or_else(|| fail("its compile step is not a map".to_owned()))?;
    let allowed: &[&str] = match desc.domain.as_str() {
        "script" => &["values", "action"],
        "material" => &["values"],
        "animation" => &["motion", "condition"],
        _ => &["task", "data"],
    };
    if let Some(key) = step.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(fail(format!("{} graphs' compile steps have no {key}", desc.domain)));
    }
    match desc.domain.as_str() {
        "script" | "material" => {
            let values = step.get("values").cloned().unwrap_or_else(|| json!({}));
            let values = values.as_object().ok_or_else(|| fail("its values are not a map of outputs".to_owned()))?;
            for output in desc.outputs.iter().filter(|p| p.ty != PinType::Flow) {
                let code = values.get(&output.name).ok_or_else(|| fail(format!("its code gives no value for the output {}", output.name)))?;
                let vector = matches!(output.ty, PinType::Vec3 | PinType::Color);
                match code {
                    Value::String(code) if !(vector && desc.domain == "script") => check_code(&desc.domain, desc, code).map_err(&fail)?,
                    Value::Array(parts) if vector && desc.domain == "script" && parts.len() == 3 => {
                        for part in parts {
                            check_code("script", desc, part.as_str().ok_or_else(|| fail("a vector's parts are code".to_owned()))?).map_err(&fail)?;
                        }
                    }
                    _ => return Err(fail(format!("the output {}'s value is code (a list of three for a script's vector)", output.name))),
                }
            }
            if let Some(name) = values.keys().find(|k| !desc.outputs.iter().any(|p| p.name == **k && p.ty != PinType::Flow)) {
                return Err(fail(format!("its code gives a value for {name}, which is not one of its outputs")));
            }
            let flows = desc.inputs.iter().any(|p| p.ty == PinType::Flow);
            fn flow_pins(pins: &[PinDesc]) -> Vec<&str> {
                pins.iter().filter(|p| p.ty == PinType::Flow).map(|p| p.name.as_str()).collect()
            }
            let (ins, outs) = (flow_pins(&desc.inputs), flow_pins(&desc.outputs));
            if flows && (ins != ["run"] || outs != ["then"]) || !flows && !outs.is_empty() {
                return Err(fail("a script action has one flow input, run, and one flow output, then; a value has none".to_owned()));
            }
            match step.get("action") {
                Some(Value::String(code)) if flows => check_code("script", desc, code).map_err(&fail)?,
                None if !flows => {}
                _ => return Err(fail("a script kind with a flow input gives its action as code, and only such a kind does".to_owned())),
            }
        }
        "animation" => {
            let wants = |ty: PinType| desc.outputs.iter().any(|p| p.ty == ty);
            for (key, ty) in [("motion", PinType::Motion), ("condition", PinType::Bool)] {
                if step.contains_key(key) != wants(ty) {
                    return Err(fail(format!("an animation states kind gives a {key} when it has a {} output, and only then", ty.label())));
                }
            }
            step.values().try_for_each(|v| check_json(desc, v, 0)).map_err(&fail)?;
        }
        _ => {
            let task = desc.inputs.iter().any(|p| p.ty == PinType::Behaviour);
            let data = desc.outputs.iter().any(|p| p.ty != PinType::Behaviour);
            if step.contains_key("task") != task || step.contains_key("data") != data {
                return Err(fail("a behaviour tree kind gives a task when it has a Parent input, and data when it has outputs".to_owned()));
            }
            if task && desc.inputs.iter().filter(|p| p.ty == PinType::Behaviour).map(|p| p.name.as_str()).ne(["parent"]) {
                return Err(fail("a behaviour tree task has one Behaviour input, parent".to_owned()));
            }
            if desc.outputs.iter().any(|p| p.ty == PinType::Behaviour) {
                return Err(fail("a plugin's behaviour tree kind has no children".to_owned()));
            }
            if let Some(data) = step.get("data") {
                // Its outputs are what its value gives, by the names the tree reads them by.
                let gives = data.as_object().and_then(|m| m.keys().next()).map_or(&[][..], |k| data_outputs(k));
                if let Some(pin) = desc.outputs.iter().find(|p| !gives.contains(&p.name.as_str())) {
                    return Err(fail(format!("its data gives {}, not {}", gives.join(" and "), pin.name)));
                }
            }
            step.values().try_for_each(|v| check_json(desc, v, 0)).map_err(&fail)?;
        }
    }
    Ok(())
}

/// The outputs a behaviour tree data step gives, by its kind.
fn data_outputs(kind: &str) -> &'static [&'static str] {
    match kind {
        "distance" => &["distance"],
        "compare" | "and" | "or" | "not" => &["result"],
        "positionOf" => &["position", "found"],
        "thisObject" => &["object", "position"],
        _ => &[],
    }
}

/// Checks the node kinds a manifest describes, all together.
pub(crate) fn check_all(nodes: &[NodeDesc]) -> Result<(), String> {
    if nodes.len() > MAX_NODES {
        return Err(format!("a plugin adds at most {MAX_NODES} node kinds"));
    }
    for (i, node) in nodes.iter().enumerate() {
        node.check()?;
        if nodes[..i].iter().any(|n| n.name == node.name) {
            return Err(format!("node {:?} is listed twice", node.name));
        }
    }
    Ok(())
}

/// Registers `kinds`, made from the plugin `plugin`'s descriptions, into `base`'s domain, with the
/// plugin's id as their owner, in place of what the plugin registered there before
/// (`bayleaf_graph::replace`): a plugin read again brings its kinds as they are now. `compile` is
/// the domain's compile step for them.
pub fn register(base: &Catalog, plugin: &str, kinds: Vec<NodeDef>, compile: Option<&'static (dyn std::any::Any + Send + Sync)>) -> Result<(), String> {
    crate::manifest::check_id(plugin)?;
    let kinds: &'static [NodeDef] = kinds_slice(plugin, base.domain, kinds);
    bayleaf_graph::replace(base, KindSet { domain: base.domain, owner: intern(plugin), kinds, compile })
}

/// The kinds as one slice for the rest of the program, made once for each list of kinds.
fn kinds_slice(plugin: &str, domain: &str, kinds: Vec<NodeDef>) -> &'static [NodeDef] {
    type Made = Vec<(String, String, Vec<&'static str>, &'static [NodeDef])>;
    static MADE: Mutex<Made> = Mutex::new(Vec::new());
    let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
    // Equal descriptions give equal kinds (see `NodeDesc::def`), so a list of the same ids from
    // the same descriptions is the same list.
    let ids: Vec<&'static str> = kinds.iter().map(|k| k.kind).collect();
    let same = |found: &&'static [NodeDef]| found.len() == kinds.len() && found.iter().zip(&kinds).all(|(a, b)| a.kind == b.kind && same_def(a, b));
    if let Some((_, _, _, found)) = made.iter().find(|(p, d, i, found)| p == plugin && d == domain && *i == ids && same(found)) {
        return found;
    }
    let slice: &'static [NodeDef] = Box::leak(kinds.into_boxed_slice());
    made.push((plugin.to_owned(), domain.to_owned(), ids, slice));
    slice
}

/// Whether two kinds made from descriptions are the same: made from the same description, their
/// parts are the same slices.
fn same_def(a: &NodeDef, b: &NodeDef) -> bool {
    a.label == b.label
        && a.version == b.version
        && std::ptr::eq(a.inputs, b.inputs)
        && std::ptr::eq(a.outputs, b.outputs)
        && std::ptr::eq(a.settings, b.settings)
        && std::ptr::eq(a.search, b.search)
        && a.description == b.description
        && a.category == b.category
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Compile, NodeDesc, check_compile, places};

    fn wave() -> NodeDesc {
        serde_json::from_value(json!({
            "domain": "material", "name": "wave", "label": "Wave", "category": "Patterns",
            "inputs": [{"name": "position", "label": "Position", "type": "vec3"}, {"name": "scale", "label": "Scale", "type": "float", "default": 2}],
            "outputs": [{"name": "value", "label": "Value", "type": "float"}],
            "settings": [{"name": "rate", "label": "Rate", "type": "number", "default": 1, "min": 0, "max": 10, "unit": "/s"},
                         {"name": "shape", "label": "Shape", "type": "choice", "choices": ["Sine", "Square"], "default": "Square"}],
            "search": ["ripple"]
        }))
        .unwrap()
    }

    #[test]
    fn a_kind_described_as_data_becomes_a_graph_kind_named_after_its_plugin() {
        let desc = wave();
        desc.check().unwrap();
        let def = desc.def("test.waves").unwrap();
        assert_eq!(def.kind, "test.waves.wave");
        assert!(def.matches("ripple"));
        assert_eq!(def.setting("shape").map(|s| s.default_value()), Some(json!("Square")), "a choice's default goes first");
        assert!(std::ptr::eq(def.inputs, desc.def("test.waves").unwrap().inputs), "made once for each description");
        for (path, bad) in [
            ("domain", json!("sound")),
            ("name", json!("Wave")),
            ("inputs", json!([{"name": "a", "label": "A", "type": "motion"}])),
            ("inputs", json!([{"name": "a", "label": "A", "type": "float", "default": "x"}])),
            ("settings", json!([{"name": "rate", "label": "Rate", "type": "number", "default": 20, "min": 0, "max": 10}])),
            ("settings", json!([{"name": "shape", "label": "Shape", "type": "choice"}])),
        ] {
            let mut value = serde_json::to_value(&desc).unwrap();
            value[path] = bad.clone();
            let desc: NodeDesc = serde_json::from_value(value).unwrap();
            assert!(desc.check().is_err(), "{path}: {bad}");
        }
    }

    #[test]
    fn compile_steps_give_every_output_and_keep_their_code_to_the_node() {
        let desc = wave();
        let good = Compile::material().value("value", "sin(({in:position}).x * {in:scale} + {time} * {setting:rate})");
        check_compile(&desc, &good.to_json()).unwrap();
        for bad in [
            Compile::material(),
            Compile::script().value("value", "(f32.const 1)"),
            Compile::material().value("value", "1.0; } fn evil() { return 2.0"),
            Compile::material().value("value", "{in:nothing}"),
            Compile::material().value("value", "(1.0"),
            Compile::material().value("value", "1.0").value("other", "2.0"),
            Compile::material().value("value", "{setting:rate.x}"),
        ] {
            assert!(check_compile(&desc, &bad.to_json()).is_err(), "{:?}", bad.to_json());
        }
        let mut script = desc.clone();
        script.domain = "script".to_owned();
        script.inputs[0].ty = bayleaf_graph::PinType::Vec3;
        check_compile(&script, &Compile::script().value("value", "(f32.mul {in:position.x} {in:scale})").to_json()).unwrap();
        for bad in ["(f32.const 1) ;; comment", "(module)", "(import \"a\" \"b\")", "(func $f)", "(f32.mul {in:position} (f32.const 2))"] {
            assert!(check_compile(&script, &Compile::script().value("value", bad).to_json()).is_err(), "{bad}");
        }
        assert!(places("{in:a}{setting:b.y}{time}").is_ok() && places("{wat}").is_err() && places("{in:a").is_err());
    }

    #[test]
    fn a_node_made_at_an_older_version_of_a_plugin_kind_is_upgraded_by_its_description_when_read() {
        let mut desc = wave();
        desc.version = 3;
        desc.upgrades = serde_json::from_value(json!([
            {"to": 2, "rename": {"speed": "pace"}},
            {"to": 3, "rename": {"pace": "rate"}, "scale": {"rate": 0.5}, "replace": {"shape": {"Square wave": "Square"}}, "fill": {"scale": 4}}
        ]))
        .unwrap();
        desc.check().unwrap();
        let def = desc.def("test.upgrades").unwrap();
        static BASE: bayleaf_graph::Catalog = bayleaf_graph::Catalog {
            domain: "upgrades",
            label: "Upgrades",
            extension: "bupgrades",
            nodes: std::borrow::Cow::Borrowed(&[]),
            added: std::borrow::Cow::Borrowed(&[]),
            converts: false,
            starter: &[],
            variant: bayleaf_graph::no_variant,
            upgrade: bayleaf_graph::no_upgrade,
            fractional: &[],
        };
        super::register(&BASE, "test.upgrades", vec![def], None).unwrap();
        let catalog = bayleaf_graph::registered(&BASE);
        let mut graph = bayleaf_graph::Graph::empty(catalog);
        let id = graph.add_node(catalog, "test.upgrades.wave", [0.0, 0.0]).unwrap();
        let saved = graph.to_json();
        // As version 1 kept it: the rate as speed, the shape by its old name, no scale.
        let old = saved.replace("\"version\": 3", "\"values\": { \"speed\": 4.0, \"shape\": \"Square wave\" }");
        assert_ne!(old, saved, "{saved}");
        let read = bayleaf_graph::Graph::from_json(&old, catalog).unwrap();
        let node = read.node(id).unwrap();
        assert_eq!(node.version, 3);
        assert_eq!((node.values.get("rate"), node.values.get("shape"), node.values.get("scale")), (Some(&json!(2.0)), Some(&json!("Square")), Some(&json!(4))));
        assert!(!node.values.contains_key("speed") && !node.values.contains_key("pace"), "{:?}", node.values);
        // From version 2 only the last step runs.
        let middle = saved.replace("\"version\": 3", "\"version\": 2, \"values\": { \"pace\": 1.0 }");
        let read = bayleaf_graph::Graph::from_json(&middle, catalog).unwrap();
        assert_eq!(read.node(id).unwrap().values.get("rate"), Some(&json!(0.5)));
        // Steps that do not fit the kind are refused when the manifest is read.
        for bad in [
            json!([{"to": 1, "remove": ["rate"]}]),
            json!([{"to": 4, "remove": ["rate"]}]),
            json!([{"to": 3}]),
            json!([{"to": 3, "rename": {"rate": "nothing"}}]),
            json!([{"to": 3, "remove": ["x"]}, {"to": 2, "remove": ["y"]}]),
            json!([{"to": 3, "set": {"rate": "x".repeat(5000)}}]),
        ] {
            let mut bad_desc = desc.clone();
            match serde_json::from_value(bad.clone()) {
                Ok(upgrades) => bad_desc.upgrades = upgrades,
                Err(_) => continue,
            }
            assert!(bad_desc.check().is_err(), "{bad}");
        }
    }
}

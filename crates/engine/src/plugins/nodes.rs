//! A project's plugins' graph nodes (`docs/plugins.md`, "The node framework").
//!
//! Each plugin the project lists registers its node kinds, from its manifest, into their domains
//! with its id as their owner (`bayleaf_plugin_api::nodes::register`), whether it runs or not, so
//! graphs with its nodes always open; a plugin that is off, failed or gone keeps its nodes,
//! reported ([`node_off`]), and cannot add more. Kinds of a plugin the project does not list are
//! not offered.
//!
//! How a kind compiles is the step its code gave when it was loaded (`Compile`, the domain's own
//! code with places for the node's inputs and settings). The domains' compilers find it through the
//! steps here ([`SCRIPT`], [`MATERIAL`], [`ANIMATION`], [`BEHAVIOUR`]), which fill the places in; a
//! node of a plugin that does not run does not compile, saying why. No plugin code runs while a
//! graph compiles, so a plugin's nodes compile the same isolated and built in.

use std::collections::BTreeMap;
use std::sync::{PoisonError, RwLock};

use bayleaf_graph::{Catalog, NodeDef, PinType, Problem};
use bayleaf_plugin_api::nodes::{NodeDesc, Place, SettingType, places};
use serde_json::Value;

use super::Run;
use crate::Session;

/// Each running plugin's node kinds' compile steps, by kind: the kind's description and its step
/// (`{domain, step}`, as `Compile::to_json` gives it).
static STEPS: RwLock<BTreeMap<String, (NodeDesc, Value)>> = RwLock::new(BTreeMap::new());

/// Each domain's own catalog, which plugin kinds are registered into.
fn base(domain: &str) -> Option<&'static Catalog> {
    match domain {
        "material" => Some(&bayleaf_render::material::CATALOG),
        "script" => Some(&bayleaf_script::visual::CATALOG),
        "animation" => Some(&bayleaf_animation::states::CATALOG),
        "behaviour" => Some(&bayleaf_behaviour::CATALOG),
        _ => None,
    }
}

/// The compile step plugin kinds register with in `domain`.
fn step_for(domain: &str) -> Option<&'static (dyn std::any::Any + Send + Sync)> {
    match domain {
        "material" => Some(&MATERIAL),
        "script" => Some(&SCRIPT),
        "animation" => Some(&ANIMATION),
        "behaviour" => Some(&BEHAVIOUR),
        _ => None,
    }
}

/// Registers the node kinds of every plugin the project lists, and keeps the compile steps of
/// those that run (only theirs: a plugin of another project, or one turned off, compiles nothing).
/// Says why a plugin's kinds could not be registered as its failure.
pub(crate) fn register(session: &mut Session) {
    crate::graph_cmds::register_kinds();
    let mut steps = BTreeMap::new();
    let registered = bayleaf_graph::kinds::sets();
    for plugin in &mut session.plugins.loaded {
        let Ok(manifest) = &plugin.manifest else { continue };
        let mut failure = None;
        for domain in bayleaf_plugin_api::nodes::DOMAINS {
            let Some(base) = base(domain) else { continue };
            let defs: Option<Vec<NodeDef>> = manifest.nodes.iter().filter(|n| n.domain == domain).map(|n| n.def(&manifest.id)).collect();
            let Some(defs) = defs else {
                failure = Some(format!("a node kind of its {domain} graphs does not read"));
                continue;
            };
            let before = registered.iter().any(|s| s.domain == domain && s.owner == manifest.id);
            if defs.is_empty() && !before {
                continue;
            }
            if let Err(why) = bayleaf_plugin_api::nodes::register(base, &manifest.id, defs, step_for(domain)) {
                failure = Some(why);
            }
        }
        if let (Some(why), true) = (failure, plugin.entry.on) {
            plugin.run = Run::Failed(format!("its node kinds cannot be added: {why}"));
            continue;
        }
        if !plugin.running() {
            continue;
        }
        for (name, compile) in &plugin.parts.nodes {
            if let Some(desc) = manifest.nodes.iter().find(|n| n.name == *name) {
                steps.insert(desc.kind(&manifest.id), (desc.clone(), compile.clone()));
            }
        }
    }
    *STEPS.write().unwrap_or_else(PoisonError::into_inner) = steps;
}

/// Checks that the code described as `described` gives a compile step for each node kind the
/// manifest describes, and for no other, each fitting its kind.
pub(crate) fn matches(manifest: &bayleaf_plugin_api::manifest::Manifest, described: &Value) -> Result<(), String> {
    let given = described["nodes"].as_array().map_or(&[][..], Vec::as_slice);
    for node in given {
        let name = node["name"].as_str().unwrap_or_default();
        let desc =
            manifest.nodes.iter().find(|n| n.name == name).ok_or_else(|| format!("its code compiles a node kind {name:?} its manifest does not describe"))?;
        bayleaf_plugin_api::nodes::check_compile(desc, &node["compile"])?;
    }
    if let Some(missing) = manifest.nodes.iter().find(|n| !given.iter().any(|g| g["name"] == n.name.as_str())) {
        return Err(format!("its manifest describes the node kind {}, which its code does not compile", missing.name));
    }
    Ok(())
}

/// The plugin a kind belongs to, when a plugin added it: its owner, by its id's dot.
fn owner(catalog: &Catalog, kind: &str) -> Option<&'static str> {
    catalog.owner(kind).filter(|o| o.contains('.'))
}

/// Why a node of `kind` does nothing in the open project, when a plugin added it and does not run
/// here: the project does not list it, has it off, or it failed.
pub fn node_off(session: &Session, catalog: &Catalog, kind: &str) -> Option<String> {
    let owner = owner(catalog, kind)?;
    let label = catalog.get(kind).map_or(kind, |d| d.label);
    match session.plugins.get(owner) {
        None => Some(format!("{label} is a node of the plugin {owner}, which this project does not have; kept as it is, it does nothing")),
        Some(p) if !p.entry.on => Some(format!(
            "{label} needs the plugin {}, which this project has turned off; kept as it is, it does nothing until it is on again (Project Settings > Modules)",
            p.name()
        )),
        Some(p) => p.failure().map(|why| format!("{label} needs the plugin {}, which does not run: {why}", p.name())),
    }
}

/// Whether the open project lists the plugin that added `kind` (always true for other kinds): a
/// kind of a plugin it does not list is not offered at all.
pub fn listed(session: &Session, catalog: &Catalog, kind: &str) -> bool {
    owner(catalog, kind).is_none_or(|owner| session.plugins.get(owner).is_some())
}

/// What `graph.catalog` says of a plugin's kinds: which plugin added each (in place of a module),
/// and each kind of a plugin that does not run here marked off; kinds of plugins the project does
/// not list are left out.
pub(crate) fn describe(session: &Session, catalog: &Catalog, out: &mut Value) {
    let Some(nodes) = out["nodes"].as_array_mut() else { return };
    nodes.retain(|node| listed(session, catalog, node["kind"].as_str().unwrap_or_default()));
    for node in nodes {
        let kind = node["kind"].as_str().unwrap_or_default().to_owned();
        let Some(owner) = owner(catalog, &kind) else { continue };
        if let Some(map) = node.as_object_mut() {
            map.remove("module");
        }
        node["plugin"] = Value::from(owner);
        if node_off(session, catalog, &kind).is_some() {
            node["off"] = Value::from(owner);
        }
    }
}

/// A kind's description and compile step, or why its node does not compile.
fn step(node: u32, kind: &str) -> Result<(NodeDesc, Value), Problem> {
    let steps = STEPS.read().unwrap_or_else(PoisonError::into_inner);
    let (desc, compile) =
        steps.get(kind).ok_or_else(|| Problem::on(node, format!("{kind} is a node of a plugin that does not run, so it does not compile")))?;
    Ok((desc.clone(), compile["step"].clone()))
}

/// The value a node keeps for a setting, else the setting's default.
fn setting_value(def: Option<&NodeDef>, kept: Option<&Value>, name: &str) -> Value {
    kept.cloned().unwrap_or_else(|| def.and_then(|d| d.setting(name)).map(|s| s.default_value()).unwrap_or(Value::Null))
}

/// A setting's value as a number: a number itself, one part of a vector or colour, or a choice's
/// place in the manifest's list.
fn setting_number(desc: &NodeDesc, value: &Value, name: &str, part: Option<char>) -> f64 {
    let index = |c: char| match c {
        'y' => 1,
        'z' => 2,
        _ => 0,
    };
    match (desc.settings.iter().find(|s| s.name == name), part) {
        (Some(s), _) if s.kind == SettingType::Choice => s.choices.iter().position(|c| Some(c.as_str()) == value.as_str()).unwrap_or(0) as f64,
        (_, Some(c)) => value.get(index(c)).and_then(Value::as_f64).unwrap_or(0.0),
        _ => value.as_f64().unwrap_or(0.0),
    }
    .clamp(f64::from(f32::MIN), f64::from(f32::MAX))
}

/// A setting's value as text, for the text a step gives (a clip's name, a value's).
fn setting_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// `code` with its settings filled in as text; an input there is refused.
fn text_of(c_setting: &dyn Fn(&str) -> Value, node: u32, code: &str) -> Result<String, Problem> {
    let mut out = String::new();
    for piece in places(code).map_err(|e| Problem::on(node, e))? {
        match piece {
            Ok(text) => out.push_str(&text),
            Err(Place::Setting(name, _)) => out.push_str(&setting_text(&c_setting(&name))),
            Err(_) => return Err(Problem::on(node, format!("{code:?} names text; only settings fill it in"))),
        }
    }
    Ok(out)
}

/// The one input `code` is, when it is exactly `{in:pin}`.
fn whole_input(code: &str) -> Option<String> {
    match places(code).ok()?.as_slice() {
        [Ok(before), Err(Place::Input(name, None)), Ok(after)] if before.is_empty() && after.is_empty() => Some(name.clone()),
        _ => None,
    }
}

/// The one setting `code` is, when it is exactly `{setting:name}`.
fn whole_setting(code: &str) -> Option<String> {
    match places(code).ok()?.as_slice() {
        [Ok(before), Err(Place::Setting(name, None)), Ok(after)] if before.is_empty() && after.is_empty() => Some(name.clone()),
        _ => None,
    }
}

// Visual scripts.

use bayleaf_script::visual::{Expr as ScriptExpr, KindCompiler as ScriptCompiler, KindStep as ScriptStep};

/// How plugin kinds compile in visual scripts.
pub(crate) static SCRIPT: ScriptStep = ScriptStep { value: Some(script_value), action: Some(script_action) };

/// `code` with its places filled in as WebAssembly text.
fn script_code(c: &mut ScriptCompiler<'_, '_>, desc: &NodeDesc, node: u32, code: &str) -> Result<String, Problem> {
    let def = bayleaf_script::visual::catalog().get(c.kind(node)).copied();
    let mut out = String::new();
    for piece in places(code).map_err(|e| Problem::on(node, e))? {
        match piece {
            Ok(text) => out.push_str(&text),
            Err(Place::Input(name, part)) => {
                let ty = desc.inputs.iter().find(|p| p.name == name).map_or(PinType::Float, |p| p.ty);
                let filled = match ty {
                    PinType::Int => c.whole(node, &name)?,
                    PinType::Bool => c.truth(node, &name)?,
                    PinType::Object => c.object(node, &name)?,
                    PinType::Vec3 | PinType::Color => {
                        let parts = c.vector(node, &name)?;
                        let [x, y, z] = parts;
                        match part {
                            Some('y') => y,
                            Some('z') => z,
                            _ => x,
                        }
                    }
                    _ => c.number(node, &name)?,
                };
                out.push_str(&filled);
            }
            Err(Place::Setting(name, part)) => {
                let value = setting_value(def.as_ref(), c.setting(node, &name), &name);
                let number = setting_number(desc, &value, &name, part);
                let choice = desc.settings.iter().any(|s| s.name == name && s.kind == SettingType::Choice);
                out.push_str(&if choice { format!("(i32.const {})", number as i32) } else { format!("(f32.const {})", number as f32) });
            }
            Err(Place::Time) => return Err(Problem::on(node, "{time} is for materials")),
        }
    }
    Ok(out)
}

fn script_value(c: &mut ScriptCompiler<'_, '_>, node: u32, pin: &str) -> Result<ScriptExpr, Problem> {
    let kind = c.kind(node).to_owned();
    let (desc, step) = step(node, &kind)?;
    let ty = desc.outputs.iter().find(|p| p.name == pin).map(|p| p.ty).ok_or_else(|| Problem::on(node, format!("{kind} has no output {pin}")))?;
    let code = &step["values"][pin];
    let text = |c: &mut ScriptCompiler<'_, '_>, code: &Value| script_code(c, &desc, node, code.as_str().unwrap_or_default());
    Ok(match ty {
        PinType::Int => ScriptExpr::Whole(text(c, code)?),
        PinType::Bool => ScriptExpr::Bool(text(c, code)?),
        PinType::Object => ScriptExpr::Object(text(c, code)?),
        PinType::Vec3 | PinType::Color => ScriptExpr::Vector([text(c, &code[0])?, text(c, &code[1])?, text(c, &code[2])?]),
        _ => ScriptExpr::Number(text(c, code)?),
    })
}

fn script_action(c: &mut ScriptCompiler<'_, '_>, node: u32) -> Result<String, Problem> {
    let kind = c.kind(node).to_owned();
    let (desc, step) = step(node, &kind)?;
    let code = step["action"].as_str().ok_or_else(|| Problem::on(node, format!("{kind} is not an action")))?;
    script_code(c, &desc, node, code)
}

// Materials.

use bayleaf_render::material::{Expr as MaterialExpr, KindCompiler as MaterialCompiler, KindStep as MaterialStep};

/// How plugin kinds compile in materials.
pub(crate) static MATERIAL: MaterialStep = MaterialStep { value: material_value };

/// A WGSL `f32` literal.
fn wgsl(value: f64) -> String {
    let text = format!("{:?}", value as f32);
    let text = if text.contains(['.', 'e']) { text } else { format!("{text}.0") };
    if value < 0.0 { format!("({text}f)") } else { format!("{text}f") }
}

fn material_value(c: &mut MaterialCompiler<'_, '_>, node: u32, pin: &str) -> Result<MaterialExpr, Problem> {
    let kind = c.kind(node).to_owned();
    let (desc, step) = step(node, &kind)?;
    let def = bayleaf_render::material::catalog().get(&kind).copied();
    let ty = desc.outputs.iter().find(|p| p.name == pin).map(|p| p.ty).ok_or_else(|| Problem::on(node, format!("{kind} has no output {pin}")))?;
    let code = step["values"][pin].as_str().unwrap_or_default().to_owned();
    let mut out = String::new();
    for piece in places(&code).map_err(|e| Problem::on(node, e))? {
        match piece {
            Ok(text) => out.push_str(&text),
            Err(Place::Input(name, part)) => {
                let vector = desc.inputs.iter().any(|p| p.name == name && matches!(p.ty, PinType::Vec3 | PinType::Color));
                let filled = if vector { c.vector(node, &name)? } else { c.number(node, &name)? };
                out.push_str(&match part {
                    Some(part) => format!("({filled}).{part}"),
                    None => format!("({filled})"),
                });
            }
            Err(Place::Setting(name, part)) => {
                let value = setting_value(def.as_ref(), c.setting(node, &name), &name);
                let vector = desc.settings.iter().any(|s| s.name == name && matches!(s.kind, SettingType::Vector | SettingType::Color));
                out.push_str(&if vector && part.is_none() {
                    let parts: Vec<String> = ['x', 'y', 'z'].iter().map(|p| wgsl(setting_number(&desc, &value, &name, Some(*p)))).collect();
                    format!("vec3<f32>({})", parts.join(", "))
                } else {
                    wgsl(setting_number(&desc, &value, &name, part))
                });
            }
            Err(Place::Time) => out.push_str(&c.time()),
        }
    }
    let code = format!("({out})");
    Ok(if matches!(ty, PinType::Vec3 | PinType::Color) { MaterialExpr::Vector(code) } else { MaterialExpr::Number(code) })
}

// Animation states.

use bayleaf_animation::Number;
use bayleaf_animation::states::{Amount, Condition, KindCompiler as StatesCompiler, KindStep as StatesStep, Test};

/// How plugin kinds compile in animation states.
pub(crate) static ANIMATION: StatesStep = StatesStep { motion: Some(motion), condition: Some(condition) };

/// Deepest a step's motions and conditions nest.
const MAX_DEPTH: usize = 32;

fn states_setting(c: &StatesCompiler<'_, '_>, node: u32, name: &str) -> Value {
    let def = bayleaf_animation::states::catalog().get(c.kind(node)).copied();
    setting_value(def.as_ref(), c.setting(node, name), name)
}

/// A number a motion reads: a number, `{in:pin}` (a number parameter linked in, else the value
/// set) or `{setting:name}`.
fn states_number(c: &mut StatesCompiler<'_, '_>, desc: &NodeDesc, node: u32, value: &Value) -> Result<Number, Problem> {
    if let Some(n) = value.as_f64() {
        return Ok(Number::Value(n as f32));
    }
    let code = value.as_str().unwrap_or_default();
    if let Some(pin) = whole_input(code) {
        let default = desc.inputs.iter().find(|p| p.name == pin).and_then(|p| p.default.as_ref()).and_then(Value::as_f64).unwrap_or(0.0);
        return Ok(c.number(node, &pin, default as f32));
    }
    if let Some(name) = whole_setting(code) {
        return Ok(Number::Value(setting_number(desc, &states_setting(c, node, &name), &name, None) as f32));
    }
    Err(Problem::on(node, format!("{value} is not a number, {{in:pin}} or {{setting:name}}")))
}

fn motion_of(c: &mut StatesCompiler<'_, '_>, desc: &NodeDesc, node: u32, value: &Value, depth: usize) -> Result<bayleaf_animation::Motion, Problem> {
    use bayleaf_animation::Motion;
    if depth > MAX_DEPTH {
        return Err(Problem::on(node, "its motion nests too deep"));
    }
    if let Some(pin) = value.as_str().and_then(whole_input) {
        return Ok(c.motion(node, &pin));
    }
    let map = value.as_object().ok_or_else(|| Problem::on(node, format!("{value} is not a motion")))?;
    if let Some(clip) = map.get("clip") {
        let setting = |name: &str| states_setting(c, node, name);
        let clip = text_of(&setting, node, clip.as_str().unwrap_or_default())?;
        let speed = match map.get("speed") {
            Some(speed) => match states_number(c, desc, node, speed)? {
                Number::Value(v) => v,
                Number::Parameter(_) => return Err(Problem::on(node, "a clip's speed is a number or a setting, not a parameter")),
            },
            None => 1.0,
        };
        return Ok(Motion::Clip {
            clip,
            speed: if speed.is_finite() { speed.clamp(0.0, 10.0) } else { 1.0 },
            looping: map.get("looping").and_then(Value::as_bool).unwrap_or(true),
        });
    }
    if let Some(items) = map.get("mix").and_then(Value::as_array) {
        let mut mixed = Vec::new();
        for item in items {
            let at = item[1].as_f64().unwrap_or(0.0) as f32;
            mixed.push((motion_of(c, desc, node, &item[0], depth + 1)?, at));
        }
        let by = states_number(c, desc, node, map.get("by").unwrap_or(&Value::from(0.0)))?;
        return Ok(Motion::Mix { items: mixed, by });
    }
    if let Some(layer) = map.get("layer") {
        let base = motion_of(c, desc, node, &layer["base"], depth + 1)?;
        let top = motion_of(c, desc, node, &layer["top"], depth + 1)?;
        let setting = |name: &str| states_setting(c, node, name);
        let joint = text_of(&setting, node, layer["joint"].as_str().unwrap_or_default())?;
        let weight = states_number(c, desc, node, layer.get("weight").unwrap_or(&Value::from(1.0)))?;
        return Ok(Motion::Layer { base: Box::new(base), top: Box::new(top), joint, weight });
    }
    Err(Problem::on(node, format!("{value} is not a motion: a clip, a mix or a layer")))
}

fn amount_of(c: &mut StatesCompiler<'_, '_>, desc: &NodeDesc, node: u32, value: &Value) -> Result<Amount, Problem> {
    if let Some(n) = value.as_f64() {
        return Ok(Amount::Value(n as f32));
    }
    let code = value.as_str().unwrap_or_default();
    match code {
        "seconds" => return Ok(Amount::Seconds),
        "runs" => return Ok(Amount::Runs),
        _ => {}
    }
    if let Some(pin) = whole_input(code) {
        return Ok(c.amount(node, &pin));
    }
    if let Some(name) = whole_setting(code) {
        return Ok(Amount::Value(setting_number(desc, &states_setting(c, node, &name), &name, None) as f32));
    }
    Err(Problem::on(node, format!("{value} is not an amount: a number, seconds, runs, {{in:pin}} or {{setting:name}}")))
}

fn condition_of(c: &mut StatesCompiler<'_, '_>, desc: &NodeDesc, node: u32, value: &Value, depth: usize) -> Result<Condition, Problem> {
    if depth > MAX_DEPTH {
        return Err(Problem::on(node, "its condition nests too deep"));
    }
    if let Some(b) = value.as_bool() {
        return Ok(Condition::Value(b));
    }
    if let Some(pin) = value.as_str().and_then(whole_input) {
        let default = desc.inputs.iter().find(|p| p.name == pin).and_then(|p| p.default.as_ref()).and_then(Value::as_bool).unwrap_or(false);
        return Ok(c.condition(node, &pin, default));
    }
    let map = value.as_object().ok_or_else(|| Problem::on(node, format!("{value} is not a condition")))?;
    let pair = |c: &mut StatesCompiler<'_, '_>, v: &Value| -> Result<(Condition, Condition), Problem> {
        Ok((condition_of(c, desc, node, &v[0], depth + 1)?, condition_of(c, desc, node, &v[1], depth + 1)?))
    };
    if let Some(v) = map.get("compare") {
        let test = match v[1].as_str().unwrap_or_default() {
            "Less" => Test::Less,
            "At Least" => Test::AtLeast,
            "At Most" => Test::AtMost,
            "Equal" => Test::Equal,
            "Not Equal" => Test::NotEqual,
            _ => Test::Greater,
        };
        return Ok(Condition::Compare(amount_of(c, desc, node, &v[0])?, test, amount_of(c, desc, node, &v[2])?));
    }
    if let Some(v) = map.get("and") {
        let (a, b) = pair(c, v)?;
        return Ok(Condition::And(Box::new(a), Box::new(b)));
    }
    if let Some(v) = map.get("or") {
        let (a, b) = pair(c, v)?;
        return Ok(Condition::Or(Box::new(a), Box::new(b)));
    }
    if let Some(v) = map.get("not") {
        return Ok(Condition::Not(Box::new(condition_of(c, desc, node, v, depth + 1)?)));
    }
    Err(Problem::on(node, format!("{value} is not a condition")))
}

fn motion(c: &mut StatesCompiler<'_, '_>, node: u32) -> Result<bayleaf_animation::Motion, Problem> {
    let kind = c.kind(node).to_owned();
    let (desc, step) = step(node, &kind)?;
    let motion = step.get("motion").ok_or_else(|| Problem::on(node, format!("{} gives no motion", desc.label)))?;
    motion_of(c, &desc, node, motion, 0)
}

fn condition(c: &mut StatesCompiler<'_, '_>, node: u32) -> Result<Condition, Problem> {
    let kind = c.kind(node).to_owned();
    let (desc, step) = step(node, &kind)?;
    let condition = step.get("condition").ok_or_else(|| Problem::on(node, format!("{} gives no condition", desc.label)))?;
    condition_of(c, &desc, node, condition, 0)
}

// Behaviour trees.

use bayleaf_behaviour::{Data, Expr as TreeExpr, Kind as TreeKind, KindCompiler as TreeCompiler, KindStep as TreeStep, Test as TreeTest, Val};

/// How plugin kinds compile in behaviour trees.
pub(crate) static BEHAVIOUR: TreeStep = TreeStep { task: Some(task), data: Some(data) };

fn tree_setting(c: &TreeCompiler<'_, '_>, node: u32, name: &str) -> Value {
    let def = bayleaf_behaviour::catalog::registered().get(c.kind(node)).copied();
    setting_value(def.as_ref(), c.setting(node, name), name)
}

/// What a value in a task or data step reads: `{in:pin}`, `{setting:name}`, a number, true or
/// false, text, or data nested.
fn tree_value(c: &mut TreeCompiler<'_, '_>, desc: &NodeDesc, node: u32, value: Option<&Value>, depth: usize) -> Result<TreeExpr, Problem> {
    let Some(value) = value else { return Ok(TreeExpr::Unset) };
    Ok(match value {
        Value::Null => TreeExpr::Unset,
        Value::Bool(b) => TreeExpr::Const(Val::Bool(*b)),
        Value::Number(n) => TreeExpr::Const(Val::Number(n.as_f64().unwrap_or(0.0))),
        Value::String(code) => {
            if let Some(pin) = whole_input(code) {
                c.input(node, &pin)
            } else if let Some(name) = whole_setting(code) {
                let setting = tree_setting(c, node, &name);
                let kind = desc.settings.iter().find(|s| s.name == name).map(|s| s.kind);
                TreeExpr::Const(match kind {
                    Some(SettingType::Number | SettingType::Choice) if setting.is_number() => Val::Number(setting.as_f64().unwrap_or(0.0)),
                    Some(SettingType::Vector | SettingType::Color) => Val::Vector(bayleaf_graph::as_triple(&setting).unwrap_or([0.0; 3])),
                    _ => Val::Text(setting_text(&setting).into()),
                })
            } else {
                let setting = |name: &str| tree_setting(c, node, name);
                TreeExpr::Const(Val::Text(text_of(&setting, node, code)?.into()))
            }
        }
        Value::Object(_) => {
            let (data, pin) = data_of(c, desc, node, value, depth + 1)?;
            c.computed(node, data, pin)
        }
        Value::Array(_) => return Err(Problem::on(node, format!("{value} is not a value"))),
    })
}

/// A data step and the output its value is read at.
fn data_of(c: &mut TreeCompiler<'_, '_>, desc: &NodeDesc, node: u32, value: &Value, depth: usize) -> Result<(Data, &'static str), Problem> {
    if depth > MAX_DEPTH {
        return Err(Problem::on(node, "its data nests too deep"));
    }
    let map = value.as_object().ok_or_else(|| Problem::on(node, format!("{value} is not data")))?;
    let mut read = |v: &Value| tree_value(c, desc, node, Some(v), depth);
    if let Some(v) = map.get("distance") {
        return Ok((Data::Distance(read(&v[0])?, read(&v[1])?), "distance"));
    }
    if let Some(v) = map.get("compare") {
        let test = match v[1].as_str().unwrap_or_default() {
            "Less" => TreeTest::Less,
            "At Least" => TreeTest::AtLeast,
            "At Most" => TreeTest::AtMost,
            "Equal" => TreeTest::Equal,
            "Not Equal" => TreeTest::NotEqual,
            _ => TreeTest::Greater,
        };
        return Ok((Data::Compare(read(&v[0])?, test, read(&v[2])?), "result"));
    }
    if let Some(v) = map.get("and") {
        return Ok((Data::And(read(&v[0])?, read(&v[1])?), "result"));
    }
    if let Some(v) = map.get("or") {
        return Ok((Data::Or(read(&v[0])?, read(&v[1])?), "result"));
    }
    if let Some(v) = map.get("not") {
        return Ok((Data::Not(read(v)?), "result"));
    }
    if let Some(v) = map.get("positionOf") {
        return Ok((Data::PositionOf(read(v)?), "position"));
    }
    if let Some(v) = map.get("thisObject") {
        return Ok((Data::ThisObject, if v == "position" { "position" } else { "object" }));
    }
    Err(Problem::on(node, format!("{value} is not data: distance, compare, and, or, not, positionOf or thisObject")))
}

fn task(c: &mut TreeCompiler<'_, '_>, node: u32) -> Result<TreeKind, Problem> {
    let kind = c.kind(node).to_owned();
    let (desc, step) = step(node, &kind)?;
    let task = step.get("task").and_then(Value::as_object).ok_or_else(|| Problem::on(node, format!("{} is not a task", desc.label)))?;
    let (name, spec) = task.iter().next().ok_or_else(|| Problem::on(node, format!("{} is not a task", desc.label)))?;
    let mut read = |key: &str| tree_value(c, &desc, node, spec.get(key), 0);
    Ok(match name.as_str() {
        "wait" => TreeKind::Wait { seconds: read("seconds")?, random: read("random")? },
        "moveTo" => TreeKind::MoveTo { target: read("target")?, position: read("position")?, speed: read("speed")?, within: read("within")? },
        "lookAt" => TreeKind::LookAt { target: read("target")?, position: read("position")?, turn_speed: read("turnSpeed")? },
        "setValue" | "sendEvent" => {
            let setting = |n: &str| tree_setting(c, node, n);
            let label = if name == "setValue" { "name" } else { "event" };
            let named = text_of(&setting, node, spec[label].as_str().unwrap_or_default())?;
            let value = tree_value(c, &desc, node, spec.get("value"), 0)?;
            if name == "setValue" {
                TreeKind::SetValue { name: named, value }
            } else {
                let to = tree_value(c, &desc, node, spec.get("to"), 0)?;
                let heard = spec["heard"].as_f64().unwrap_or(0.0).clamp(0.0, f64::from(bayleaf_behaviour::MAX_RANGE)) as f32;
                TreeKind::SendEvent { event: named, to, value, heard }
            }
        }
        other => return Err(Problem::on(node, format!("{other} is not a task a plugin's node can be: wait, moveTo, lookAt, setValue or sendEvent"))),
    })
}

fn data(c: &mut TreeCompiler<'_, '_>, node: u32) -> Result<Data, Problem> {
    let kind = c.kind(node).to_owned();
    let (desc, step) = step(node, &kind)?;
    let value = step.get("data").ok_or_else(|| Problem::on(node, format!("{} gives no value", desc.label)))?;
    data_of(c, &desc, node, value, 0).map(|(data, _)| data)
}

//! The node framework: node kinds registered while running (`docs/plugins.md`, "The node
//! framework").
//!
//! A domain's own catalog (`bayleaf_script::visual::CATALOG`, say) holds the kinds the domain
//! always has. The engine's modules, and later plugins, add theirs by registering a [`KindSet`]:
//! kinds described as data ([`NodeDef`], with settings as [`crate::SettingDef`]) and, for their
//! domain, their compile step, which the domain's compiler finds through [`Catalog::added_by`].
//! [`registered`] gives a domain's catalog with every set registered into it, built once per
//! change; that is the catalog editors, commands and compilers use.
//!
//! [`check_kinds`] holds the checks every kind passes, so a catalog's tests run them over whatever
//! it holds, registered kinds included.

use std::any::Any;
use std::borrow::Cow;
use std::sync::{Mutex, PoisonError};

use serde_json::{Value, json};

use crate::{Catalog, Graph, NodeDef, PinType, SettingKind};

/// Node kinds a module (or plugin) adds to one domain.
#[derive(Clone, Copy, Debug)]
pub struct KindSet {
    /// The domain they belong to (`script`, `material`, `animation`, `behaviour`).
    pub domain: &'static str,
    /// Who adds them: a module id (`splines`), later a plugin id. A project that turns it off
    /// keeps its nodes, reported, and cannot add more.
    pub owner: &'static str,
    /// The kinds, described as data.
    pub kinds: &'static [NodeDef],
    /// Their compile step, in the type the domain asks for (`bayleaf_script::visual::KindStep`
    /// for visual scripts), which the domain's compiler takes back with `downcast_ref`. `None`
    /// when the domain's compiler knows them itself.
    pub compile: Option<&'static (dyn Any + Send + Sync)>,
}

impl KindSet {
    /// The set's compile step, when it is of the type `T` the domain asks for.
    pub fn step<T: 'static>(&self) -> Option<&'static T> {
        self.compile.and_then(|step| step.downcast_ref::<T>())
    }
}

#[derive(Default)]
struct Registry {
    sets: Vec<KindSet>,
    /// Counts every change of the sets, so a catalog is built again after one.
    changes: usize,
    /// Each domain's catalog as last built, with the count of changes it was built at.
    built: Vec<(&'static str, usize, &'static Catalog)>,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry { sets: Vec::new(), changes: 0, built: Vec::new() });

fn registry() -> std::sync::MutexGuard<'static, Registry> {
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Adds `set`'s kinds to `base`'s domain. Refused, saying why, when the set is for another domain,
/// a kind is not well described ([`check_def`]) or its id is taken (by the domain's own kinds or
/// another set). Registering the same set again changes nothing.
pub fn register(base: &Catalog, set: KindSet) -> Result<(), String> {
    add(base, set, false)
}

/// Registers `set` in place of every set its owner registered into its domain before: a plugin
/// read again, whose kinds or compile step may have changed. Its kinds may then take the ids its
/// owner's earlier sets had; checked as [`register`] checks.
pub fn replace(base: &Catalog, set: KindSet) -> Result<(), String> {
    add(base, set, true)
}

fn add(base: &Catalog, set: KindSet, replacing: bool) -> Result<(), String> {
    if set.domain != base.domain {
        return Err(format!("{} adds kinds to {} graphs, not {} graphs", set.owner, set.domain, base.domain));
    }
    if set.owner.is_empty() {
        return Err("a set of node kinds needs the id of who adds it".to_owned());
    }
    for def in set.kinds {
        if let Some(problem) = check_def(def).into_iter().next() {
            return Err(format!("{} cannot add {}: {problem}", set.owner, def.kind));
        }
        // A plugin's kinds start with its id (`author.plugin.`); a module's have no dots.
        let own = match set.owner.contains('.') {
            true => def.kind.strip_prefix(set.owner).is_some_and(|rest| rest.starts_with('.') && !rest[1..].contains('.')),
            false => !def.kind.contains('.'),
        };
        if !own {
            return Err(format!("{} cannot add {}: a plugin's node kinds are its id, a dot and a name; a module's have no dots", set.owner, def.kind));
        }
    }
    let mut registry = registry();
    let same = |s: &KindSet| s.domain == set.domain && s.owner == set.owner;
    if registry.sets.iter().any(|s| same(s) && std::ptr::eq(s.kinds, set.kinds) && same_step(s, &set)) {
        return Ok(());
    }
    for (index, def) in set.kinds.iter().enumerate() {
        let taken = base.nodes.iter().any(|k| k.kind == def.kind)
            || set.kinds[..index].iter().any(|k| k.kind == def.kind)
            || registry.sets.iter().filter(|s| s.domain == set.domain && !(replacing && same(s))).flat_map(|s| s.kinds).any(|k| k.kind == def.kind);
        if taken {
            return Err(format!("{} cannot add {}: {} graphs already have a node kind of that id", set.owner, def.kind, set.domain));
        }
    }
    match registry.sets.iter().position(same).filter(|_| replacing) {
        Some(at) => {
            registry.sets[at] = set;
            registry.sets.retain(|s| !same(s) || std::ptr::eq(s.kinds, set.kinds));
        }
        None => registry.sets.push(set),
    }
    registry.changes += 1;
    Ok(())
}

/// Whether two sets have the same compile step (the same value, or none).
fn same_step(a: &KindSet, b: &KindSet) -> bool {
    match (a.compile, b.compile) {
        (None, None) => true,
        (Some(a), Some(b)) => std::ptr::addr_eq(a as *const (dyn Any + Send + Sync), b as *const (dyn Any + Send + Sync)),
        _ => false,
    }
}

/// The sets registered so far, in the order they came.
pub fn sets() -> Vec<KindSet> {
    registry().sets.clone()
}

/// `base`'s domain with every set registered into it: `base` itself while none is. Built once
/// each time the sets change.
pub fn registered(base: &'static Catalog) -> &'static Catalog {
    let mut registry = registry();
    let added: Vec<KindSet> = registry.sets.iter().filter(|s| s.domain == base.domain).copied().collect();
    if added.is_empty() {
        return base;
    }
    let changes = registry.changes;
    if let Some((_, _, catalog)) = registry.built.iter().find(|(domain, at, _)| *domain == base.domain && *at == changes) {
        return catalog;
    }
    let mut nodes = base.nodes.to_vec();
    nodes.extend(added.iter().flat_map(|s| s.kinds.iter().copied()));
    // Built once per change of the sets, which happens a few times while the program starts and
    // when a project's plugins are read.
    let catalog: &'static Catalog = Box::leak(Box::new(Catalog { nodes: Cow::Owned(nodes), added: Cow::Owned(added), ..base.clone() }));
    registry.built.retain(|(domain, ..)| *domain != base.domain);
    registry.built.push((base.domain, changes, catalog));
    catalog
}

/// What is wrong with how a kind is described, one line each: an id of letters and digits, a
/// label and category, pins and settings with names that are given once, numbers whose range is
/// in order and holds their default, choices to choose from, file kinds only on text, a version
/// from 1.
pub fn check_def(def: &NodeDef) -> Vec<String> {
    let mut problems = Vec::new();
    // A plugin's kinds are its id, a dot and a name: parts of letters and digits between dots.
    if def.kind.is_empty() || def.kind.len() > 64 || !def.kind.split('.').all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric())) {
        problems.push("its id must be 1 to 64 letters and digits (a plugin's: its id, a dot, and letters and digits)".to_owned());
    }
    if def.label.is_empty() || def.category.is_empty() {
        problems.push("it needs a label and a category".to_owned());
    }
    if def.version == 0 {
        problems.push("its version starts at 1".to_owned());
    }
    let named_twice = |names: Vec<&str>| names.iter().enumerate().find(|(i, n)| n.is_empty() || names[..*i].contains(n)).map(|(_, n)| (*n).to_owned());
    if let Some(name) = named_twice(def.inputs.iter().map(|p| p.name).collect()) {
        problems.push(format!("the input \"{name}\" is empty or given twice"));
    }
    if let Some(name) = named_twice(def.outputs.iter().map(|p| p.name).collect()) {
        problems.push(format!("the output \"{name}\" is empty or given twice"));
    }
    if let Some(name) = named_twice(def.settings.iter().map(|s| s.name).collect()) {
        problems.push(format!("the setting \"{name}\" is empty or given twice"));
    }
    for setting in def.settings {
        if setting.label.is_empty() {
            problems.push(format!("the setting {} needs a label", setting.name));
        }
        if let Some([low, high]) = setting.range {
            let default = match setting.kind {
                SettingKind::Float(v) => Some(v),
                _ => None,
            };
            match default {
                None => problems.push(format!("only a number has a range, and {} is not one", setting.name)),
                Some(v) if !(low.is_finite() && high.is_finite() && low <= high) => {
                    problems.push(format!("the range of {} must be two finite numbers in order (it is {v} by default)", setting.name));
                }
                Some(v) if !(low..=high).contains(&v) => problems.push(format!("{} is {v} by default, outside its range of {low} to {high}", setting.name)),
                Some(_) => {}
            }
        }
        if !setting.files.is_empty() {
            if !matches!(setting.kind, SettingKind::Text(_)) {
                problems.push(format!("only text names a file, and {} is not text", setting.name));
            }
            if setting.files.iter().any(|e| e.is_empty() || e.starts_with('.') || e.chars().any(|c| c.is_ascii_uppercase())) {
                problems.push(format!("the file kinds of {} are extensions in lower case, without the dot", setting.name));
            }
        }
        if matches!(setting.kind, SettingKind::Choice([])) {
            problems.push(format!("the choice {} has nothing to choose", setting.name));
        }
    }
    problems
}

/// Values that try every way to break a node: of each type, the wrong type, too long, too large,
/// not finite in JSON's terms, nested.
fn hostile_values() -> Vec<Value> {
    vec![
        Value::Null,
        json!(true),
        json!(-1),
        json!(0),
        json!(0.5),
        json!(1e30),
        json!(-1e30),
        json!(1e300),
        json!(2_147_483_648_i64),
        json!(""),
        json!("x".repeat(300)),
        json!("../../outside.txt"),
        json!("Ünïcödé name"),
        json!("a\u{0}b"),
        json!([1, 2]),
        json!([1, 2, 3]),
        json!([1e300, 0, 0]),
        json!([[0, 0], [1, 1]]),
        json!(["a", "b"]),
        json!({ "a": 1 }),
    ]
}

/// The checks every node kind of `catalog` passes, its registered kinds included: it is well
/// described ([`check_def`]); a node of it is made with its defaults, saves and reads back the
/// same; and every value a setting or an input is given is either refused or kept in a graph that
/// still checks, saves and reads back the same. One line per failure; empty when all pass. The
/// domain's own tests add whether each kind compiles.
pub fn check_kinds(catalog: &Catalog) -> Vec<String> {
    let mut failures = Vec::new();
    for def in catalog.nodes.iter() {
        failures.extend(check_def(def).into_iter().map(|p| format!("{}: {p}", def.kind)));
        let mut graph = Graph::empty(catalog);
        let id = match graph.add_node(catalog, def.kind, [0.0, 0.0]) {
            Ok(id) => id,
            Err(e) => {
                failures.push(format!("{}: a node of it cannot be made: {e}", def.kind));
                continue;
            }
        };
        if let Some(failure) = reads_back(catalog, &graph) {
            failures.push(format!("{}: {failure}", def.kind));
        }
        let names: Vec<&str> = def.settings.iter().map(|s| s.name).chain(def.inputs.iter().filter(|p| p.ty != PinType::Flow).map(|p| p.name)).collect();
        for name in names {
            for value in hostile_values() {
                let mut trial = graph.clone();
                if trial.set_value(catalog, id, name, value.clone()).is_err() {
                    continue;
                }
                if let Err(e) = trial.check(catalog) {
                    failures.push(format!("{}: {name} took {value} but the graph then fails its check: {e}", def.kind));
                } else if let Some(failure) = reads_back(catalog, &trial) {
                    failures.push(format!("{}: with {name} at {value}: {failure}", def.kind));
                }
            }
        }
    }
    failures
}

/// Why `graph` does not read back as it was saved, if it does not.
fn reads_back(catalog: &Catalog, graph: &Graph) -> Option<String> {
    match Graph::from_json(&graph.to_json(), catalog) {
        Ok(back) if back == *graph => None,
        Ok(_) => Some("it reads back changed".to_owned()),
        Err(e) => Some(format!("it does not read back: {e}")),
    }
}

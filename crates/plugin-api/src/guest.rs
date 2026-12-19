//! A call across the sandbox: the engine sends the objects a plugin may reach, with their
//! components, and which system or command to run; the plugin builds a world of them, runs it with
//! the same [`crate::Ctx`] calls as built in, and answers what changed.
//!
//! The engine uses [`call`] itself for a plugin built in when it runs a command, so commands work
//! on a copy the same way in both modes and their changes go through the engine's own edits.
//!
//! What a call is, as a value:
//! `{call: "system" | "command" | "import" | "geometry", name, params, import: {source, folder, settings}, object, delta, time, fresh, granted: [key], objects: [{id, components: {key: value}}]}`.
//! A geometry call names the component in `name` and the object in `object`; `fresh` is the id the
//! first object the call makes gets (it makes none without one).
//! What it answers: `{ok, result, error, changes: [{id, component, value (null when taken away)}], log: [text], written: [path], made: [{id, name, parent, transform, components, others}], removed: [id], rebuild: [id]}`.

use std::collections::BTreeMap;
use std::sync::Mutex;

use bayleaf_ecs::{Entity, World};
use serde_json::{Map, Value, json};

use crate::{Ctx, Host, Import, Object, Plugin, Transform, wire};

/// The key of the transform in a call's components.
pub const TRANSFORM: &str = "transform";

/// Other modules' components an object was sent with, by key.
#[derive(Clone, Debug, Default, PartialEq)]
struct Others(BTreeMap<String, Value>);

/// Reads a project file for a call: the path from the project folder, the bytes or why not.
pub type ReadFn<'a> = &'a mut dyn FnMut(&str) -> Result<Vec<u8>, String>;
/// Writes a project file for a call: the path from the project folder and the bytes, or why not.
pub type WriteFn<'a> = &'a mut dyn FnMut(&str, &[u8]) -> Result<(), String>;

/// Makes an HTTP request for a call: the answer, or why not.
pub type FetchFn<'a> = &'a mut dyn FnMut(&crate::net::Request) -> Result<crate::net::Response, String>;

/// Why a call without a way to write files cannot.
const NO_WRITES: &str = "this call cannot write files";
/// Why a call without a way to the network cannot reach it.
const NO_NETWORK: &str = "this call cannot reach the network";

/// Why a call without a way to keep files cannot.
const NO_KEEPING: &str = "this call cannot keep files until the scene is saved";

struct GuestHost<'a> {
    granted: &'a [String],
    read: ReadFn<'a>,
    write: WriteFn<'a>,
    keep: WriteFn<'a>,
    fetch: FetchFn<'a>,
}

impl Host for GuestHost<'_> {
    fn read_file(&mut self, path: &str) -> Result<Vec<u8>, String> {
        (self.read)(path)
    }

    fn write_file(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        (self.write)(path, bytes)
    }

    fn keep_file(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        (self.keep)(path, bytes)
    }

    fn fetch(&mut self, request: &crate::net::Request) -> Result<crate::net::Response, String> {
        (self.fetch)(request)
    }

    fn other(&self, world: &World, entity: Entity, key: &str) -> Option<Value> {
        world.get::<Others>(entity)?.0.get(key).cloned()
    }

    fn set_other(&mut self, world: &mut World, entity: Entity, key: &str, value: Value) -> Result<(), String> {
        if !self.granted.iter().any(|k| k == key) {
            return Err(format!("the plugin was not granted the {key} component"));
        }
        let mut others = world.get::<Others>(entity).cloned().unwrap_or_default();
        others.0.insert(key.to_owned(), value);
        world.insert(entity, others).map_err(|e| e.to_string())
    }
}

/// What one object held when the call came.
struct Sent {
    id: Object,
    entity: Entity,
    components: Map<String, Value>,
}

/// Runs the call `input` describes on `plugin` and answers what it did (see the module); it cannot
/// write files.
pub fn call(plugin: &Plugin, input: &Value, read: ReadFn<'_>) -> Value {
    call_with(plugin, input, read, &mut |_, _| Err(NO_WRITES.to_owned()))
}

/// Runs the call `input` describes on `plugin`, reading and writing project files with `read` and
/// `write`, and answers what it did (see the module).
pub fn call_with(plugin: &Plugin, input: &Value, read: ReadFn<'_>, write: WriteFn<'_>) -> Value {
    call_net(plugin, input, read, write, &mut |_| Err(NO_NETWORK.to_owned()))
}

/// Runs the call `input` describes on `plugin`, reading and writing project files with `read` and
/// `write` and making HTTP requests with `fetch`, and answers what it did (see the module).
pub fn call_net(plugin: &Plugin, input: &Value, read: ReadFn<'_>, write: WriteFn<'_>, fetch: FetchFn<'_>) -> Value {
    call_keeping(plugin, input, read, write, &mut |_, _| Err(NO_KEEPING.to_owned()), fetch)
}

/// Runs the call `input` describes on `plugin`, reading and writing project files with `read` and
/// `write`, keeping them until the scene is saved with `keep` and making HTTP requests with
/// `fetch`, and answers what it did (see the module).
pub fn call_keeping(plugin: &Plugin, input: &Value, read: ReadFn<'_>, write: WriteFn<'_>, keep: WriteFn<'_>, fetch: FetchFn<'_>) -> Value {
    match run(plugin, input, read, write, keep, fetch) {
        Ok(answer) => answer,
        Err(error) => failed(&error),
    }
}

/// The answer of a call that failed before it ran.
fn failed(error: &str) -> Value {
    json!({"ok": false, "error": error, "changes": [], "log": [], "written": [], "made": [], "removed": [], "rebuild": []})
}

fn run(plugin: &Plugin, input: &Value, read: ReadFn<'_>, write: WriteFn<'_>, keep: WriteFn<'_>, fetch: FetchFn<'_>) -> Result<Value, String> {
    let granted: Vec<String> = input["granted"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
    let mut world = World::new();
    let mut sent = Vec::new();
    for object in input["objects"].as_array().into_iter().flatten() {
        let id = object["id"].as_str().and_then(|hex| Object::parse_hex(hex).ok()).ok_or("an object without an id")?;
        let entity = world.spawn().map_err(|e| e.to_string())?;
        world.insert(entity, id).map_err(|e| e.to_string())?;
        let mut components = object["components"].as_object().cloned().unwrap_or_default();
        let mut others = Others::default();
        let mut held = Vec::new();
        for (key, value) in &components {
            if key == TRANSFORM {
                let transform: Transform = serde_json::from_value(value.clone()).map_err(|e| format!("a transform does not read: {e}"))?;
                world.insert(entity, transform).map_err(|e| e.to_string())?;
            } else if let Some(kind) = plugin.component_type(key) {
                (kind.insert)(&mut world, entity, value.clone()).map_err(|e| format!("{key} does not read as the plugin's type: {e}"))?;
                // As its type holds it (a number kept in fewer bits rounds), so reading it is no change.
                if let Some(value) = (kind.read)(&world, entity) {
                    held.push((key.clone(), value));
                }
            } else {
                others.0.insert(key.clone(), value.clone());
            }
        }
        if !others.0.is_empty() {
            world.insert(entity, others).map_err(|e| e.to_string())?;
        }
        components.extend(held);
        sent.push(Sent { id, entity, components });
    }
    let name = input["name"].as_str().unwrap_or_default();
    let (delta, time) = (input["delta"].as_f64().unwrap_or(0.0), input["time"].as_f64().unwrap_or(0.0));
    let mut host = GuestHost { granted: &granted, read, write, keep, fetch };
    let mut ctx = Ctx::new(&mut world, &mut host, delta, time);
    if let Some(fresh) = input["fresh"].as_str().and_then(|hex| Object::parse_hex(hex).ok()) {
        ctx = ctx.with_ids(fresh);
    }
    let result = match input["call"].as_str() {
        Some("system") => {
            let system = plugin.systems().iter().find(|s| s.name == name).ok_or_else(|| format!("the plugin has no system {name:?}"))?;
            (system.run)(&mut ctx);
            Ok(Value::Null)
        }
        Some("command") => {
            let command = plugin.commands().iter().find(|c| c.name == name).ok_or_else(|| format!("the plugin has no command {name:?}"))?;
            (command.run)(&mut ctx, &input["params"])
        }
        Some("import") => {
            let importer = plugin.importers().iter().find(|i| i.name == name).ok_or_else(|| format!("the plugin has no importer {name:?}"))?;
            let import: Import = serde_json::from_value(input["import"].clone()).map_err(|e| format!("the import does not read: {e}"))?;
            (importer.run)(&mut ctx, &import)
        }
        Some("geometry") => {
            let maker = plugin.geometry_makers().iter().find(|g| g.component == name).ok_or_else(|| format!("the plugin makes no geometry for {name:?}"))?;
            let object = input["object"].as_str().and_then(|hex| Object::parse_hex(hex).ok()).ok_or("the call names no object")?;
            (maker.run)(&mut ctx, object).map(|geometry| geometry.to_json())
        }
        _ => return Err("the call names no system, command, import or geometry".to_owned()),
    };
    let done = ctx.finish();
    let changes = changes(plugin, &world, &sent);
    let ids = |list: &[Object]| list.iter().map(|o| o.to_hex()).collect::<Vec<_>>();
    Ok(match result {
        Ok(result) => {
            let made: Vec<Value> = done
                .made
                .iter()
                .map(|(id, new)| {
                    let mut value = serde_json::to_value(new).unwrap_or_else(|_| json!({}));
                    value["id"] = json!(id.to_hex());
                    value
                })
                .collect();
            json!({
                "ok": true, "result": result, "changes": changes, "log": done.log, "written": done.written,
                "made": made, "removed": ids(&done.removed), "rebuild": ids(&done.rebuild),
            })
        }
        Err(error) => {
            json!({"ok": false, "error": error, "changes": [], "log": done.log, "written": done.written, "made": [], "removed": [], "rebuild": []})
        }
    })
}

/// What each object holds now that differs from what it was sent with.
fn changes(plugin: &Plugin, world: &World, sent: &[Sent]) -> Vec<Value> {
    let mut out = Vec::new();
    for Sent { id, entity, components } in sent {
        let mut now: Vec<(String, Option<Value>)> = Vec::new();
        if components.contains_key(TRANSFORM) {
            now.push((TRANSFORM.to_owned(), world.get::<Transform>(*entity).and_then(|t| serde_json::to_value(t).ok())));
        }
        for kind in plugin.components() {
            now.push((plugin.key(kind.name), (kind.read)(world, *entity)));
        }
        let others = world.get::<Others>(*entity).cloned().unwrap_or_default();
        let mut keys: Vec<&String> = others.0.keys().collect();
        keys.extend(components.keys().filter(|k| *k != TRANSFORM && plugin.component_type(k).is_none()));
        keys.sort();
        keys.dedup();
        for key in keys {
            now.push((key.clone(), others.0.get(key).cloned()));
        }
        for (key, value) in now {
            if components.get(&key) != value.as_ref() {
                out.push(json!({"id": id.to_hex(), "component": key, "value": value.unwrap_or(Value::Null)}));
            }
        }
    }
    out
}

/// What a plugin's kind of call `answer` says went wrong, if anything.
pub fn failure(answer: &Value) -> Option<String> {
    (answer["ok"] != Value::Bool(true)).then(|| answer["error"].as_str().unwrap_or("the plugin gave no answer").to_owned())
}

static INPUT: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static OUTPUT: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// Where `bytes` will be for the engine to read, and how many, packed in one number: the place
/// in the high 32 bits, the length in the low.
fn answer(bytes: Vec<u8>) -> i64 {
    let mut output = OUTPUT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    *output = bytes;
    let at = output.as_ptr() as usize as u64 & 0xffff_ffff;
    let len = output.len() as u64 & 0xffff_ffff;
    ((at << 32) | len) as i64
}

/// Makes room for `len` bytes of a call and answers where it is, for the engine to write in.
pub fn buffer(len: i32) -> i32 {
    let mut input = INPUT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    input.clear();
    input.resize(usize::try_from(len).unwrap_or(0), 0);
    input.as_mut_ptr() as usize as i32
}

/// What the plugin is, for the engine (packed as [`answer`] does).
pub fn describe(plugin: &Plugin) -> i64 {
    answer(wire::encode(&plugin.describe()))
}

/// Runs the call the engine wrote in the buffer (`len` bytes of it), reading files with `read`,
/// and answers (packed as [`answer`] does); it cannot write files.
pub fn call_buffer(plugin: &Plugin, len: i32, read: fn(&str) -> Result<Vec<u8>, String>) -> i64 {
    call_buffer_with(plugin, len, read, |_, _| Err(NO_WRITES.to_owned()))
}

/// Runs the call the engine wrote in the buffer (`len` bytes of it), reading and writing files
/// with `read` and `write`, and answers (packed as [`answer`] does).
pub fn call_buffer_with(plugin: &Plugin, len: i32, read: fn(&str) -> Result<Vec<u8>, String>, write: fn(&str, &[u8]) -> Result<(), String>) -> i64 {
    call_buffer_net(plugin, len, read, write, |_| Err(NO_NETWORK.to_owned()))
}

/// Runs the call the engine wrote in the buffer (`len` bytes of it), reading and writing files
/// with `read` and `write` and making HTTP requests with `fetch`, and answers (packed as
/// [`answer`] does).
pub fn call_buffer_net(
    plugin: &Plugin,
    len: i32,
    read: fn(&str) -> Result<Vec<u8>, String>,
    write: fn(&str, &[u8]) -> Result<(), String>,
    fetch: fn(&crate::net::Request) -> Result<crate::net::Response, String>,
) -> i64 {
    call_buffer_io(plugin, len, Io { read, write, keep: |_, _| Err(NO_KEEPING.to_owned()), fetch })
}

/// The ways out of the sandbox a plugin built to WebAssembly has, each through the engine.
pub struct Io {
    pub read: fn(&str) -> Result<Vec<u8>, String>,
    pub write: fn(&str, &[u8]) -> Result<(), String>,
    pub keep: fn(&str, &[u8]) -> Result<(), String>,
    pub fetch: fn(&crate::net::Request) -> Result<crate::net::Response, String>,
}

/// Runs the call the engine wrote in the buffer (`len` bytes of it), reaching files and the
/// network through `io`, and answers (packed as [`answer`] does).
pub fn call_buffer_io(plugin: &Plugin, len: i32, io: Io) -> i64 {
    let bytes = {
        let input = INPUT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        input.get(..usize::try_from(len).unwrap_or(0)).map(<[u8]>::to_vec).unwrap_or_default()
    };
    let out = match wire::decode(&bytes) {
        Ok(input) => call_keeping(
            plugin,
            &input,
            &mut |path| (io.read)(path),
            &mut |path, bytes| (io.write)(path, bytes),
            &mut |path, bytes| (io.keep)(path, bytes),
            &mut |request| (io.fetch)(request),
        ),
        Err(error) => failed(&format!("the call does not read: {error}")),
    };
    answer(wire::encode(&out))
}

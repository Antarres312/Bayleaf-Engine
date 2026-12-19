use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use bayleaf_core::StableId;
use bayleaf_graph::{Graph, Link, PinRef, Shape, VariableType};
use bayleaf_scene::Scene;
use bayleaf_scene::components::{DeclaredProperty, PropertyShape, PropertyType, PropertyValue, ScriptRef, Transform};
use serde_json::json;

use super::{CATALOG, FUNCTION_KINDS, compile};
use crate::{Input, ScriptHost};

struct Builder(Graph);

impl Builder {
    fn new() -> Self {
        Self(Graph::empty(&CATALOG))
    }

    /// A node of `kind`; a typed variable or property node of before version 9 (`setVectorVariable`)
    /// is the unified node holding that type, as a file of then opens, and a list or map node given
    /// a `name` gets a Get List or Get Map of that name linked in, as a file before version 15 opens.
    fn node(&mut self, kind: &str, values: serde_json::Value) -> u32 {
        let (kind, item) = match super::unified_of(kind) {
            Some((unified, ty)) if unified != kind => (unified, Some(ty)),
            _ => (kind, None),
        };
        let id = self.0.add_node(&CATALOG, kind, [0.0, 0.0]).unwrap();
        if let Some(ty) = item {
            self.0.set_value(&CATALOG, id, "item", super::item_value(ty)).unwrap();
        }
        let mut values = values.as_object().cloned().unwrap_or_default();
        let named = (super::COLLECTION_KINDS.contains(&kind) && !super::COLLECTION_GETTERS.contains(&kind)).then(|| values.remove("name")).flatten();
        for (name, value) in values {
            self.0.set_value(&CATALOG, id, &name, value).unwrap();
        }
        if let Some(name) = named {
            let (getter, pin) = if kind.starts_with("map") { ("getMap", "map") } else { ("getList", "list") };
            let mut held = json!({ "name": name });
            if let Some(item) = self.0.value(id, "item").cloned() {
                held["item"] = item;
            }
            let get = self.node(getter, held);
            self.link(get, pin, id, pin);
        }
        id
    }

    /// A Property node naming `name`, declaring the property with `default` if it is not yet.
    fn property(&mut self, kind: &str, name: &str, default: serde_json::Value) -> u32 {
        let (_, ty) = super::unified_of(kind).unwrap();
        if self.0.property(name).is_none() {
            self.0.add_property(name, ty, Some(default)).unwrap();
        }
        self.node(kind, json!({ "name": name }))
    }

    fn link(&mut self, from: u32, from_pin: &str, to: u32, to_pin: &str) {
        self.0.connect(&CATALOG, Link { from: PinRef::new(from, from_pin), to: PinRef::new(to, to_pin) }).unwrap();
    }

    /// Sets an input's typed value or a setting.
    fn set_value_for_tests(&mut self, node: u32, name: &str, value: serde_json::Value) {
        self.0.set_value(&CATALOG, node, name, value).unwrap();
    }

    fn bytes(&self) -> Vec<u8> {
        compile(&self.0).unwrap_or_else(|p| panic!("{p:?}"))
    }
}

/// A scene with one object and the host running `bytes` as its script.
fn run(bytes: &[u8], properties: &[(&str, f32)]) -> (Scene, StableId, ScriptHost) {
    let mut scene = Scene::new();
    let id = scene.create_object(None, "Scripted").unwrap();
    let script = ScriptRef {
        module: "test.bscript".into(),
        properties: properties.iter().map(|(k, v)| ((*k).to_owned(), PropertyValue::Number(f64::from(*v)))).collect::<BTreeMap<_, _>>(),
    };
    let mut host = ScriptHost::new();
    host.load_bytes(id, 0, Path::new("test.bscript"), None, bytes, &script, &mut scene, 0.0, &Arc::new(Input::default())).unwrap();
    (scene, id, host)
}

fn transform(scene: &Scene, id: StableId) -> Transform {
    scene.get::<Transform>(id).cloned().unwrap()
}

fn spinner() -> Builder {
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let speed = b.property("property", "speed", json!(90.0));
    let per_step = b.node("multiply", json!({}));
    b.link(speed, "value", per_step, "a");
    b.link(update, "dt", per_step, "b");
    let degrees = b.node("vector", json!({}));
    b.link(per_step, "result", degrees, "y");
    let rotate = b.node("rotateBy", json!({}));
    b.link(update, "then", rotate, "run");
    b.link(degrees, "vector", rotate, "degrees");
    b
}

#[test]
fn a_visual_script_rotates_by_its_declared_property() {
    let bytes = spinner().bytes();
    let declared = ScriptHost::new().describe("spin.bscript", &bytes).unwrap();
    assert_eq!(
        declared,
        [DeclaredProperty {
            name: "speed".to_owned(),
            ty: PropertyType::Number,
            shape: bayleaf_scene::components::PropertyShape::Single,
            default: PropertyValue::Number(90.0)
        }]
    );
    let (mut scene, id, mut host) = run(&bytes, &[]);
    for _ in 0..10 {
        host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    }
    assert!((transform(&scene, id).rotation[1] - 90.0).abs() < 1e-3, "one second at the default 90°/s");
    // A value set on the object wins over the declared default.
    let (mut scene, id, mut host) = run(&bytes, &[("speed", 10.0)]);
    host.update(&mut scene, 1.0, 0.0, &Arc::new(Input::default()));
    assert!((transform(&scene, id).rotation[1] - 10.0).abs() < 1e-3);
}

#[test]
fn log_writes_the_message_and_the_number() {
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let mut previous = (start, "then");
    for value in [2.5, -0.125, 3.0, 1234.5678] {
        let number = b.node("number", json!({ "value": value }));
        let log = b.node("log", json!({ "message": "x =" }));
        b.link(number, "value", log, "value");
        b.link(previous.0, previous.1, log, "run");
        previous = (log, "then");
    }
    let plain = b.node("log", json!({ "message": "done" }));
    b.link(previous.0, previous.1, plain, "run");
    let (_, _, mut host) = run(&b.bytes(), &[]);
    let lines: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(lines, ["x = 2.5", "x = -0.125", "x = 3", "x = 1234.568", "done"]);
}

#[test]
fn save_game_nodes_ask_the_engine_and_on_loaded_runs_after_a_load() {
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let save = b.node("saveGame", json!({ "slot": "Chapter 2", "label": "The harbour", "picture": true }));
    b.link(start, "then", save, "run");
    // A name that cannot be a slot's, and one too long to be one, ask nothing and stop nothing.
    let bad = b.node("saveGame", json!({ "slot": "../outside", "label": "" }));
    b.link(save, "then", bad, "run");
    let long = b.node("loadGame", json!({ "slot": "x".repeat(100) }));
    b.link(bad, "then", long, "run");
    let load = b.node("loadGame", json!({ "slot": "older" }));
    b.link(long, "then", load, "run");
    let missing = b.node("deleteSave", json!({ "slot": "never saved" }));
    b.link(load, "then", missing, "run");
    let slots = b.node("saveSlots", json!({ "index": 0 }));
    let named = b.node("log", json!({ "message": "" }));
    b.link(missing, "then", named, "run");
    b.link(slots, "name", named, "text");
    let counted = b.node("log", json!({ "message": "" }));
    b.link(named, "then", counted, "run");
    b.link(slots, "count", counted, "value");
    let loaded = b.node("gameLoaded", json!({}));
    let said = b.node("log", json!({ "message": "loaded" }));
    b.link(loaded, "then", said, "run");

    let mut scene = Scene::new();
    let id = scene.create_object(None, "Scripted").unwrap();
    let script = ScriptRef { module: "test.bscript".into(), properties: BTreeMap::new() };
    let mut host = ScriptHost::new();
    host.save_slots().set(vec![crate::SlotInfo { name: "Older".to_owned(), label: "Before".to_owned(), saved_at: "2026-12-15T10:30:00Z".to_owned() }]);
    let input = Arc::new(Input::default());
    host.load_bytes(id, 0, Path::new("test.bscript"), None, &b.bytes(), &script, &mut scene, 0.0, &input).unwrap();
    assert!(host.take_faults().is_empty());
    let asked: Vec<String> = host.take_requests().into_iter().map(|r| format!("{r:?}")).collect();
    assert_eq!(asked.len(), 2, "a save and a load of a listed slot (in any letter case), nothing else: {asked:?}");
    assert!(
        asked[0].contains("SaveSlot") && asked[0].contains("Chapter 2") && asked[0].contains("The harbour") && asked[0].contains("picture: true"),
        "{asked:?}"
    );
    assert!(asked[1].contains("LoadSlot") && asked[1].contains("older"), "{asked:?}");
    let lines: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(lines, ["Older", "1"]);
    host.broadcast(&mut scene, crate::LOADED_MESSAGE, 0.0, 1.0, &input);
    assert_eq!(host.take_logs().into_iter().map(|l| l.text).collect::<Vec<_>>(), ["loaded"]);
}

#[test]
fn game_text_follows_the_language_a_script_sets() {
    let mut table = bayleaf_scene::text::TextTable::default();
    table.set("menu.quit", "en", "Quit");
    table.set("menu.quit", "pl", "Wyjdź");
    table.set("lives.few", "pl", "{count} życia");
    table.set("lives.many", "pl", "{count} żyć");
    let mut texts = bayleaf_scene::text::GameTexts::new(vec!["en".to_owned(), "pl".to_owned()], "en".to_owned());
    texts.add(&table);
    let text = Arc::new(crate::GameText::new(texts, "en".to_owned()));

    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let mut previous = start;
    // Before, a code the project does not offer (no change), after Polish in another letter case.
    for code in ["", "de", "PL"] {
        if !code.is_empty() {
            let set = b.node("setLanguage", json!({ "language": code }));
            b.link(previous, "then", set, "run");
            previous = set;
        }
        let worded = b.node("gameText", json!({ "key": "menu.quit" }));
        let language = b.node("language", json!({}));
        let joined = b.node("joinText", json!({}));
        b.link(language, "code", joined, "a");
        b.link(worded, "text", joined, "b");
        let log = b.node("log", json!({ "message": "" }));
        b.link(previous, "then", log, "run");
        b.link(joined, "result", log, "text");
        previous = log;
    }
    let unknown = b.node("gameText", json!({ "key": "menu.none" }));
    let log = b.node("log", json!({ "message": "" }));
    b.link(previous, "then", log, "run");
    b.link(unknown, "text", log, "text");
    // Counted, in Polish now: 5 takes the form for many.
    let counted = b.node("gameTextCount", json!({ "key": "lives", "count": 5 }));
    let said = b.node("log", json!({ "message": "" }));
    b.link(log, "then", said, "run");
    b.link(counted, "text", said, "text");

    let mut scene = Scene::new();
    let id = scene.create_object(None, "Scripted").unwrap();
    let script = ScriptRef { module: "test.bscript".into(), properties: BTreeMap::new() };
    let mut host = ScriptHost::new();
    host.set_game_text(Arc::clone(&text));
    host.load_bytes(id, 0, Path::new("test.bscript"), None, &b.bytes(), &script, &mut scene, 0.0, &Arc::new(Input::default())).unwrap();
    host.update(&mut scene, 0.1, 1.0, &Arc::new(Input::default()));
    assert!(host.take_faults().is_empty());
    let lines: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(lines, ["enQuit", "enQuit", "plWyjdź", "menu.none", "5 żyć"]);
    assert!(text.take_changed(), "the engine hears that the language changed, to keep it");
}

#[test]
fn sound_group_volumes_read_and_set_by_a_script_reach_the_engine() {
    let volumes = Arc::new(crate::SoundVolumes::new(vec![("Music".to_owned(), 0.75), ("Effects".to_owned(), 1.0)]));
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let mut previous = start;
    for (step, group, volume) in
        [("music", "Music", None), ("set", "Music", Some(0.25)), ("music", "Music", None), ("set", "Nope", Some(0.5)), ("nope", "Nope", None)]
    {
        if let Some(volume) = volume {
            let set = b.node("setGroupVolume", json!({ "group": group, "volume": volume }));
            b.link(previous, "then", set, "run");
            previous = set;
            continue;
        }
        let read = b.node("groupVolume", json!({ "group": group }));
        let log = b.node("log", json!({ "message": step }));
        b.link(previous, "then", log, "run");
        b.link(read, "volume", log, "value");
        previous = log;
    }
    let mut scene = Scene::new();
    let id = scene.create_object(None, "Scripted").unwrap();
    let script = ScriptRef { module: "test.bscript".into(), properties: BTreeMap::new() };
    let mut host = ScriptHost::new();
    host.set_sound_volumes(Arc::clone(&volumes));
    host.load_bytes(id, 0, Path::new("test.bscript"), None, &b.bytes(), &script, &mut scene, 0.0, &Arc::new(Input::default())).unwrap();
    host.update(&mut scene, 0.1, 1.0, &Arc::new(Input::default()));
    assert!(host.take_faults().is_empty());
    let lines: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(lines, ["music 0.75", "music 0.25", "nope 0"], "a group the project does not have reads 0 and is not made");
    assert!(volumes.take_changed(), "the engine hears that a volume changed, to keep it");
    assert_eq!(volumes.volume("Music"), Some(0.25));
    assert_eq!(volumes.volume("Nope"), None);
}

#[test]
fn branch_follows_the_key_and_sine_is_accurate() {
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let key = b.node("keyDown", json!({ "key": "W" }));
    let branch = b.node("branch", json!({}));
    b.link(update, "then", branch, "run");
    b.link(key, "down", branch, "condition");
    let forward = b.node("moveBy", json!({ "offset": [0.0, 0.0, -1.0] }));
    b.link(branch, "true", forward, "run");
    let place = b.node("setPosition", json!({}));
    b.link(branch, "false", place, "run");
    let sine = b.node("sine", json!({ "value": [1.0, 4.0, -7.0] }));
    b.link(sine, "result", place, "position");
    let (mut scene, id, mut host) = run(&b.bytes(), &[]);

    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    let p = transform(&scene, id).position;
    for (got, x) in p.iter().zip([1.0f32, 4.0, -7.0]) {
        assert!((got - f64::from(x.sin())).abs() < 1e-4, "sin({x}) = {got}");
    }
    let held = Arc::new(Input { keys: ["W".to_owned()].into_iter().collect(), ..Input::default() });
    host.update(&mut scene, 0.1, 0.0, &held);
    let after = transform(&scene, id).position;
    assert!((after[2] - (p[2] - 1.0)).abs() < 1e-5, "W moves by the offset");
}

/// A Value to Color's colour, as a position: `value` through red at 0.2 and blue at 0.6 (given out of
/// order) with `interpolation`.
fn ramp_position(value: f32, interpolation: &str) -> [f64; 3] {
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let stops = json!([{ "position": 0.6, "color": [0, 0, 1, 1] }, { "position": 0.2, "color": [1, 0, 0, 0.5] }]);
    let ramp = b.node("valueToColor", json!({ "value": value, "stops": stops, "interpolation": interpolation }));
    let place = b.node("setPosition", json!({}));
    b.link(start, "then", place, "run");
    b.link(ramp, "color", place, "position");
    let (scene, id, _) = run(&b.bytes(), &[]);
    transform(&scene, id).position
}

#[test]
fn value_to_color_picks_its_stops_colour_as_materials_do() {
    let close = |got: [f64; 3], want: [f64; 3]| got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-4);
    // Below the first stop its colour, above the last the last one's, whatever the interpolation.
    for interpolation in ["Linear", "Constant", "Smooth"] {
        assert!(close(ramp_position(0.0, interpolation), [1.0, 0.0, 0.0]), "{interpolation} below");
        assert!(close(ramp_position(0.9, interpolation), [0.0, 0.0, 1.0]), "{interpolation} above");
    }
    // Between them: a quarter of the way is a quarter blended, eased less when smooth, none when constant.
    let linear = ramp_position(0.3, "Linear");
    let smooth = ramp_position(0.3, "Smooth");
    assert!(close(linear, [0.75, 0.0, 0.25]), "{linear:?}");
    assert!(smooth[2] > 0.0 && smooth[2] < linear[2], "{smooth:?}");
    assert!(close(ramp_position(0.3, "Constant"), [1.0, 0.0, 0.0]));
    assert!(close(ramp_position(0.6, "Constant"), [0.0, 0.0, 1.0]), "the next colour from its stop on");
}

#[test]
fn every_node_kind_compiles_and_runs() {
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let update = b.node("update", json!({}));
    let time = b.node("time", json!({}));
    let position = b.node("position", json!({}));
    let rotation = b.node("rotation", json!({}));
    let scale = b.node("scale", json!({}));
    let split = b.node("split", json!({}));
    b.link(scale, "scale", split, "vector");
    let add = b.node("add", json!({}));
    b.link(position, "position", add, "a");
    b.link(rotation, "rotation", add, "b");
    let sub = b.node("subtract", json!({}));
    b.link(add, "result", sub, "a");
    b.link(time, "seconds", sub, "b");
    let div = b.node("divide", json!({ "b": 1000.0 }));
    b.link(sub, "result", div, "a");
    let greater = b.node("greater", json!({}));
    b.link(split, "x", greater, "a");
    let key = b.node("keyDown", json!({}));
    let not = b.node("not", json!({}));
    b.link(key, "down", not, "value");
    let and = b.node("and", json!({}));
    b.link(greater, "result", and, "a");
    b.link(not, "result", and, "b");
    let or = b.node("or", json!({}));
    b.link(and, "result", or, "a");
    b.link(key, "down", or, "b");
    let choose = b.node("choose", json!({}));
    b.link(or, "result", choose, "condition");
    let first = b.node("split", json!({}));
    b.link(div, "result", first, "vector");
    b.link(first, "x", choose, "a");
    let make = b.node("vector", json!({ "y": 0.5 }));
    b.link(choose, "result", make, "x");
    let number = b.node("number", json!({ "value": 0.0 }));
    let prop = b.property("property", "unused", json!(2.0));
    let mul = b.node("multiply", json!({}));
    b.link(number, "value", mul, "a");
    b.link(prop, "value", mul, "b");
    let sine = b.node("sine", json!({}));
    b.link(mul, "result", sine, "value");

    // Power, Square Root and Vector Length, added into what is logged.
    let power = b.node("power", json!({}));
    b.link(sine, "result", power, "base");
    let root = b.node("squareRoot", json!({}));
    b.link(power, "result", root, "value");
    let length = b.node("vectorLength", json!({}));
    b.link(make, "vector", length, "vector");
    let total = b.node("add", json!({}));
    b.link(root, "result", total, "a");
    b.link(length, "length", total, "b");
    // Lerp from the total to itself is the total, whatever Inverse Lerp gives as the factor.
    let unlerp = b.node("inverseLerp", json!({}));
    // Normalize feeds the factor, which the total does not depend on.
    let unit = b.node("normalize", json!({}));
    b.link(make, "vector", unit, "vector");
    let unit_length = b.node("vectorLength", json!({}));
    b.link(unit, "vector", unit_length, "vector");
    b.link(unit_length, "length", unlerp, "value");
    let lerp = b.node("lerp", json!({}));
    b.link(total, "result", lerp, "a");
    b.link(total, "result", lerp, "b");
    b.link(unlerp, "result", lerp, "factor");
    // Value to Color's default stops are both opaque, so its alpha leaves the total as it is.
    let ramp = b.node("valueToColor", json!({}));
    b.link(unlerp, "result", ramp, "value");
    let opaque = b.node("multiply", json!({}));
    b.link(lerp, "result", opaque, "a");
    b.link(ramp, "alpha", opaque, "b");
    let log = b.node("log", json!({}));
    b.link(start, "then", log, "run");
    b.link(opaque, "result", log, "value");
    let mut previous = (log, "then");
    for (kind, pin) in [("setPosition", "position"), ("moveBy", "offset"), ("setRotation", "rotation"), ("rotateBy", "degrees"), ("setScale", "scale")] {
        let action = b.node(kind, json!({}));
        b.link(previous.0, previous.1, action, "run");
        if kind != "setScale" {
            b.link(make, "vector", action, pin);
        }
        previous = (action, "then");
    }
    let branch = b.node("branch", json!({}));
    b.link(update, "then", branch, "run");
    b.link(or, "result", branch, "condition");
    // Mouse, other objects, spawning and destroying, behind a branch that stays false here.
    let pointer = b.node("pointer", json!({}));
    let mouse = b.node("mouseDown", json!({ "button": "Right" }));
    let clicked = b.node("and", json!({}));
    b.link(pointer, "inside", clicked, "a");
    b.link(mouse, "down", clicked, "b");
    let gate = b.node("branch", json!({}));
    b.link(branch, "true", gate, "run");
    b.link(clicked, "result", gate, "condition");
    let position_of = b.node("positionOf", json!({ "object": "Scripted" }));
    let set_of = b.node("setPositionOf", json!({ "object": "Scripted" }));
    b.link(gate, "true", set_of, "run");
    b.link(position_of, "position", set_of, "position");
    let spawn = b.node("spawn", json!({ "prefab": "thing.bprefab" }));
    b.link(set_of, "then", spawn, "run");
    b.link(pointer, "position", spawn, "position");
    let destroy = b.node("destroySelf", json!({}));
    b.link(spawn, "then", destroy, "run");
    // Variables and messages: On Message keeps the value; a send happens behind the false branch.
    let on_message = b.node("message", json!({ "message": "ping" }));
    let keep = b.node("setVariable", json!({ "name": "pings" }));
    b.link(on_message, "then", keep, "run");
    b.link(on_message, "value", keep, "value");
    let read = b.node("variable", json!({ "name": "pings" }));
    // Vector and true/false variables, a key press and a timer.
    let pressed = b.node("keyPressed", json!({ "key": "Q" }));
    let keep_vector = b.node("setVectorVariable", json!({}));
    b.link(pressed, "then", keep_vector, "run");
    b.link(make, "vector", keep_vector, "value");
    let read_vector = b.node("vectorVariable", json!({}));
    let timer = b.node("timer", json!({ "seconds": 0.5 }));
    let keep_flag = b.node("setFlag", json!({ "value": true }));
    b.link(timer, "then", keep_flag, "run");
    let read_flag = b.node("flag", json!({}));
    let gate_on_flag = b.node("branch", json!({}));
    b.link(keep_flag, "then", gate_on_flag, "run");
    b.link(read_flag, "value", gate_on_flag, "condition");
    // A gamepad: the stick moves, a button and the trigger decide.
    let stick = b.node("padStick", json!({ "stick": "Right" }));
    let trigger = b.node("padTrigger", json!({}));
    let pad_button = b.node("padButton", json!({ "button": "North" }));
    let pad_gate = b.node("and", json!({}));
    b.link(pad_button, "down", pad_gate, "a");
    b.link(stick, "connected", pad_gate, "b");
    let pull = b.node("greater", json!({ "b": 0.5 }));
    b.link(trigger, "amount", pull, "a");
    let pad_branch = b.node("branch", json!({}));
    b.link(keep_vector, "then", pad_branch, "run");
    b.link(pad_gate, "result", pad_branch, "condition");
    let pad_move = b.node("moveBy", json!({}));
    b.link(pad_branch, "true", pad_move, "run");
    b.link(stick, "direction", pad_move, "offset");
    let pad_log = b.node("log", json!({ "message": "pulled" }));
    b.link(pad_move, "then", pad_log, "run");
    let pulled = b.node("choose", json!({ "a": 1.0, "b": 0.0 }));
    b.link(pull, "result", pulled, "condition");
    b.link(pulled, "result", pad_log, "value");
    let ray = b.node("raycast", json!({}));
    let ray_gate = b.node("branch", json!({}));
    b.link(pad_log, "then", ray_gate, "run");
    b.link(ray, "hit", ray_gate, "condition");
    let ray_log = b.node("log", json!({ "message": "hit" }));
    b.link(ray_gate, "true", ray_log, "run");
    b.link(ray, "distance", ray_log, "value");
    let ray_move = b.node("setPosition", json!({}));
    b.link(ray_log, "then", ray_move, "run");
    b.link(ray, "point", ray_move, "position");
    let push = b.node("addImpulse", json!({}));
    b.link(ray_move, "then", push, "run");
    let speed = b.node("velocity", json!({}));
    b.link(speed, "velocity", push, "impulse");
    let set_speed = b.node("setVelocity", json!({ "object": "Scripted" }));
    b.link(push, "then", set_speed, "run");
    let walk = b.node("walk", json!({}));
    b.link(set_speed, "then", walk, "run");
    let jump = b.node("jump", json!({ "object": "Scripted" }));
    let standing = b.node("onGround", json!({}));
    let jump_gate = b.node("branch", json!({}));
    let carry = b.node("setCharacterVelocity", json!({}));
    b.link(walk, "then", carry, "run");
    let carried = b.node("characterVelocity", json!({}));
    b.link(carried, "velocity", carry, "velocity");
    let knock = b.node("pushCharacter", json!({ "object": "Scripted" }));
    b.link(carry, "then", knock, "run");
    let pull = b.node("gravity", json!({}));
    b.link(pull, "gravity", knock, "velocity");
    let go = b.node("moveTo", json!({ "object": "Scripted" }));
    b.link(knock, "then", go, "run");
    let way = b.node("findPath", json!({}));
    b.link(way, "next", go, "point");
    let halt = b.node("stopMoving", json!({}));
    let there = b.node("arrived", json!({}));
    let halt_gate = b.node("branch", json!({}));
    b.link(go, "then", halt_gate, "run");
    b.link(there, "arrived", halt_gate, "condition");
    b.link(halt_gate, "true", halt, "run");
    let path_log = b.node("log", json!({ "message": "corners" }));
    b.link(halt, "then", path_log, "run");
    b.link(way, "corners", path_log, "value");
    b.link(halt_gate, "false", jump_gate, "run");
    b.link(standing, "grounded", jump_gate, "condition");
    b.link(jump_gate, "true", jump, "run");
    let drop_down = b.node("dropThrough", json!({ "object": "Scripted" }));
    b.link(jump, "then", drop_down, "run");
    let lock = b.node("lockPointer", json!({}));
    b.link(drop_down, "then", lock, "run");
    let looked = b.node("mouseMotion", json!({}));
    b.link(looked, "locked", lock, "locked");
    let look_push = b.node("pushCharacter", json!({}));
    b.link(lock, "then", look_push, "run");
    b.link(looked, "motion", look_push, "velocity");
    let fire = b.node("actionPressed", json!({ "action": "Fire" }));
    let fire_log = b.node("log", json!({ "message": "fire" }));
    b.link(fire, "then", fire_log, "run");
    let ceased = b.node("actionReleased", json!({ "action": "Fire" }));
    let ceased_log = b.node("log", json!({ "message": "ceased" }));
    b.link(ceased, "then", ceased_log, "run");
    let aim = b.node("action", json!({ "action": "Aim" }));
    b.link(aim, "value", fire_log, "value");
    let aim_gate = b.node("branch", json!({}));
    b.link(fire_log, "then", aim_gate, "run");
    b.link(aim, "held", aim_gate, "condition");
    let score = b.node("gameValue", json!({}));
    let keep_score = b.node("setGameValue", json!({ "scope": "Player" }));
    b.link(jump, "then", keep_score, "run");
    b.link(score, "value", keep_score, "value");
    let more = b.node("changeGameValue", json!({}));
    b.link(keep_score, "then", more, "run");
    let to_menu = b.node("setInputMap", json!({ "map": "Menu", "scope": "This Object" }));
    b.0.menu = "Tests/Every Node".to_owned();
    b.link(more, "then", to_menu, "run");
    let finish = b.node("endGame", json!({}));
    b.link(to_menu, "then", finish, "run");
    b.link(score, "set", finish, "won");
    let move_to = b.node("setPositionOf", json!({ "object": "Scripted" }));
    b.link(gate_on_flag, "false", move_to, "run");
    b.link(read_vector, "value", move_to, "position");
    let send = b.node("sendMessage", json!({ "message": "ping", "object": "Scripted" }));
    b.link(destroy, "then", send, "run");
    b.link(read, "value", send, "value");
    // Searches, behind the branch that stays false: every object with a Transform, one by name.
    let each = b.node("forEachWith", json!({ "kind": "Transform" }));
    b.link(finish, "then", each, "run");
    let each_log = b.node("log", json!({ "message": "each" }));
    b.link(each, "each", each_log, "run");
    b.link(each, "index", each_log, "value");
    let place = b.node("setPositionOf", json!({}));
    b.link(each_log, "then", place, "run");
    b.link(each, "object", place, "target");
    let named = b.node("findNamed", json!({ "name": "Scripted" }));
    let where_named = b.node("positionOf", json!({}));
    b.link(named, "object", where_named, "target");
    b.link(where_named, "position", place, "position");
    let counted = b.node("countWith", json!({ "kind": "transform" }));
    let first_with = b.node("findWith", json!({ "kind": "transform" }));
    b.link(counted, "count", first_with, "index");
    let any_found = b.node("and", json!({}));
    b.link(first_with, "found", any_found, "a");
    b.link(named, "found", any_found, "b");
    let found_gate = b.node("branch", json!({}));
    b.link(each, "then", found_gate, "run");
    b.link(any_found, "result", found_gate, "condition");
    let remove = b.node("destroyObject", json!({}));
    b.link(found_gate, "true", remove, "run");
    b.link(first_with, "object", remove, "target");
    let me = b.node("thisObject", json!({}));
    let push_me = b.node("addImpulse", json!({}));
    b.link(remove, "then", push_me, "run");
    b.link(me, "object", push_me, "target");
    // Component fields: read this object's Transform, and set a light behind a found check.
    let read_transform = b.node("getComponent", json!({ "component": "Transform" }));
    let lamp = b.node("tryGetComponent", json!({ "component": "pointLight" }));
    let lamp_gate = b.node("branch", json!({}));
    b.link(push_me, "then", lamp_gate, "run");
    b.link(lamp, "found", lamp_gate, "condition");
    let brighten = b.node("setComponent", json!({ "component": "Point Light" }));
    b.link(lamp_gate, "true", brighten, "run");
    b.link(lamp, "intensity", brighten, "intensity");
    b.link(read_transform, "scale", brighten, "color");
    b.link(lamp, "shadows", brighten, "shadows");
    // Areas and every hit of a ray, behind the lamp check.
    let near = b.node("forEachNear", json!({ "radius": 3.0 }));
    b.link(lamp_gate, "false", near, "run");
    b.link(position, "position", near, "centre");
    let near_log = b.node("log", json!({ "message": "near" }));
    b.link(near, "each", near_log, "run");
    b.link(near, "index", near_log, "value");
    let boxed = b.node("forEachInBox", json!({ "rotation": [0.0, 45.0, 0.0] }));
    b.link(near, "then", boxed, "run");
    let push_found = b.node("addImpulse", json!({}));
    b.link(boxed, "each", push_found, "run");
    b.link(boxed, "object", push_found, "target");
    b.link(make, "vector", push_found, "impulse");
    let hits = b.node("forEachRayHit", json!({ "radius": 0.25 }));
    b.link(boxed, "then", hits, "run");
    let hit_log = b.node("log", json!({ "message": "hit" }));
    b.link(hits, "each", hit_log, "run");
    b.link(hits, "distance", hit_log, "value");
    let hit_move = b.node("setPositionOf", json!({}));
    b.link(hit_log, "then", hit_move, "run");
    b.link(hits, "object", hit_move, "target");
    b.link(hits, "point", hit_move, "position");
    // Layers: the one a hit object is on, and moving it to another.
    let hit_layer = b.node("layerOf", json!({}));
    b.link(hits, "object", hit_layer, "target");
    let to_player = b.node("setLayer", json!({ "layer": "Player" }));
    b.link(hit_move, "then", to_player, "run");
    b.link(hits, "object", to_player, "target");
    let layer_log = b.node("log", json!({ "message": "layer" }));
    // The switch: the hit object kept on, and whether it is on, itself and in the world.
    let keep_on = b.node("setActive", json!({ "active": true }));
    b.link(to_player, "then", keep_on, "run");
    b.link(hits, "object", keep_on, "target");
    let is_on = b.node("activeOf", json!({}));
    b.link(hits, "object", is_on, "target");
    let on_gate = b.node("branch", json!({}));
    b.link(keep_on, "then", on_gate, "run");
    b.link(is_on, "active", on_gate, "condition");
    let in_world_gate = b.node("branch", json!({}));
    b.link(on_gate, "true", in_world_gate, "run");
    b.link(is_on, "inWorld", in_world_gate, "condition");
    // Lighting: the sky read, and given back as the sun's colour.
    let light = b.node("getLighting", json!({}));
    let relight = b.node("setLighting", json!({}));
    b.link(in_world_gate, "true", relight, "run");
    b.link(light, "skyColor", relight, "sunColor");
    b.link(light, "showSky", relight, "sun");
    b.link(light, "ambient", relight, "fogDistance");
    b.link(relight, "then", layer_log, "run");
    b.link(hit_layer, "name", layer_log, "text");
    b.link(hit_layer, "number", layer_log, "value");
    // On Init, and text: every text node feeding a log behind a branch that stays false.
    let init = b.node("init", json!({}));
    let text_gate = b.node("branch", json!({}));
    b.link(init, "then", text_gate, "run");
    let me_named = b.node("nameOf", json!({}));
    let words = b.node("text", json!({ "value": " Hi " }));
    let trimmed = b.node("trimText", json!({}));
    b.link(words, "result", trimmed, "text");
    let upper = b.node("upperCase", json!({}));
    b.link(trimmed, "result", upper, "text");
    let lower = b.node("lowerCase", json!({}));
    b.link(upper, "result", lower, "text");
    let joined = b.node("joinText", json!({}));
    b.link(lower, "result", joined, "a");
    b.link(me_named, "result", joined, "b");
    let length = b.node("textLength", json!({}));
    b.link(joined, "result", length, "text");
    let spelled = b.node("numberToText", json!({}));
    b.link(length, "result", spelled, "value");
    let as_number = b.node("toNumber", json!({}));
    b.link(length, "result", as_number, "value");
    let as_truth = b.node("toTrueFalse", json!({}));
    b.link(as_number, "result", as_truth, "value");
    let read_back = b.node("textToNumber", json!({}));
    b.link(spelled, "result", read_back, "text");
    let cut = b.node("textPart", json!({ "start": 1.0, "count": 2.0 }));
    b.link(joined, "result", cut, "text");
    let swapped = b.node("replaceText", json!({ "find": "i", "with": "I" }));
    b.link(cut, "result", swapped, "text");
    let where_in = b.node("findText", json!({ "part": "S" }));
    b.link(swapped, "result", where_in, "text");
    let checks = [("sameText", "a", "b"), ("textContains", "text", "part"), ("startsWith", "text", "part"), ("endsWith", "text", "part")];
    let mut condition = read_back;
    let mut condition_pin = "valid";
    for (kind, first, second) in checks {
        let check = b.node(kind, json!({}));
        b.link(swapped, "result", check, first);
        b.link(joined, "result", check, second);
        let both = b.node("and", json!({}));
        b.link(condition, condition_pin, both, "a");
        b.link(check, "result", both, "b");
        condition = both;
        condition_pin = "result";
    }
    b.link(condition, condition_pin, text_gate, "condition");
    let text_log = b.node("log", json!({ "message": "text" }));
    b.link(text_gate, "true", text_log, "run");
    b.link(swapped, "result", text_log, "text");
    b.link(where_in, "result", text_log, "value");
    // Text, object and colour variables.
    let keep_text = b.node("setTextVariable", json!({ "value": "kept" }));
    let keep_object = b.node("setObjectVariable", json!({}));
    let keep_color = b.node("setColorVariable", json!({}));
    b.link(keep_text, "then", keep_object, "run");
    b.link(keep_object, "then", keep_color, "run");
    b.link(me, "object", keep_object, "value");
    let read_text = b.node("textVariable", json!({}));
    let read_object = b.node("objectVariable", json!({}));
    let read_color = b.node("colorVariable", json!({}));
    b.link(read_color, "value", keep_color, "value");
    let object_name = b.node("nameOf", json!({}));
    b.link(read_object, "value", object_name, "target");
    let both_texts = b.node("joinText", json!({}));
    b.link(read_text, "value", both_texts, "a");
    b.link(object_name, "result", both_texts, "b");
    let kept_gate = b.node("branch", json!({}));
    b.link(keep_color, "then", kept_gate, "run");
    b.link(read_object, "found", kept_gate, "condition");
    let kept_log = b.node("log", json!({ "message": "kept" }));
    b.link(kept_gate, "false", kept_log, "run");
    b.link(both_texts, "result", kept_log, "text");
    let by_name = b.node("findNamed", json!({}));
    b.link(me_named, "result", by_name, "named");
    let named_gate = b.node("branch", json!({}));
    b.link(text_log, "then", named_gate, "run");
    b.link(by_name, "found", named_gate, "condition");
    b.link(named_gate, "true", keep_text, "run");
    // Sounds, behind a branch that stays false.
    let beep = b.node("playSoundAt", json!({ "sound": "beep.wav" }));
    let play_mine = b.node("playSound", json!({}));
    let stop_mine = b.node("stopSound", json!({}));
    b.link(named_gate, "false", beep, "run");
    b.link(beep, "then", play_mine, "run");
    b.link(play_mine, "then", stop_mine, "run");
    let play_keys = b.node("playKeyframes", json!({}));
    let stop_keys = b.node("stopKeyframes", json!({}));
    b.link(stop_mine, "then", play_keys, "run");
    b.link(play_keys, "then", stop_keys, "run");
    // Cutscenes, on the same branch.
    let play_cutscene = b.node("playCutscene", json!({}));
    let pause_cutscene = b.node("pauseCutscene", json!({}));
    let seek_cutscene = b.node("seekCutscene", json!({ "seconds": 2.5 }));
    let stop_cutscene = b.node("stopCutscene", json!({}));
    let cutscene_playing = b.node("cutscenePlaying", json!({}));
    b.link(cutscene_playing, "playing", pause_cutscene, "paused");
    b.link(stop_keys, "then", play_cutscene, "run");
    b.link(play_cutscene, "then", pause_cutscene, "run");
    b.link(pause_cutscene, "then", seek_cutscene, "run");
    b.link(seek_cutscene, "then", stop_cutscene, "run");
    // Scenes, behind a branch that stays false.
    let add_room = b.node("loadScene", json!({ "scene": "room.bscene", "additive": true }));
    let drop_room = b.node("unloadScene", json!({ "scene": "room.bscene" }));
    b.link(stop_cutscene, "then", add_room, "run");
    b.link(add_room, "then", drop_room, "run");
    // Whole numbers: typed, made whole, divided with a remainder, kept in a variable.
    let seven = b.node("wholeNumber", json!({ "value": 7 }));
    let made = b.node("toWhole", json!({ "rounding": "Up" }));
    b.link(time, "seconds", made, "value");
    let rest = b.node("remainder", json!({}));
    b.link(seven, "result", rest, "a");
    b.link(made, "result", rest, "b");
    // Flags: added (the third name of an enum of flags), removed and checked.
    let lit = b.node("addFlags", json!({}));
    b.link(rest, "result", lit, "value");
    let fire = b.node("enumValue", json!({ "enum": "elements.benum", "value": 4 }));
    b.link(fire, "value", lit, "flags");
    let cooled = b.node("removeFlags", json!({ "flags": 1 }));
    b.link(lit, "result", cooled, "value");
    let burning = b.node("hasFlags", json!({ "flags": 4 }));
    b.link(cooled, "result", burning, "value");
    let keep_whole = b.node("setWholeVariable", json!({}));
    b.link(keep_color, "then", keep_whole, "run");
    b.link(cooled, "result", keep_whole, "value");
    let read_whole = b.node("wholeVariable", json!({}));
    let whole_log = b.node("log", json!({ "message": "whole" }));
    b.link(keep_whole, "then", whole_log, "run");
    b.link(read_whole, "value", whole_log, "value");
    // Typed properties, each read once.
    let count = b.property("wholeProperty", "count", json!(3));
    let count_log = b.node("log", json!({ "message": "count" }));
    b.link(whole_log, "then", count_log, "run");
    b.link(count, "value", count_log, "value");
    let on = b.property("flagProperty", "on", json!(true));
    let on_gate = b.node("branch", json!({}));
    b.link(count_log, "then", on_gate, "run");
    b.link(on, "value", on_gate, "condition");
    let offset = b.property("vectorProperty", "offset", json!([1.0, 2.0, 3.0]));
    let offset_parts = b.node("split", json!({}));
    b.link(offset, "value", offset_parts, "vector");
    let offset_log = b.node("log", json!({ "message": "offset" }));
    b.link(on_gate, "true", offset_log, "run");
    b.link(offset_parts, "y", offset_log, "value");
    let tint = b.property("colorProperty", "tint", json!([0.5, 0.5, 1.0]));
    let keep_tint = b.node("setColorVariable", json!({}));
    b.link(offset_log, "then", keep_tint, "run");
    b.link(tint, "value", keep_tint, "value");
    let label = b.property("textProperty", "label", json!("hi"));
    let label_log = b.node("log", json!({ "message": "label" }));
    b.link(keep_tint, "then", label_log, "run");
    b.link(label, "value", label_log, "text");
    let other = b.property("objectProperty", "target", json!(null));
    let other_name = b.node("nameOf", json!({}));
    b.link(other, "value", other_name, "target");
    let other_gate = b.node("branch", json!({}));
    b.link(label_log, "then", other_gate, "run");
    b.link(other, "found", other_gate, "condition");
    let other_log = b.node("log", json!({ "message": "target" }));
    b.link(other_gate, "true", other_log, "run");
    b.link(other_name, "result", other_log, "text");
    // A function, called once.
    declare(&mut b, "helper", &[("x", VariableType::Number)], &[("y", VariableType::Number)]);
    let helper = function_node(&mut b, "functionStart", "helper");
    let helper_back = function_node(&mut b, "functionReturn", "helper");
    b.link(helper, "then", helper_back, "run");
    b.link(helper, "x", helper_back, "y");
    let helped = function_node(&mut b, "callFunction", "helper");
    b.link(other_log, "then", helped, "run");
    // Negate, on a number.
    let flipped = b.node("negate", json!({}));
    b.link(time, "seconds", flipped, "value");
    let flipped_log = b.node("log", json!({ "message": "flipped" }));
    b.link(helped, "then", flipped_log, "run");
    b.link(flipped, "result", flipped_log, "value");
    // Set Property, one of each type, on the properties declared above.
    let mut after = (flipped_log, "then");
    for (kind, name, value) in [
        ("setProperty", "unused", json!(4.0)),
        ("setWholeProperty", "count", json!(5)),
        ("setFlagProperty", "on", json!(true)),
        ("setVectorProperty", "offset", json!([1.0, 2.0, 3.0])),
        ("setColorProperty", "tint", json!([0.2, 0.3, 0.4])),
        ("setTextProperty", "label", json!("set")),
    ] {
        let set = b.node(kind, json!({ "name": name, "value": value }));
        b.link(after.0, after.1, set, "run");
        after = (set, "then");
    }
    let set_target = b.node("setObjectProperty", json!({ "name": "target" }));
    b.link(after.0, after.1, set_target, "run");
    b.link(me, "object", set_target, "value");
    // The interface: its events, and building and changing it (the object has none, so nothing shows).
    let pressed = b.node("interfacePressed", json!({ "element": "Start" }));
    let set_text = b.node("setInterfaceValue", json!({ "element": "Title", "type": "Text" }));
    b.link(pressed, "then", set_text, "run");
    b.link(other_name, "result", set_text, "text");
    let changed = b.node("interfaceChanged", json!({ "element": "Volume" }));
    let set_value = b.node("setInterfaceValue", json!({ "element": "Bar" }));
    b.link(changed, "then", set_value, "run");
    b.link(changed, "value", set_value, "value");
    let show = b.node("showInterface", json!({}));
    b.link(set_target, "then", show, "run");
    let add = b.node("addInterfaceElement", json!({ "into": "List", "what": "ui/slot.bui" }));
    b.link(show, "then", add, "run");
    let remove_element = b.node("removeInterfaceElement", json!({}));
    b.link(add, "then", remove_element, "run");
    // Focus, style and classes, and hearing where the focus went.
    let focused = b.node("interfaceFocused", json!({ "element": "Slot0" }));
    let restyle = b.node("setInterfaceStyle", json!({ "element": "Slot0", "property": "borderColor" }));
    b.link(focused, "then", restyle, "run");
    let reclass = b.node("setInterfaceClass", json!({ "element": "Slot0", "class": "selected", "change": "Only This" }));
    b.link(restyle, "then", reclass, "run");
    let focus = b.node("focusInterface", json!({ "element": "Slot1" }));
    b.link(reclass, "then", focus, "run");
    // Reading the interface: a value and a text, logged.
    let read_value = b.node("interfaceValue", json!({ "element": "Volume" }));
    let read_text = b.node("interfaceValue", json!({ "element": "Name", "type": "Text" }));
    let read_log = b.node("log", json!({ "message": "read" }));
    b.link(remove_element, "then", read_log, "run");
    b.link(read_value, "value", read_log, "value");
    b.link(read_text, "text", read_log, "text");
    // Particles: started, burst and stopped (the object has no emitter, so nothing shows).
    let play = b.node("playParticles", json!({}));
    b.link(read_log, "then", play, "run");
    let burst = b.node("burstParticles", json!({ "count": 5 }));
    b.link(play, "then", burst, "run");
    let stop = b.node("stopParticles", json!({}));
    b.link(burst, "then", stop, "run");
    let found_gate = b.node("branch", json!({}));
    b.link(stop, "then", found_gate, "run");
    b.link(read_value, "found", found_gate, "condition");
    // An event this script declares: triggered on every object, and heard here.
    b.0.add_event("Hit").unwrap();
    let hit = vec![bayleaf_graph::Param::new("power".to_owned(), VariableType::Number)];
    b.0.set_event(&CATALOG, "Hit", None, Some(hit.clone()), &super::EVENT_KINDS).unwrap();
    let hit_pins = bayleaf_graph::param_pins(&hit);
    let trigger_hit = b.node("triggerEvent", json!({ "event": "Hit", "params": hit_pins }));
    b.link(found_gate, "true", trigger_hit, "run");
    let on_hit = b.node("eventStart", json!({ "event": "Hit", "params": hit_pins }));
    let heard = b.node("log", json!({ "message": "hit" }));
    b.link(on_hit, "then", heard, "run");
    b.link(on_hit, "power", heard, "value");
    // This script as a component: subscribed to, triggered on, and heard; its object named.
    let me_component = b.node("thisComponent", json!({}));
    let my_object = b.node("componentObject", json!({}));
    b.link(me_component, "component", my_object, "component");
    let named = b.node("nameOf", json!({}));
    b.link(my_object, "object", named, "target");
    // This script as one of its own type: As finds it is one.
    let as_test = b.node("asComponent", json!({ "type": "Test" }));
    b.link(me_component, "component", as_test, "component");
    // A type's own nodes: a field read and set on a component of the type, and an action of it.
    let transform_x = b.node("componentField", json!({ "type": "Transform", "field": "scale" }));
    let set_scale = b.node("setComponentField", json!({ "type": "Transform", "field": "scale" }));
    b.link(transform_x, "value", set_scale, "value");
    let subscribe = b.node("subscribeEvent", json!({ "script": "Test", "event": "Hit", "params": hit_pins }));
    b.link(trigger_hit, "then", subscribe, "run");
    b.link(me_component, "component", subscribe, "component");
    let on_me = b.node("triggerComponentEvent", json!({ "script": "Test", "event": "Hit", "params": hit_pins }));
    b.link(subscribe, "then", on_me, "run");
    b.link(me_component, "component", on_me, "component");
    let unsubscribe = b.node("unsubscribeEvent", json!({ "script": "Test", "event": "Hit", "params": hit_pins }));
    b.link(on_me, "then", unsubscribe, "run");
    b.link(me_component, "component", unsubscribe, "component");
    b.link(unsubscribe, "then", set_scale, "run");
    let heard_from = b.node("componentEventStart", json!({ "script": "Test", "event": "Hit", "params": hit_pins }));
    let from = b.node("componentObject", json!({}));
    b.link(heard_from, "source", from, "component");
    let heard_log = b.node("log", json!({ "message": "" }));
    b.link(heard_from, "then", heard_log, "run");
    b.link(named, "result", heard_log, "text");
    // A list and a map the script declares: changed, read, and gone through.
    shaped_variable(&mut b, "Seen", VariableType::Vector, Shape::List, None);
    shaped_property(&mut b, "Names", VariableType::Object, Shape::Map, None);
    let list = json!({ "name": "Seen", "item": ["vector"] });
    let map = json!({ "name": "Names", "item": ["object"] });
    let mut previous = set_scale;
    for kind in ["listAdd", "listInsert", "listSet", "listRemove", "listForEach", "listClear", "mapSet", "mapForEach", "mapRemove", "mapClear"] {
        let action = b.node(kind, if kind.starts_with("list") { list.clone() } else { map.clone() });
        b.link(previous, "then", action, "run");
        previous = action;
    }
    let me_too = b.node("thisObject", json!({}));
    let set_name = b.0.nodes.iter().find(|n| n.kind == "mapSet").map(|n| n.id).unwrap();
    b.link(me_too, "object", set_name, "value");
    let item = b.node("listItem", list.clone());
    let item_at = b.node("split", json!({}));
    b.link(item, "value", item_at, "vector");
    let value = b.node("mapGet", map.clone());
    let named_too = b.node("nameOf", json!({}));
    b.link(value, "value", named_too, "target");
    for (kind, settings, pin, text) in
        [("listLength", list.clone(), "length", Some((named_too, "result"))), ("listFind", list, "index", None), ("mapCount", map, "count", None)]
    {
        let read = b.node(kind, settings);
        let said = b.node("log", json!({ "message": kind }));
        b.link(previous, "then", said, "run");
        b.link(read, pin, said, "value");
        if let Some((node, pin)) = text {
            b.link(node, pin, said, "text");
        }
        previous = said;
    }
    let gate = b.node("branch", json!({}));
    b.link(previous, "then", gate, "run");
    let either = b.node("or", json!({}));
    b.link(item, "found", either, "a");
    b.link(value, "found", either, "b");
    b.link(either, "result", gate, "condition");
    let at = b.node("log", json!({ "message": "at" }));
    b.link(gate, "true", at, "run");
    b.link(item_at, "x", at, "value");
    // The list and the map passed on through pins: Get List into List Length, Get Map into Map Count.
    let whole_list = b.node("getList", json!({ "name": "Seen", "item": ["vector"] }));
    let whole_map = b.node("getMap", json!({ "name": "Names", "item": ["object"] }));
    let counted = b.node("listLength", json!({ "item": ["vector"] }));
    b.link(whole_list, "list", counted, "list");
    let keys = b.node("mapCount", json!({ "item": ["object"] }));
    b.link(whole_map, "map", keys, "map");
    let sizes = b.node("log", json!({ "message": "sizes" }));
    b.link(at, "then", sizes, "run");
    b.link(counted, "length", sizes, "value");
    let more = b.node("log", json!({ "message": "keys" }));
    b.link(sizes, "then", more, "run");
    b.link(keys, "count", more, "value");
    // Animation: a clip played, parameters set and the clip stopped (the object has no model, so
    // the engine would report it); its state and a joint read and logged.
    let mut previous = more;
    for (kind, settings) in [
        ("playClip", json!({ "clip": "Walk" })),
        ("setAnimationNumber", json!({ "parameter": "speed", "value": 2.0 })),
        ("setMorphWeight", json!({ "morph": "Smile", "weight": 0.5 })),
        ("setLimbWeight", json!({ "joint": "Hand.L", "weight": 0.5 })),
        ("setLimbTarget", json!({ "joint": "Hand.L" })),
        ("setLimp", json!({ "limp": false })),
        ("setAnimationFlag", json!({ "parameter": "moving" })),
        ("triggerAnimation", json!({ "parameter": "jump" })),
        ("stopClip", json!({})),
    ] {
        let action = b.node(kind, settings);
        b.link(previous, "then", action, "run");
        previous = action;
    }
    let state = b.node("animationState", json!({}));
    let joint = b.node("jointPosition", json!({ "joint": "Hand" }));
    let joint_x = b.node("split", json!({}));
    b.link(joint, "position", joint_x, "vector");
    let posed = b.node("branch", json!({}));
    b.link(previous, "then", posed, "run");
    let either_way = b.node("or", json!({}));
    b.link(state, "running", either_way, "a");
    b.link(joint, "found", either_way, "b");
    b.link(either_way, "result", posed, "condition");
    let said_joint = b.node("log", json!({ "message": "joint" }));
    b.link(posed, "false", said_joint, "run");
    b.link(joint_x, "x", said_joint, "value");
    b.link(state, "state", said_joint, "text");
    // Physics contacts: each names the other object (none arrive here).
    for kind in ["triggerEntered", "triggerLeft", "collisionStarted", "collisionEnded"] {
        let contact = b.node(kind, json!({}));
        let other = b.node("nameOf", json!({}));
        b.link(contact, "other", other, "target");
        let said = b.node("log", json!({ "message": "" }));
        b.link(contact, "then", said, "run");
        b.link(other, "result", said, "text");
    }
    // A data file's fields; the file is not there, so they read as nothing.
    let data = b.node("dataFile", json!({ "file": "data/none.bdata", "fields": ["hp:number", "name:text"] }));
    let hp = b.node("log", json!({ "message": "hp" }));
    b.link(more, "then", hp, "run");
    b.link(data, "hp", hp, "value");
    let named = b.node("log", json!({ "message": "" }));
    b.link(hp, "then", named, "run");
    b.link(data, "name", named, "text");
    // Game text: the language the game plays in, a key's text (no tables here, so the key itself).
    let language = b.node("language", json!({}));
    let worded = b.node("gameText", json!({ "key": "menu.start" }));
    let to_language = b.node("setLanguage", json!({}));
    b.link(named, "then", to_language, "run");
    b.link(language, "code", to_language, "language");
    let said_text = b.node("log", json!({ "message": "" }));
    b.link(to_language, "then", said_text, "run");
    b.link(worded, "text", said_text, "text");
    let counted = b.node("gameTextCount", json!({ "key": "shop.apples", "count": 3 }));
    let said_count = b.node("log", json!({ "message": "" }));
    b.link(said_text, "then", said_count, "run");
    b.link(counted, "text", said_count, "text");
    let said_text = said_count;
    // A sound group's volume, set to what it reads (no groups here, so 0, which changes nothing).
    let group_volume = b.node("groupVolume", json!({}));
    let set_volume = b.node("setGroupVolume", json!({}));
    b.link(said_text, "then", set_volume, "run");
    b.link(group_volume, "volume", set_volume, "volume");
    let spline_gate = b.node("branch", json!({}));
    b.link(set_volume, "then", spline_gate, "run");
    let to_spline = b.node("setPositionOf", json!({ "object": "Scripted" }));
    b.link(spline_gate, "true", to_spline, "run");
    let spline_log = b.node("log", json!({ "message": "spline" }));
    b.link(spline_gate, "false", spline_log, "run");
    // Save games: save, load and delete (no slots are listed, so load and delete ask nothing), the
    // slots (none: a count of 0 and empty names), and On Loaded.
    let save = b.node("saveGame", json!({ "slot": "slot1", "label": "Here" }));
    b.link(spline_log, "then", save, "run");
    let load = b.node("loadGame", json!({}));
    b.link(save, "then", load, "run");
    let forget = b.node("deleteSave", json!({}));
    b.link(load, "then", forget, "run");
    let slots = b.node("saveSlots", json!({ "index": 0 }));
    let slot_log = b.node("log", json!({ "message": "slots" }));
    b.link(forget, "then", slot_log, "run");
    b.link(slots, "name", slot_log, "text");
    let slot_count = b.node("log", json!({ "message": "" }));
    b.link(slot_log, "then", slot_count, "run");
    b.link(slots, "count", slot_count, "value");
    let labelled = b.node("log", json!({ "message": "" }));
    b.link(slot_count, "then", labelled, "run");
    b.link(slots, "label", labelled, "text");
    let timed = b.node("log", json!({ "message": "" }));
    b.link(labelled, "then", timed, "run");
    b.link(slots, "savedAt", timed, "text");
    let loaded = b.node("gameLoaded", json!({}));
    let said_loaded = b.node("log", json!({ "message": "loaded" }));
    b.link(loaded, "then", said_loaded, "run");
    // On Activated and On Deactivated: nothing switches this object, so neither runs.
    for (kind, message) in [("activated", "came on"), ("deactivated", "went off")] {
        let event = b.node(kind, json!({}));
        let said = b.node("log", json!({ "message": message }));
        b.link(event, "then", said, "run");
    }
    // Content packs: the game has none here, so nothing is asked and each reads 0.
    let load_pack = b.node("loadPack", json!({ "pack": "Forest" }));
    b.link(said_loaded, "then", load_pack, "run");
    let unload_pack = b.node("unloadPack", json!({ "pack": "Forest" }));
    b.link(load_pack, "then", unload_pack, "run");
    let pack_progress = b.node("packProgress", json!({ "pack": "Forest" }));
    let said_progress = b.node("log", json!({ "message": "" }));
    b.link(unload_pack, "then", said_progress, "run");
    b.link(pack_progress, "progress", said_progress, "value");
    let pack_gate = b.node("branch", json!({}));
    b.link(said_progress, "then", pack_gate, "run");
    b.link(pack_progress, "loaded", pack_gate, "condition");
    let scene_progress = b.node("sceneLoadProgress", json!({}));
    let said_scene = b.node("log", json!({ "message": "" }));
    b.link(pack_gate, "false", said_scene, "run");
    b.link(scene_progress, "progress", said_scene, "value");
    let scene_gate = b.node("branch", json!({}));
    b.link(said_scene, "then", scene_gate, "run");
    b.link(scene_progress, "waiting", scene_gate, "condition");
    // The scenes of packs added later: none here, so a count of 0 and an empty scene and pack.
    let added = b.node("addedScenes", json!({ "index": 0 }));
    let said_added = b.node("log", json!({ "message": "added" }));
    b.link(scene_gate, "false", said_added, "run");
    b.link(added, "scene", said_added, "text");
    let added_count = b.node("log", json!({ "message": "" }));
    b.link(said_added, "then", added_count, "run");
    b.link(added, "count", added_count, "value");
    let added_pack = b.node("log", json!({ "message": "" }));
    b.link(added_count, "then", added_pack, "run");
    b.link(added, "pack", added_pack, "text");
    let pack_arrived = b.node("packLoaded", json!({}));
    let said_arrived = b.node("log", json!({ "message": "pack" }));
    b.link(pack_arrived, "then", said_arrived, "run");
    // Touch, gestures, vibration and rebinding: no fingers, no gamepad and no project Input Map
    // here, so each reads nothing and asks nothing.
    let touches = b.node("touches", json!({ "index": 0 }));
    let fingers = b.node("log", json!({ "message": "" }));
    b.link(timed, "then", fingers, "run");
    b.link(touches, "count", fingers, "value");
    let finger_gate = b.node("branch", json!({}));
    b.link(fingers, "then", finger_gate, "run");
    b.link(touches, "down", finger_gate, "condition");
    let to_finger = b.node("setPosition", json!({}));
    b.link(finger_gate, "true", to_finger, "run");
    b.link(touches, "position", to_finger, "position");
    let gestures = b.node("gestures", json!({}));
    let mut gesture_then = (finger_gate, "false");
    for flag in ["tapped", "doubleTapped", "longPressed", "dragging"] {
        let gate = b.node("branch", json!({}));
        b.link(gesture_then.0, gesture_then.1, gate, "run");
        b.link(gestures, flag, gate, "condition");
        gesture_then = (gate, "false");
    }
    let gesture_log = b.node("log", json!({ "message": "" }));
    b.link(gesture_then.0, gesture_then.1, gesture_log, "run");
    b.link(gestures, "swipe", gesture_log, "value");
    let pinch_log = b.node("log", json!({ "message": "" }));
    b.link(gesture_log, "then", pinch_log, "run");
    b.link(gestures, "pinch", pinch_log, "value");
    let turn_log = b.node("log", json!({ "message": "" }));
    b.link(pinch_log, "then", turn_log, "run");
    b.link(gestures, "turn", turn_log, "value");
    let dragged = b.node("moveBy", json!({}));
    b.link(turn_log, "then", dragged, "run");
    b.link(gestures, "drag", dragged, "offset");
    let to_gesture = b.node("moveBy", json!({}));
    b.link(dragged, "then", to_gesture, "run");
    b.link(gestures, "position", to_gesture, "offset");
    let can_vibrate = b.node("padCanVibrate", json!({}));
    let vibrate_gate = b.node("branch", json!({}));
    b.link(to_gesture, "then", vibrate_gate, "run");
    b.link(can_vibrate, "can", vibrate_gate, "condition");
    let vibrate = b.node("vibratePad", json!({ "strong": 0.5 }));
    b.link(vibrate_gate, "false", vibrate, "run");
    let rebind = b.node("rebindAction", json!({ "action": "Jump", "slot": 1 }));
    b.link(vibrate, "then", rebind, "run");
    let cancel = b.node("cancelRebind", json!({}));
    b.link(rebind, "then", cancel, "run");
    let reset = b.node("resetBindings", json!({}));
    b.link(cancel, "then", reset, "run");
    let bound = b.node("actionBindings", json!({ "action": "Jump" }));
    let bound_count = b.node("log", json!({ "message": "" }));
    b.link(reset, "then", bound_count, "run");
    b.link(bound, "count", bound_count, "value");
    let bound_name = b.node("log", json!({ "message": "" }));
    b.link(bound_count, "then", bound_name, "run");
    b.link(bound, "name", bound_name, "text");
    let shared = b.node("log", json!({ "message": "" }));
    b.link(bound_name, "then", shared, "run");
    b.link(bound, "conflicts", shared, "text");
    let listening_gate = b.node("branch", json!({}));
    b.link(shared, "then", listening_gate, "run");
    b.link(bound, "listening", listening_gate, "condition");
    let sprite_image = b.node("setSpriteImage", json!({ "image": "art/hero.png" }));
    b.link(listening_gate, "false", sprite_image, "run");
    let redraw = b.node("refreshPicture", json!({}));
    b.link(sprite_image, "then", redraw, "run");
    // Behaviour tree values: this object has no tree, so each reads zero and sets nothing.
    let tree_speed = b.node("treeValue", json!({ "name": "speed" }));
    let tree_goal = b.node("treeValue", json!({ "name": "goal", "type": "Vector" }));
    let set_speed = b.node("setTreeValue", json!({ "name": "speed" }));
    b.link(redraw, "then", set_speed, "run");
    b.link(tree_speed, "value", set_speed, "value");
    let set_goal = b.node("setTreeValue", json!({ "name": "goal", "type": "Vector" }));
    b.link(set_speed, "then", set_goal, "run");
    b.link(tree_goal, "value", set_goal, "value");
    let finish_task = b.node("finishTreeTask", json!({}));
    b.link(set_goal, "then", finish_task, "run");
    // Scripts that draw: every drawing node, on the drawing events.
    let mut drawing = b.node("draw", json!({}));
    let mut pin = "then";
    for kind in ["drawLine", "drawRay", "drawArrow", "drawWireBox", "drawWireSphere", "drawWireCircle", "drawPoint", "drawText"] {
        let shape = b.node(kind, json!({}));
        b.link(drawing, pin, shape, "run");
        (drawing, pin) = (shape, "then");
    }
    let selected = b.node("drawSelected", json!({}));
    let selected_line = b.node("drawLine", json!({}));
    b.link(selected, "then", selected_line, "run");
    b.link(position, "position", selected_line, "to");
    // The hierarchy and the world: this object is at the top, so it has no parent or children.
    let parent = b.node("parentOf", json!({}));
    let children = b.node("children", json!({}));
    b.link(parent, "parent", children, "target");
    let world_position = b.node("worldPosition", json!({}));
    let world_rotation = b.node("worldRotation", json!({}));
    b.link(children, "child", world_rotation, "target");
    let facing = b.node("forward", json!({}));
    let aim = b.node("drawArrow", json!({}));
    b.link(selected_line, "then", aim, "run");
    b.link(world_position, "position", aim, "from");
    b.link(facing, "forward", aim, "to");
    let turned = b.node("drawRay", json!({}));
    b.link(aim, "then", turned, "run");
    b.link(world_rotation, "rotation", turned, "direction");
    b.link(facing, "up", turned, "from");
    let sideways = b.node("drawLine", json!({}));
    b.link(turned, "then", sideways, "run");
    b.link(facing, "right", sideways, "to");
    for kind in CATALOG.nodes.iter().map(|d| d.kind) {
        assert!(b.0.nodes.iter().any(|n| n.kind == kind), "{kind} is not in the test graph");
    }
    let (mut scene, _, mut host) = run(&b.bytes(), &[]);
    host.update(&mut scene, 0.1, 1.0, &Arc::new(Input::default()));
    assert!(host.take_faults().is_empty());
    // Sine of 0 is 0, so its power and root are 0; the made vector (0, 0.5, 0) is 0.5 long.
    assert_eq!(host.take_logs()[0].text, "Hello 0.5");
}

#[test]
fn a_child_reads_where_it_is_in_the_world_under_a_moved_and_turned_parent() {
    // Eye is 2 ahead of Rig (its -Z); Rig stands at x 10, turned a quarter round Y, so ahead is -X.
    let mut scene = Scene::new();
    let rig = scene.create_object(None, "Rig").unwrap();
    scene.set(rig, Transform { position: [10.0, 0.0, 0.0], rotation: [0.0, 90.0, 0.0], scale: [1.0; 3] }).unwrap();
    let eye = scene.create_object(Some(rig), "Eye").unwrap();
    scene.set(eye, Transform { position: [0.0, 1.5, -2.0], ..Transform::default() }).unwrap();
    scene.create_object(Some(rig), "Ear").unwrap();
    let marker = scene.create_object(None, "Marker").unwrap();
    let pointer = scene.create_object(None, "Pointer").unwrap();

    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let at = b.node("worldPosition", json!({}));
    let mark = b.node("setPositionOf", json!({ "object": "Marker" }));
    b.link(update, "then", mark, "run");
    b.link(at, "position", mark, "position");
    let facing = b.node("forward", json!({}));
    let point = b.node("setPositionOf", json!({ "object": "Pointer" }));
    b.link(mark, "then", point, "run");
    b.link(facing, "forward", point, "position");
    let parent = b.node("parentOf", json!({}));
    let named = b.node("log", json!({ "message": "parent" }));
    b.link(point, "then", named, "run");
    b.link(parent, "parent", named, "value");
    let children = b.node("children", json!({ "index": 1 }));
    b.link(parent, "parent", children, "target");
    let count = b.node("log", json!({ "message": "children" }));
    b.link(named, "then", count, "run");
    b.link(children, "count", count, "value");
    let second = b.node("log", json!({ "message": "second" }));
    b.link(count, "then", second, "run");
    b.link(children, "child", second, "value");
    let turned = b.node("worldRotation", json!({}));
    let split = b.node("split", json!({}));
    b.link(turned, "rotation", split, "vector");
    let yaw = b.node("log", json!({ "message": "yaw" }));
    b.link(second, "then", yaw, "run");
    b.link(split, "y", yaw, "value");

    let script = ScriptRef { module: "test.bscript".into(), properties: BTreeMap::new() };
    let mut host = ScriptHost::new();
    host.load_bytes(eye, 0, Path::new("test.bscript"), None, &b.bytes(), &script, &mut scene, 0.0, &Arc::new(Input::default())).unwrap();
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    assert!(host.take_faults().is_empty());
    let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4);
    let placed = transform(&scene, marker).position;
    assert!(near(placed, [8.0, 1.5, 0.0]), "the parent's turn and place carry the child: {placed:?}");
    let ahead = transform(&scene, pointer).position;
    assert!(near(ahead, [-1.0, 0.0, 0.0]), "forward turns with the parent: {ahead:?}");
    let lines: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(lines[..3], ["parent Rig", "children 2", "second Ear"]);
    let yaw: f32 = lines[3].trim_start_matches("yaw ").parse().unwrap();
    assert!((yaw - 90.0).abs() < 1e-3, "{}", lines[3]);
}

#[test]
fn messages_reach_the_named_object_after_the_step_and_variables_keep_numbers() {
    let mut sender = Builder::new();
    let update = sender.node("update", json!({}));
    let count = sender.node("variable", json!({ "name": "count" }));
    let plus = sender.node("add", json!({ "b": 1.0 }));
    sender.link(count, "value", plus, "a");
    let keep = sender.node("setVariable", json!({ "name": "count" }));
    sender.link(update, "then", keep, "run");
    sender.link(plus, "result", keep, "value");
    let send = sender.node("sendMessage", json!({ "message": "ping", "object": "Receiver" }));
    sender.link(keep, "then", send, "run");
    let again = sender.node("variable", json!({ "name": "count" }));
    sender.link(again, "value", send, "value");

    let mut receiver = Builder::new();
    let on_ping = receiver.node("message", json!({ "message": "ping" }));
    let to = receiver.node("vector", json!({}));
    receiver.link(on_ping, "value", to, "x");
    let place = receiver.node("setPosition", json!({}));
    receiver.link(on_ping, "then", place, "run");
    receiver.link(to, "vector", place, "position");
    let on_other = receiver.node("message", json!({ "message": "other" }));
    let log = receiver.node("log", json!({ "message": "other" }));
    receiver.link(on_other, "then", log, "run");

    let mut scene = Scene::new();
    let a = scene.create_object(None, "Sender").unwrap();
    let b = scene.create_object(None, "Receiver").unwrap();
    let script = ScriptRef { module: "x.bscript".into(), properties: BTreeMap::new() };
    let input = Arc::new(Input::default());
    let mut host = ScriptHost::new();
    host.load_bytes(a, 0, Path::new("sender.bscript"), None, &sender.bytes(), &script, &mut scene, 0.0, &input).unwrap();
    host.load_bytes(b, 0, Path::new("receiver.bscript"), None, &receiver.bytes(), &script, &mut scene, 0.0, &input).unwrap();
    for _ in 0..3 {
        host.update(&mut scene, 0.1, 0.0, &input);
    }
    assert!(host.take_faults().is_empty());
    assert_eq!(transform(&scene, b).position[0], 3.0, "the third ping carries the counter 3");
    assert_eq!(transform(&scene, a).position[0], 0.0, "the sender did not get its own message");
    assert!(host.take_logs().is_empty(), "On Message runs only for its own name");
}

#[test]
fn a_vector_into_a_number_input_is_a_problem_on_that_node() {
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let position = b.node("position", json!({}));
    let log = b.node("log", json!({}));
    b.link(start, "then", log, "run");
    let add = b.node("add", json!({}));
    b.link(position, "position", add, "a");
    // Log writes any value, so a number input of a node it writes takes the vector.
    let over = b.node("greater", json!({}));
    b.link(over, "result", log, "value");
    // Add gives a vector here, so linking it into a number input is refused.
    let into_number = Link { from: PinRef::new(add, "result"), to: PinRef::new(over, "a") };
    let refused = b.0.connect(&CATALOG, into_number.clone()).unwrap_err().to_string();
    assert!(refused.contains("Vector"), "{refused}");
    // A file saved with such a link still opens, and the compiler names the node to mend.
    b.0.links.push(into_number);
    let read = Graph::from_json(&b.0.to_json(), &CATALOG).expect("it opens");
    let problems = compile(&read).unwrap_err();
    assert_eq!(problems[0].node, Some(over));
    assert!(problems[0].message.contains("Split Vector"), "{problems:?}");
}

#[test]
fn a_click_spawns_and_names_must_be_given() {
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let mouse = b.node("mouseDown", json!({}));
    let branch = b.node("branch", json!({}));
    b.link(update, "then", branch, "run");
    b.link(mouse, "down", branch, "condition");
    let spawn = b.node("spawn", json!({ "prefab": "ball.bprefab" }));
    b.link(branch, "true", spawn, "run");
    let pointer = b.node("pointer", json!({}));
    b.link(pointer, "position", spawn, "position");
    let (mut scene, id, mut host) = run(&b.bytes(), &[]);
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input { pointer: Some([0.5, -0.25]), buttons: 1, ..Input::default() }));
    assert_eq!(host.take_requests(), [crate::Request::Spawn { by: id, prefab: "ball.bprefab".into(), position: [0.5, -0.25, 0.0] }]);

    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let set_of = b.node("setPositionOf", json!({}));
    b.link(start, "then", set_of, "run");
    let problems = compile(&b.0).unwrap_err();
    assert_eq!(problems[0].node, Some(set_of));
    assert!(problems[0].message.contains("name the object"));
}

#[test]
fn key_presses_run_once_per_press_and_timers_keep_time() {
    let mut b = Builder::new();
    let pressed = b.node("keyPressed", json!({ "key": "Space" }));
    let count = b.node("variable", json!({}));
    let plus = b.node("add", json!({ "b": 1.0 }));
    b.link(count, "value", plus, "a");
    let keep = b.node("setVariable", json!({}));
    b.link(pressed, "then", keep, "run");
    b.link(plus, "result", keep, "value");
    // Every 0.25 s, x of the vector variable grows by 1 and the object moves there.
    let timer = b.node("timer", json!({ "seconds": 0.25 }));
    let at = b.node("vectorVariable", json!({ "name": "spot" }));
    let step = b.node("add", json!({ "b": [1.0, 0.0, 0.0] }));
    b.link(at, "value", step, "a");
    let keep_spot = b.node("setVectorVariable", json!({ "name": "spot" }));
    b.link(timer, "then", keep_spot, "run");
    b.link(step, "result", keep_spot, "value");
    let place = b.node("setPosition", json!({}));
    b.link(keep_spot, "then", place, "run");
    let now = b.node("vectorVariable", json!({ "name": "spot" }));
    b.link(now, "value", place, "position");
    let log = b.node("log", json!({ "message": "presses" }));
    b.link(place, "then", log, "run");
    b.link(count, "value", log, "value");
    let (mut scene, id, mut host) = run(&b.bytes(), &[]);
    let held = Arc::new(Input { keys: ["Space".to_owned()].into_iter().collect(), ..Input::default() });
    let free = Arc::new(Input::default());
    // Held for three steps, let go, pressed again: two presses. Six steps of 0.1 s: two timer runs.
    for input in [&held, &held, &held, &free, &held, &free] {
        host.update(&mut scene, 0.1, 0.0, input);
    }
    assert!(host.take_faults().is_empty());
    assert_eq!(transform(&scene, id).position[0], 2.0, "the timer ran twice in 0.6 s");
    assert_eq!(host.take_logs().last().unwrap().text, "presses 2");
}
#[test]
fn gamepad_sticks_and_buttons_reach_visual_scripts() {
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let held = b.node("padButton", json!({ "button": "South" }));
    let branch = b.node("branch", json!({}));
    b.link(update, "then", branch, "run");
    b.link(held, "down", branch, "condition");
    let stick = b.node("padStick", json!({}));
    let place = b.node("setPosition", json!({}));
    b.link(branch, "true", place, "run");
    b.link(stick, "direction", place, "position");
    let (mut scene, id, mut host) = run(&b.bytes(), &[]);
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    assert_eq!(transform(&scene, id).position, [0.0; 3], "no gamepad, nothing held");
    let pad = crate::Pad { axes: [0.5, -0.25, 0.0, 0.0, 0.0, 0.0], buttons: 1 };
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input { pad: Some(pad), ..Input::default() }));
    assert_eq!(transform(&scene, id).position, [0.5, -0.25, 0.0], "South held: the object goes where the left stick points");

    let mut wrong = Builder::new();
    let start = wrong.node("start", json!({}));
    let button = wrong.node("padButton", json!({ "button": "Jump" }));
    let gate = wrong.node("branch", json!({}));
    wrong.link(start, "then", gate, "run");
    wrong.link(button, "down", gate, "condition");
    assert!(compile(&wrong.0).unwrap_err()[0].message.contains("no gamepad button Jump"));
}

#[test]
fn a_raycast_finds_the_nearest_turned_box_and_misses_when_nothing_is_there() {
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let ray = b.node("raycast", json!({ "direction": [1.0, 0.0, 0.0], "distance": 20.0 }));
    let branch = b.node("branch", json!({}));
    b.link(update, "then", branch, "run");
    b.link(ray, "hit", branch, "condition");
    let log = b.node("log", json!({ "message": "hit at" }));
    b.link(branch, "true", log, "run");
    b.link(ray, "distance", log, "value");
    let miss = b.node("log", json!({ "message": "miss" }));
    b.link(branch, "false", miss, "run");

    let (mut scene, _, mut host) = run(&b.bytes(), &[]);
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    assert_eq!(host.take_logs()[0].text, "miss", "nothing to hit yet");

    // A box collider turned 45° about Y at x = 5, and a farther one behind it; nearer still, a cube
    // mesh without a collider, which rays pass through.
    let solid = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
    for (name, x) in [("Near", 5.0), ("Far", 9.0)] {
        let id = scene.create_object(None, name).unwrap();
        scene.add_component(id, "collider").unwrap();
        scene.set_component(id, "collider", solid.clone()).unwrap();
        scene.set_component(id, "transform", json!({"position": [x, 0, 0], "rotation": [0, 45, 0], "scale": [1, 1, 1]})).unwrap();
    }
    let ghost = scene.create_object(None, "Ghost").unwrap();
    scene.add_component(ghost, "mesh").unwrap();
    scene.set_component(ghost, "mesh", json!({"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5})).unwrap();
    scene.set_component(ghost, "transform", json!({"position": [2, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]})).unwrap();
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    let text = host.take_logs()[0].text.clone();
    let distance: f32 = text.trim_start_matches("hit at ").parse().unwrap();
    assert!((distance - (5.0 - std::f32::consts::FRAC_1_SQRT_2)).abs() < 0.01, "the corner of the turned box is hit first, past the mesh: {text}");
}

#[test]
fn a_raycast_finds_a_child_where_its_parent_was_moved_between_steps() {
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let ray = b.node("raycast", json!({ "direction": [1.0, 0.0, 0.0], "distance": 50.0 }));
    let log = b.node("log", json!({ "message": "" }));
    b.link(update, "then", log, "run");
    b.link(ray, "distance", log, "value");
    let (mut scene, _, mut host) = run(&b.bytes(), &[]);
    // A cube 5 ahead of its parent, the parent first at the origin.
    let parent = scene.create_object(None, "Holder").unwrap();
    let cube = scene.create_object(Some(parent), "Cube").unwrap();
    scene.add_component(cube, "collider").unwrap();
    scene.set(cube, Transform { position: [5.0, 0.0, 0.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
    let input = Arc::new(Input::default());
    let distance = |host: &mut ScriptHost, scene: &mut Scene| -> f32 {
        host.update(scene, 0.1, 0.0, &input);
        host.take_logs()[0].text.parse().unwrap()
    };
    let before = distance(&mut host, &mut scene);
    // Only the parent moves, outside the scripts: the cube goes with it.
    scene.set(parent, Transform { position: [10.0, 0.0, 0.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
    let after = distance(&mut host, &mut scene);
    assert!(after > before + 5.0, "the ray meets the cube farther once its parent moved: {before} then {after}");
}

#[test]
fn a_raycast_meets_a_model_collider_in_its_dent_and_a_convex_one_over_it() {
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let ray = b.node("raycast", json!({ "origin": [2.0, 2.0, 2.0], "direction": [-1.0, -1.0, -1.0], "distance": 20.0 }));
    let log = b.node("log", json!({ "message": "" }));
    b.link(update, "then", log, "run");
    b.link(ray, "distance", log, "value");
    let (mut scene, _, mut host) = run(&b.bytes(), &[]);
    // A unit cube with the corner facing the ray pulled in to its middle.
    let mut positions: Vec<[f32; 3]> = (0..8).map(|i| [i & 1, (i >> 1) & 1, (i >> 2) & 1].map(|b| b as f32 - 0.5)).collect();
    positions[7] = [0.0; 3];
    let faces: [[u32; 4]; 6] = [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
    let indices: Vec<u32> = faces.iter().flat_map(|[a, b, c, d]| [*a, *b, *c, *a, *c, *d]).collect();
    use bayleaf_assets::collision::ColliderMesh;
    let mut models = crate::ColliderModels::new();
    models.insert("mesh:dent.glb".to_owned(), ColliderMesh::surface(&positions, &indices).unwrap());
    models.insert("convex:dent.glb".to_owned(), ColliderMesh::convex(&positions).unwrap());
    host.set_collider_models(models);
    let rock = scene.create_object(None, "Rock").unwrap();
    scene.add_component(rock, "collider").unwrap();
    let input = Arc::new(Input::default());
    let mut distance_as = |scene: &mut Scene, shape: &str, model: &str| -> f32 {
        let collider = json!({"shape": shape, "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false, "model": model});
        scene.set_component(rock, "collider", collider).unwrap();
        host.update(scene, 0.1, 0.0, &input);
        host.take_logs()[0].text.parse().unwrap()
    };
    let (surface, convex, plain) =
        (distance_as(&mut scene, "mesh", "dent.glb"), distance_as(&mut scene, "convex", "dent.glb"), distance_as(&mut scene, "box", ""));
    assert!(plain < convex && convex < surface, "the box's corner, then the convex shape over the dent, then the dent itself: {plain}, {convex}, {surface}");
    assert!((surface - 2.0 * 3f32.sqrt()).abs() < 1e-3, "the ray reaches the dent at the cube's middle: {surface}");
    let missing = distance_as(&mut scene, "mesh", "gone.glb");
    assert_eq!(missing, plain, "a model collider without its model is a box of its size");
}

#[test]
fn a_raycast_meets_a_plane_collider_at_its_face_whatever_its_size_across() {
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let ray = b.node("raycast", json!({ "origin": [1.0, 5.0, 1.0], "direction": [0.0, -1.0, 0.0], "distance": 20.0 }));
    let log = b.node("log", json!({ "message": "" }));
    b.link(update, "then", log, "run");
    b.link(ray, "distance", log, "value");
    let (mut scene, _, mut host) = run(&b.bytes(), &[]);
    let floor = scene.create_object(None, "Floor").unwrap();
    scene.add_component(floor, "collider").unwrap();
    let input = Arc::new(Input::default());
    let mut distance_as = |scene: &mut Scene, shape: &str| -> f32 {
        let collider = json!({"shape": shape, "plane": "xz", "size": [4, 6, 4], "friction": 0.5, "restitution": 0, "trigger": false});
        scene.set_component(floor, "collider", collider).unwrap();
        host.update(scene, 0.1, 0.0, &input);
        host.take_logs()[0].text.parse().unwrap()
    };
    let (plane, block) = (distance_as(&mut scene, "plane"), distance_as(&mut scene, "box"));
    assert!((plane - 5.0).abs() < 1e-4, "the ray meets the plane's face, its size along Y not used: {plane}");
    assert!(block < plane, "a box of the same size is met on its top: {block}");
}

#[test]
fn a_raycast_meets_2d_colliders_at_any_depth_by_their_outline() {
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let ray = b.node("raycast", json!({ "direction": [1.0, 0.0, 0.0], "distance": 50.0 }));
    let log = b.node("log", json!({ "message": "" }));
    b.link(update, "then", log, "run");
    b.link(ray, "distance", log, "value");
    let (mut scene, _, mut host) = run(&b.bytes(), &[]);
    let collider = |changes: serde_json::Value| {
        let mut c = json!({"shape": "box", "size": [1, 1], "offset": [0, 0], "points": [], "friction": 0.5, "restitution": 0, "trigger": false});
        for (field, value) in changes.as_object().unwrap() {
            c[field] = value.clone();
        }
        c
    };
    let place = |scene: &mut Scene, name: &str, value: serde_json::Value, at: [f64; 3]| {
        let id = scene.create_object(None, name).unwrap();
        scene.add_component(id, "collider2d").unwrap();
        scene.set_component(id, "collider2d", value).unwrap();
        scene.set(id, Transform { position: at, rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
        id
    };
    // A trigger in the way, then an arrow pointing back at the ray, both at other depths.
    place(&mut scene, "Zone", collider(json!({"trigger": true})), [2.0, 0.0, -4.0]);
    let arrow = place(&mut scene, "Arrow", collider(json!({"shape": "polygon", "points": [[-1, -1], [1, 0], [-1, 1]]})), [5.0, 0.0, 3.0]);
    let input = Arc::new(Input::default());
    let mut distance = |scene: &mut Scene| -> f32 {
        host.update(scene, 0.1, 0.0, &input);
        host.take_logs()[0].text.parse().unwrap()
    };
    let to_arrow = distance(&mut scene);
    assert!((to_arrow - 4.0).abs() < 1e-3, "the ray passes the trigger and meets the arrow's back edge: {to_arrow}");
    // A circle half a unit wide whose centre is one unit past the object.
    scene.set_component(arrow, "collider2d", collider(json!({"shape": "circle", "offset": [1, 0]}))).unwrap();
    let to_circle = distance(&mut scene);
    assert!((to_circle - 5.5).abs() < 1e-3, "the circle is met where its offset puts it: {to_circle}");
}

#[test]
fn a_raycast_meets_a_tile_maps_solid_tiles_and_passes_the_others() {
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let ray = b.node("raycast", json!({ "origin": [0.5, 6.0, 0.0], "distance": 50.0 }));
    let ball = b.node("raycast", json!({ "origin": [0.5, 6.0, 0.0], "distance": 50.0, "radius": 0.25 }));
    let log_ray = b.node("log", json!({ "message": "" }));
    let log_ball = b.node("log", json!({ "message": "" }));
    b.link(update, "then", log_ray, "run");
    b.link(log_ray, "then", log_ball, "run");
    b.link(ray, "distance", log_ray, "value");
    b.link(ball, "distance", log_ball, "value");
    let (mut scene, _, mut host) = run(&b.bytes(), &[]);
    // Grass (tile 0) on top that a walker passes, a solid ground tile (1) under it, drawn at another depth.
    let map = scene.create_object(None, "Level").unwrap();
    scene.add_component(map, "tileMap").unwrap();
    let cells = json!({"tileSet": "tiles.btileset", "cellSize": [1, 1], "color": [1, 1, 1, 1], "cells": [[0, 1, 1], [0, 3, 0]]});
    scene.set_component(map, "tileMap", cells).unwrap();
    scene.set(map, Transform { position: [0.0, 0.0, -2.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
    let tiles = bayleaf_scene::tiles::TileSet { solid: vec![1], ..bayleaf_scene::tiles::TileSet::cut("tiles.png", 32, 16, [16, 16]).unwrap() };
    host.set_tile_sets([("tiles.btileset".to_owned(), Arc::new(tiles))].into());
    let input = Arc::new(Input::default());
    host.update(&mut scene, 0.1, 0.0, &input);
    let logs = host.take_logs();
    let (ray, ball): (f32, f32) = (logs[0].text.parse().unwrap(), logs[1].text.parse().unwrap());
    assert!((ray - 4.0).abs() < 1e-3, "the ray passes the grass and meets the solid tile's top: {ray}");
    assert!((ball - 3.75).abs() < 1e-3, "a ball stops its radius above it: {ball}");
}

#[test]
fn a_raycast_meets_a_hexagonal_map_s_solid_hexagon_on_layers_that_collide() {
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let ray = b.node("raycast", json!({ "origin": [0.75, 6.0, 0.0], "distance": 50.0 }));
    let log_ray = b.node("log", json!({ "message": "" }));
    b.link(update, "then", log_ray, "run");
    b.link(ray, "distance", log_ray, "value");
    let (mut scene, _, mut host) = run(&b.bytes(), &[]);
    // Cell (0, 0)'s hexagon has its top corner at (0.5, 1); a solid cell higher up is on a layer
    // that does not collide.
    let map = scene.create_object(None, "Level").unwrap();
    scene.add_component(map, "tileMap").unwrap();
    let layers = json!([{"name": "Ground", "cells": [[0, 0, 1]]}, {"name": "Decor", "collides": false, "cells": [[0, 4, 1]]}]);
    let value = json!({"tileSet": "tiles.btileset", "cellSize": [1, 1], "color": [1, 1, 1, 1], "grid": "hexPointyTop", "tileLayers": layers});
    scene.set_component(map, "tileMap", value).unwrap();
    let tiles = bayleaf_scene::tiles::TileSet { solid: vec![1], ..bayleaf_scene::tiles::TileSet::cut("tiles.png", 32, 16, [16, 16]).unwrap() };
    host.set_tile_sets([("tiles.btileset".to_owned(), Arc::new(tiles))].into());
    let input = Arc::new(Input::default());
    host.update(&mut scene, 0.1, 0.0, &input);
    let logs = host.take_logs();
    let ray: f32 = logs[0].text.parse().unwrap();
    assert!((ray - 5.125).abs() < 1e-3, "the ray passes the layer that does not collide and meets the hexagon's sloping top: {ray}");
}

#[test]
fn areas_and_every_ray_hit_find_colliders_only() {
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let near = b.node("forEachNear", json!({ "radius": 3.0 }));
    let boxed = b.node("forEachInBox", json!({ "centre": [6.0, 0.0, 0.0], "size": [3.0, 0.2, 0.2], "rotation": [0.0, 0.0, 90.0] }));
    let hits = b.node("forEachRayHit", json!({ "origin": [-10.0, 0.0, 0.0], "direction": [1.0, 0.0, 0.0], "distance": 50.0 }));
    b.link(update, "then", near, "run");
    b.link(near, "then", boxed, "run");
    b.link(boxed, "then", hits, "run");
    for (each, label) in [(near, "near"), (boxed, "box"), (hits, "ray")] {
        let name = b.node("nameOf", json!({}));
        b.link(each, "object", name, "target");
        let log = b.node("log", json!({ "message": label }));
        b.link(each, "each", log, "run");
        b.link(name, "result", log, "text");
    }
    let (mut scene, _, mut host) = run(&b.bytes(), &[]);
    let mut place = |name: &str, component: &str, value: serde_json::Value, at: [f64; 3], size: f32| {
        let id = scene.create_object(None, name).unwrap();
        scene.add_component(id, component).unwrap();
        scene.set_component(id, component, value).unwrap();
        scene.set(id, Transform { position: at, rotation: [0.0; 3], scale: [size; 3] }).unwrap();
    };
    let solid = |trigger: bool| json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": trigger});
    place("Crate", "collider", solid(false), [2.0, 0.0, 0.0], 1.0);
    place("Far", "collider", solid(false), [4.6, 0.0, 0.0], 1.0);
    place("Pole", "collider", solid(false), [6.0, 1.2, 0.0], 0.4);
    place("Zone", "collider", solid(true), [-1.0, 0.0, 0.0], 1.0);
    place("Decor", "mesh", json!({"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5}), [1.0, 0.0, 0.0], 1.0);
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(
        logs,
        ["near Crate", "box Pole", "ray Crate", "ray Far"],
        "triggers and meshes without a collider are left out, the box is turned, the ray's hits come nearest first"
    );
}

#[test]
fn set_component_on_an_object_without_it_says_so_once() {
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let brighten = b.node("setComponent", json!({ "component": "Point Light" }));
    b.link(update, "then", brighten, "run");
    let bright = b.node("number", json!({ "value": 5.0 }));
    b.link(bright, "value", brighten, "intensity");
    let (mut scene, _, mut host) = run(&b.bytes(), &[]);
    for _ in 0..3 {
        host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    }
    assert!(host.take_requests().is_empty(), "nothing to set");
    let lines: Vec<String> = host.take_logs().into_iter().map(|l| l.text).filter(|l| l.contains("did nothing")).collect();
    assert_eq!(lines.len(), 1, "said once, not every step: {lines:?}");
    assert!(lines[0].contains("has no Point Light"), "{lines:?}");
}

#[test]
fn set_lighting_asks_for_the_values_it_has_links_for() {
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let light = b.node("getLighting", json!({}));
    let relight = b.node("setLighting", json!({}));
    b.link(update, "then", relight, "run");
    // The ambient light doubled; the sun's colour from the sky's.
    let doubled = b.node("multiply", json!({ "b": 2.0 }));
    b.link(light, "ambient", doubled, "a");
    b.link(doubled, "result", relight, "ambient");
    b.link(light, "skyColor", relight, "sunColor");
    let (mut scene, id, mut host) = run(&b.bytes(), &[]);
    host.set_lighting(json!({ "ambient": 0.75, "skyColor": [0.25, 0.5, 1.0], "sun": true }));
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    let mut asked = host.take_requests();
    asked.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
    assert_eq!(
        asked,
        [
            crate::Request::SetLighting { by: id, field: "ambient".to_owned(), value: [1.5, 0.0, 0.0] },
            crate::Request::SetLighting { by: id, field: "sunColor".to_owned(), value: [0.25, 0.5, 1.0] },
        ],
        "only the linked values are asked for"
    );
}

#[test]
fn rays_look_on_the_layers_they_are_given_and_objects_change_layer() {
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let hits = b.node("forEachRayHit", json!({ "origin": [-10.0, 0.0, 0.0], "direction": [1.0, 0.0, 0.0], "distance": 50.0, "layers": "player, Triggers" }));
    b.link(update, "then", hits, "run");
    let layer = b.node("layerOf", json!({}));
    b.link(hits, "object", layer, "target");
    let log = b.node("log", json!({ "message": "on" }));
    b.link(hits, "each", log, "run");
    b.link(layer, "name", log, "text");
    b.link(layer, "number", log, "value");
    let move_me = b.node("setLayer", json!({ "layer": "Triggers" }));
    b.link(hits, "then", move_me, "run");
    let (mut scene, id, mut host) = run(&b.bytes(), &[]);
    let solid = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
    for (name, at, layer) in [("Crate", 2.0, 0), ("Hero", 4.0, 1), ("Gate", 6.0, 2)] {
        let object = scene.create_object(None, name).unwrap();
        scene.add_component(object, "collider").unwrap();
        scene.set_component(object, "collider", solid.clone()).unwrap();
        scene.set(object, Transform { position: [at, 0.0, 0.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
        if layer > 0 {
            scene.set(object, bayleaf_scene::components::Layer(layer)).unwrap();
        }
    }
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["on Player 1", "on Triggers 2"], "the ray passes the crate on Default; names are found whatever their letter case");
    assert_eq!(host.take_requests(), [crate::Request::SetLayer { by: id, object: id, layer: 2 }]);

    // A layer the project has not named stops the script and says which.
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let nowhere = b.node("setLayer", json!({ "layer": "Nowhere" }));
    b.link(update, "then", nowhere, "run");
    let (mut scene, _, mut host) = run(&b.bytes(), &[]);
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    assert!(host.take_requests().is_empty());
    let faults = host.take_faults();
    assert!(faults.iter().any(|f| f.error.to_string().contains("Nowhere")), "{faults:?}");
}

#[test]
fn a_ball_along_a_ray_stops_where_it_first_touches_a_box_edge_a_circle_or_a_corner() {
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let ray = b.node("raycast", json!({ "direction": [1.0, 0.0, 0.0], "distance": 50.0, "radius": 0.5 }));
    let split = b.node("split", json!({}));
    b.link(ray, "point", split, "vector");
    let logs = [b.node("log", json!({ "message": "" })), b.node("log", json!({ "message": "" })), b.node("log", json!({ "message": "" }))];
    b.link(update, "then", logs[0], "run");
    b.link(logs[0], "then", logs[1], "run");
    b.link(logs[1], "then", logs[2], "run");
    b.link(ray, "distance", logs[0], "value");
    b.link(split, "x", logs[1], "value");
    b.link(split, "y", logs[2], "value");
    let (mut scene, _, mut host) = run(&b.bytes(), &[]);
    let input = Arc::new(Input::default());
    let mut cast = |scene: &mut Scene| -> [f32; 3] {
        host.update(scene, 0.1, 0.0, &input);
        let logs = host.take_logs();
        [0, 1, 2].map(|i| logs[i].text.parse().unwrap())
    };
    let near = |got: [f32; 3], want: [f32; 3]| got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-3);
    let out_of_the_way = |scene: &mut Scene, id| scene.set(id, Transform { position: [0.0, 100.0, 0.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();

    // A cube whose bottom is 0.3 above the ray: a thin ray passes under it, the ball catches its edge.
    let cube = scene.create_object(None, "Cube").unwrap();
    scene.add_component(cube, "collider").unwrap();
    scene.set(cube, Transform { position: [5.0, 0.8, 0.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
    let edge = cast(&mut scene);
    assert!(near(edge, [4.1, 4.5, 0.3]), "the ball stops 0.5 from the cube's near bottom edge, and touches it there: {edge:?}");
    out_of_the_way(&mut scene, cube);

    // 2D colliders at other depths: a circle, then a square turned to point a corner at the ball.
    let collider = json!({"shape": "circle", "size": [1, 1], "offset": [0, 0], "points": [], "friction": 0.5, "restitution": 0, "trigger": false});
    let flat = scene.create_object(None, "Flat").unwrap();
    scene.add_component(flat, "collider2d").unwrap();
    scene.set_component(flat, "collider2d", collider.clone()).unwrap();
    scene.set(flat, Transform { position: [5.0, 0.0, -3.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
    let circle = cast(&mut scene);
    assert!(near(circle, [4.0, 4.5, 0.0]), "a circle meets the ball as one circle meets another: {circle:?}");
    let mut square = collider;
    square["shape"] = json!("box");
    scene.set_component(flat, "collider2d", square).unwrap();
    scene.set(flat, Transform { position: [5.0, 0.0, 2.0], rotation: [0.0, 0.0, 45.0], scale: [1.0; 3] }).unwrap();
    let corner = cast(&mut scene);
    let tip = 5.0 - std::f32::consts::FRAC_1_SQRT_2;
    assert!(near(corner, [tip - 0.5, tip, 0.0]), "the ball touches the square's corner: {corner:?}");
}

#[test]
fn move_by_keeps_small_steps_far_from_the_centre() {
    // Single precision rounds to 1/16 of a unit at 1000 km; double precision keeps every millimetre.
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let step = b.node("moveBy", json!({ "offset": [0.001, 0.0, 0.0] }));
    b.link(update, "then", step, "run");
    let (mut scene, id, mut host) = run(&b.bytes(), &[]);
    let far = 1.0e6;
    scene.set(id, Transform { position: [far, 0.0, 0.0], rotation: [0.0; 3], scale: [1.0; 3] }).unwrap();
    for _ in 0..100 {
        host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    }
    assert!(host.take_faults().is_empty());
    let moved = transform(&scene, id).position[0] - far;
    assert!((moved - 0.1).abs() < 1e-6, "100 steps of 1 mm make 10 cm: {moved}");
}

#[test]
fn game_state_starts_empty_counts_from_zero_and_the_first_ending_counts() {
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let before = b.node("gameValue", json!({ "name": "coins" }));
    let report = b.node("log", json!({ "message": "set before" }));
    b.link(start, "then", report, "run");
    let as_number = b.node("choose", json!({ "a": 1.0, "b": 0.0 }));
    b.link(before, "set", as_number, "condition");
    b.link(as_number, "result", report, "value");
    let add = b.node("changeGameValue", json!({ "name": "coins", "amount": 2.0 }));
    b.link(report, "then", add, "run");
    let again = b.node("changeGameValue", json!({ "name": "coins", "amount": 3.0 }));
    b.link(add, "then", again, "run");
    let lives = b.node("setGameValue", json!({ "name": "lives", "scope": "Player", "value": 3.0 }));
    b.link(again, "then", lives, "run");
    let win = b.node("endGame", json!({}));
    b.link(lives, "then", win, "run");
    let lose = b.node("endGame", json!({ "won": false }));
    b.link(win, "then", lose, "run");
    let (_, _, mut host) = run(&b.bytes(), &[]);
    assert!(host.take_faults().is_empty());
    assert_eq!(host.take_logs()[0].text, "set before 0", "nothing is set at first");
    let state = host.state();
    assert_eq!(state.game.get("coins"), Some(&5.0), "a missing value counts from 0");
    assert!(state.players.is_empty(), "with no player, player values go nowhere");
    assert_eq!(state.outcome, Some(true), "the first ending counts");
}

#[test]
fn game_values_reach_this_player_a_named_player_or_the_first_and_never_a_missing_one() {
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let mut last = (start, "then");
    for (scope, player, value) in [("This Object", "", 2.0), ("Player", "Red", 1.0), ("Player", "", 7.0), ("Player", "Nobody", 9.0), ("Player", "Rock", 9.0)] {
        let set = b.node("setGameValue", json!({ "name": "lives", "scope": scope, "player": player, "value": value }));
        b.link(last.0, last.1, set, "run");
        last = (set, "then");
    }
    let mut scene = Scene::new();
    let red = scene.create_object(None, "Red").unwrap();
    let blue = scene.create_object(None, "Blue").unwrap();
    scene.create_object(None, "Rock").unwrap();
    for player in [red, blue] {
        scene.set(player, bayleaf_scene::components::PlayerControl::default()).unwrap();
    }
    let script = ScriptRef { module: "test.bscript".into(), properties: BTreeMap::new() };
    let mut host = ScriptHost::new();
    host.load_bytes(blue, 0, Path::new("test.bscript"), None, &b.bytes(), &script, &mut scene, 0.0, &Arc::new(Input::default())).unwrap();
    assert!(host.take_faults().is_empty(), "a missing player is no fault");
    let state = host.state();
    assert_eq!(state.get(crate::Scope::Player(blue), "lives"), Some(2.0), "This Object is the script's own player");
    assert_eq!(state.get(crate::Scope::Player(red), "lives"), Some(7.0), "a named player, then the first player, which is Red");
    assert_eq!(state.players.len(), 2, "no state for a missing name or an object that is no player");
}

#[test]
fn the_menu_path_tells_where_add_component_lists_the_script_and_old_menu_nodes_move_into_it() {
    let mut b = spinner();
    b.0.menu = " Light / Flicker ".to_owned();
    let described = ScriptHost::new().describe_all("flicker.bscript", &b.bytes()).unwrap();
    assert_eq!(described.menu.as_deref(), Some("Light/Flicker"), "parts are trimmed");
    assert_eq!(ScriptHost::new().describe_all("spin.bscript", &spinner().bytes()).unwrap().menu, None, "no path, under Scripts");

    let mut bad = spinner();
    bad.0.menu = "Light//Flicker".to_owned();
    assert!(compile(&bad.0).is_err(), "an empty part is refused");

    // A version 2 file kept the path in a Menu Path node; reading it moves the path into the field.
    let mut old = serde_json::to_value(&spinner().0).unwrap();
    old["version"] = json!(2);
    old["nodes"].as_array_mut().unwrap().push(json!({ "id": 99, "kind": "menuPath", "position": [0, 0], "values": { "path": "Light/Old" } }));
    let read = Graph::from_json(&old.to_string(), &CATALOG).unwrap();
    assert_eq!(read.menu, "Light/Old");
    assert!(read.nodes.iter().all(|n| n.kind != "menuPath"), "the old node is gone");
}

#[test]
fn declared_variables_start_at_their_values_and_undeclared_ones_at_zero() {
    let mut b = Builder::new();
    b.0.add_variable("lives", bayleaf_graph::VariableType::Number, Some(json!(3.0))).unwrap();
    let start = b.node("start", json!({}));
    let lives = b.node("variable", json!({ "name": "lives" }));
    let other = b.node("variable", json!({ "name": "unnamed" }));
    let say_lives = b.node("log", json!({ "message": "lives" }));
    let say_other = b.node("log", json!({ "message": "other" }));
    b.link(start, "then", say_lives, "run");
    b.link(lives, "value", say_lives, "value");
    b.link(say_lives, "then", say_other, "run");
    b.link(other, "value", say_other, "value");
    let (_, _, mut host) = run(&b.bytes(), &[]);
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["lives 3", "other 0"]);
}

/// A script finds the objects that have a component, a tag or a script, one by one or all at once.
#[test]
fn searches_find_objects_by_component_tag_and_script_in_hierarchy_order() {
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    // Log how many lamps there are, then line every lamp up along X by its index.
    let count = b.node("countWith", json!({ "kind": "Point Light" }));
    let log = b.node("log", json!({ "message": "lamps" }));
    b.link(start, "then", log, "run");
    b.link(count, "count", log, "value");
    let each = b.node("forEachWith", json!({ "kind": "point_light" }));
    b.link(log, "then", each, "run");
    let place = b.node("setPositionOf", json!({}));
    b.link(each, "each", place, "run");
    b.link(each, "object", place, "target");
    let at = b.node("vector", json!({}));
    b.link(each, "index", at, "x");
    b.link(at, "vector", place, "position");
    // The second object tagged "goal" moves up; a name that finds nothing says so.
    let goal = b.node("findWith", json!({ "kind": "Goal", "index": 1.0 }));
    let lift = b.node("setPositionOf", json!({ "position": [0.0, 5.0, 0.0] }));
    b.link(each, "then", lift, "run");
    b.link(goal, "object", lift, "target");
    let nobody = b.node("findNamed", json!({ "name": "Nobody" }));
    let said = b.node("choose", json!({ "a": 1.0, "b": 0.0 }));
    b.link(nobody, "found", said, "condition");
    let report = b.node("log", json!({ "message": "nobody" }));
    b.link(lift, "then", report, "run");
    b.link(said, "result", report, "value");
    let movers = b.node("countWith", json!({ "kind": "My Mover" }));
    let tell = b.node("log", json!({ "message": "movers" }));
    b.link(report, "then", tell, "run");
    b.link(movers, "count", tell, "value");
    let bytes = b.bytes();

    let mut scene = Scene::new();
    let id = scene.create_object(None, "Scripted").unwrap();
    let mut make = |name: &str, component: Option<&str>, tags: &[&str]| {
        let object = scene.create_object(None, name).unwrap();
        if let Some(component) = component {
            scene.add_component(object, component).unwrap();
        }
        if !tags.is_empty() {
            scene.add_component(object, "tags").unwrap();
            scene.set_component(object, "tags", json!(tags)).unwrap();
        }
        object
    };
    let lamp_a = make("Lamp A", Some("pointLight"), &[]);
    let crate_box = make("Crate", None, &["goal"]);
    let lamp_b = make("Lamp B", Some("pointLight"), &[]);
    let flag = make("Flag", None, &["Goal"]);
    let mover = make("Mover", Some("scripts"), &[]);
    scene.set_component(mover, "scripts", json!([{ "module": "scripts/my_mover.wasm" }])).unwrap();
    let script = ScriptRef { module: "seeker.bscript".into(), properties: BTreeMap::new() };
    let mut host = ScriptHost::new();
    host.load_bytes(id, 0, Path::new("seeker.bscript"), None, &bytes, &script, &mut scene, 0.0, &Arc::new(Input::default())).unwrap();

    assert!(host.take_faults().is_empty());
    let lines: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(lines, ["lamps 2", "nobody 0", "movers 1"]);
    let x = |object| transform(&scene, object).position[0];
    assert!(x(lamp_b) > x(lamp_a), "the lamps line up in hierarchy order: {} then {}", x(lamp_a), x(lamp_b));
    assert!(transform(&scene, flag).position[1] > transform(&scene, crate_box).position[1], "the second goal moved, not the first");

    // A search left at the Point Light the editor shows compiles as that.
    let mut plain = Builder::new();
    let go = plain.node("start", json!({}));
    let counted = plain.node("countWith", json!({}));
    let said = plain.node("log", json!({ "message": "lights" }));
    plain.link(go, "then", said, "run");
    plain.link(counted, "count", said, "value");
    assert!(compile(&plain.0).is_ok(), "{:?}", compile(&plain.0).err());
}

/// A script reads a lamp's fields, asks to change some of them, and learns when an object has no
/// such component.
#[test]
fn component_fields_are_read_as_pins_and_set_only_where_linked() {
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let lamp = b.node("findNamed", json!({ "name": "Lamp" }));
    let light = b.node("tryGetComponent", json!({ "component": "Point Light" }));
    b.link(lamp, "object", light, "target");
    let log = b.node("log", json!({ "message": "intensity" }));
    b.link(start, "then", log, "run");
    b.link(light, "intensity", log, "value");
    let doubled = b.node("multiply", json!({ "b": 2.0 }));
    b.link(light, "intensity", doubled, "a");
    let brighten = b.node("setComponent", json!({ "component": "pointLight" }));
    b.link(log, "then", brighten, "run");
    b.link(lamp, "object", brighten, "target");
    b.link(doubled, "result", brighten, "intensity");
    // This object has no light: Found is false and its fields read as zeros.
    let mine = b.node("tryGetComponent", json!({ "component": "Point Light" }));
    let said = b.node("choose", json!({ "a": 1.0, "b": 0.0 }));
    b.link(mine, "found", said, "condition");
    let report = b.node("log", json!({ "message": "mine" }));
    b.link(brighten, "then", report, "run");
    b.link(said, "result", report, "value");
    let bytes = b.bytes();

    let mut scene = Scene::new();
    let id = scene.create_object(None, "Scripted").unwrap();
    let lamp_id = scene.create_object(None, "Lamp").unwrap();
    scene.add_component(lamp_id, "pointLight").unwrap();
    scene.set_component(lamp_id, "pointLight", json!({ "color": [1, 0.5, 0], "intensity": 3, "range": 10, "shadows": false })).unwrap();
    let script = ScriptRef { module: "lamps.bscript".into(), properties: BTreeMap::new() };
    let mut host = ScriptHost::new();
    host.load_bytes(id, 0, Path::new("lamps.bscript"), None, &bytes, &script, &mut scene, 0.0, &Arc::new(Input::default())).unwrap();

    assert!(host.take_faults().is_empty());
    let lines: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(lines, ["intensity 3", "mine 0"]);
    let requests = host.take_requests();
    assert_eq!(requests.len(), 1, "only the linked field is set: {requests:?}");
    let crate::Request::SetField { object, component, field, value, .. } = &requests[0] else { panic!("{requests:?}") };
    assert_eq!((*object, *component, field.as_str()), (lamp_id, "pointLight", "intensity"));
    assert!(value[0] > 3.0, "the doubled intensity: {value:?}");

    // A colour set from three numbers keeps its alpha; a true/false field takes whether it is not 0.
    assert_eq!(crate::with_field(&json!([1, 1, 1, 0.5]), [0.0, 0.25, 1.0]), Some(json!([0.0, 0.25, 1.0, 0.5])));
    assert_eq!(crate::with_field(&json!(false), [1.0, 0.0, 0.0]), Some(json!(true)));
    assert_eq!(crate::with_field(&json!("sphere"), [1.0, 0.0, 0.0]), None, "a text field is not set");

    // Physics reads its components when play starts, so setting them is refused with a reason.
    let mut physics = Builder::new();
    let go = physics.node("start", json!({}));
    let heavier = physics.node("setComponent", json!({ "component": "Rigid Body" }));
    physics.link(go, "then", heavier, "run");
    let problems = compile(&physics.0).unwrap_err();
    assert!(problems.iter().any(|p| p.message.contains("read only")), "{problems:?}");
}

/// A script reads another object's script properties by the script's name and sets one; the other
/// script sees the new value from the next step.
#[test]
fn a_script_on_another_object_is_read_and_set_like_a_component() {
    // Bob logs its speed every step.
    let mut bob = Builder::new();
    let update = bob.node("update", json!({}));
    let speed = bob.property("property", "speed", json!(2.0));
    let log = bob.node("log", json!({ "message": "speed" }));
    bob.link(update, "then", log, "run");
    bob.link(speed, "value", log, "value");
    // The reader reads Bob's speed on the object Target and sets it to 9.
    let mut reader = Builder::new();
    let update = reader.node("update", json!({}));
    let target = reader.node("findNamed", json!({ "name": "Target" }));
    let read = reader.node("tryGetComponent", json!({ "component": "Bob", "fields": ["speed"] }));
    reader.link(target, "object", read, "target");
    let said = reader.node("log", json!({ "message": "read" }));
    reader.link(update, "then", said, "run");
    reader.link(read, "speed", said, "value");
    let nine = reader.node("number", json!({ "value": 9.0 }));
    let write = reader.node("setComponent", json!({ "component": "Bob", "fields": ["speed"] }));
    reader.link(said, "then", write, "run");
    reader.link(target, "object", write, "target");
    reader.link(nine, "value", write, "speed");
    let found = reader.node("choose", json!({ "a": 1.0, "b": 0.0 }));
    reader.link(read, "found", found, "condition");
    let told = reader.node("log", json!({ "message": "found" }));
    reader.link(write, "then", told, "run");
    reader.link(found, "result", told, "value");

    let mut scene = Scene::new();
    let target_id = scene.create_object(None, "Target").unwrap();
    let reader_id = scene.create_object(None, "Reader").unwrap();
    let mut host = ScriptHost::new();
    let input = Arc::new(Input::default());
    let bob_ref = ScriptRef { module: "bob.bscript".into(), properties: BTreeMap::new() };
    host.load_bytes(target_id, 0, Path::new("bob.bscript"), None, &bob.bytes(), &bob_ref, &mut scene, 0.0, &input).unwrap();
    let reader_ref = ScriptRef { module: "reader.bscript".into(), properties: BTreeMap::new() };
    host.load_bytes(reader_id, 0, Path::new("reader.bscript"), None, &reader.bytes(), &reader_ref, &mut scene, 0.0, &input).unwrap();

    host.update(&mut scene, 0.1, 0.1, &input);
    host.update(&mut scene, 0.1, 0.2, &input);
    assert!(host.take_faults().is_empty());
    let lines: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(lines, ["speed 2", "read 2", "found 1", "speed 9", "read 9", "found 1"]);
}

/// Every script of a scene runs On Init, then every one runs On Start, whatever the hierarchy
/// order: a script above another reads the other's properties in its On Start.
#[test]
fn scripts_init_then_start_after_the_whole_scene_is_loaded() {
    let dir = std::env::temp_dir().join(format!("bayleaf-init-order-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // The reader, first in the hierarchy: On Init logs, On Start logs Health's maxHealth.
    let mut reader = Builder::new();
    let init = reader.node("init", json!({}));
    let said = reader.node("log", json!({ "message": "reader init" }));
    reader.link(init, "then", said, "run");
    let start = reader.node("start", json!({}));
    let health = reader.node("findWith", json!({ "kind": "Health" }));
    let get = reader.node("getComponent", json!({ "component": "Health", "fields": ["maxHealth"] }));
    reader.link(health, "object", get, "target");
    let log = reader.node("log", json!({ "message": "max" }));
    reader.link(start, "then", log, "run");
    reader.link(get, "maxHealth", log, "value");
    std::fs::write(dir.join("reader.bscript"), reader.0.to_json()).unwrap();
    // Health, below it: declares maxHealth 100 and logs its own On Init.
    let mut health = Builder::new();
    health.property("property", "maxHealth", json!(100.0));
    let init = health.node("init", json!({}));
    let said = health.node("log", json!({ "message": "health init" }));
    health.link(init, "then", said, "run");
    std::fs::write(dir.join("health.bscript"), health.0.to_json()).unwrap();

    let mut scene = Scene::new();
    let first = scene.create_object(None, "Reader").unwrap();
    let second = scene.create_object(None, "Player").unwrap();
    scene.add_component(first, "scripts").unwrap();
    scene.set_component(first, "scripts", json!([{ "module": "reader.bscript" }])).unwrap();
    scene.add_component(second, "scripts").unwrap();
    scene.set_component(second, "scripts", json!([{ "module": "health.bscript" }])).unwrap();
    let mut host = ScriptHost::new();
    host.load_scene(&mut scene, &dir, 0.0, &Arc::new(Input::default()));

    assert!(host.take_faults().is_empty());
    let lines: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(lines, ["reader init", "health init", "max 100"], "every init, then every start");
    std::fs::remove_dir_all(&dir).ok();
}

/// Text nodes count, cut and search by characters, so letters outside A to Z count once.
#[test]
fn text_nodes_join_measure_search_cut_replace_and_convert() {
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let mut previous = (start, "then");
    let mut line = |b: &mut Builder, message: &str, text: Option<(u32, &str)>, value: Option<(u32, &str)>| {
        let log = b.node("log", json!({ "message": message }));
        b.link(previous.0, previous.1, log, "run");
        if let Some((node, pin)) = text {
            b.link(node, pin, log, "text");
        }
        if let Some((node, pin)) = value {
            b.link(node, pin, log, "value");
        }
        previous = (log, "then");
    };
    let word = b.node("text", json!({ "value": "  Zażółć gęślą  " }));
    let trimmed = b.node("trimText", json!({}));
    b.link(word, "result", trimmed, "text");
    let length = b.node("textLength", json!({}));
    b.link(trimmed, "result", length, "text");
    line(&mut b, "trimmed", Some((trimmed, "result")), Some((length, "result")));
    let cut = b.node("textPart", json!({ "start": 2.0, "count": 4.0 }));
    b.link(trimmed, "result", cut, "text");
    line(&mut b, "part", Some((cut, "result")), None);
    let past_end = b.node("textPart", json!({ "start": 10.0, "count": 100.0 }));
    b.link(trimmed, "result", past_end, "text");
    line(&mut b, "end", Some((past_end, "result")), None);
    let found = b.node("findText", json!({ "part": "gę" }));
    b.link(trimmed, "result", found, "text");
    line(&mut b, "index", None, Some((found, "result")));
    let missing = b.node("findText", json!({ "part": "xyz" }));
    b.link(trimmed, "result", missing, "text");
    line(&mut b, "missing", None, Some((missing, "result")));
    let swapped = b.node("replaceText", json!({ "text": "a-b-c", "find": "-", "with": " + " }));
    line(&mut b, "replaced", Some((swapped, "result")), None);
    let loud = b.node("upperCase", json!({ "text": "Mixed Case 1" }));
    line(&mut b, "upper", Some((loud, "result")), None);
    let joined = b.node("joinText", json!({ "a": "Level ", "b": "" }));
    let number = b.node("numberToText", json!({ "value": 3.5 }));
    b.link(number, "result", joined, "b");
    line(&mut b, "joined", Some((joined, "result")), None);
    let parsed = b.node("textToNumber", json!({ "text": " -2.25 " }));
    line(&mut b, "parsed", None, Some((parsed, "result")));
    let bad = b.node("textToNumber", json!({ "text": "12abc" }));
    let valid = b.node("choose", json!({ "a": 1.0, "b": 0.0 }));
    b.link(bad, "valid", valid, "condition");
    line(&mut b, "bad", None, Some((valid, "result")));
    let same = b.node("sameText", json!({ "a": "abc", "b": "abc" }));
    let ends = b.node("endsWith", json!({ "text": "file.png", "part": ".png" }));
    let both = b.node("and", json!({}));
    b.link(same, "result", both, "a");
    b.link(ends, "result", both, "b");
    let said = b.node("choose", json!({ "a": 1.0, "b": 0.0 }));
    b.link(both, "result", said, "condition");
    line(&mut b, "checks", None, Some((said, "result")));
    let name = b.node("nameOf", json!({}));
    line(&mut b, "name", Some((name, "result")), None);
    // To Text also writes vectors and whole numbers.
    let point = b.node("vector", json!({ "x": 1.5, "y": -2.0, "z": 0.25 }));
    let spelled_point = b.node("numberToText", json!({}));
    b.link(point, "vector", spelled_point, "value");
    line(&mut b, "vector", Some((spelled_point, "result")), None);
    let big = b.node("wholeNumber", json!({ "value": 123456789 }));
    let spelled_big = b.node("numberToText", json!({}));
    b.link(big, "result", spelled_big, "value");
    line(&mut b, "whole", Some((spelled_big, "result")), None);

    let (_, _, mut host) = run(&b.bytes(), &[]);
    assert!(host.take_faults().is_empty());
    let lines: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(
        lines,
        [
            "trimmed Zażółć gęślą 12",
            "part żółć",
            "end lą",
            "index 7",
            "missing -1",
            "replaced a + b + c",
            "upper MIXED CASE 1",
            "joined Level 3.5",
            "parsed -2.25",
            "bad 0",
            "checks 1",
            "name Scripted",
            "vector (1.5, -2, 0.25)",
            "whole 123456789",
        ]
    );
}

/// A link turns a value into another type on its own only where nothing is lost (true/false into
/// a whole number or number, a whole number or true/false into text); what loses something or can
/// fail takes a node, and Log and To Text write any one value.
#[test]
fn links_convert_without_loss_and_nodes_convert_the_rest() {
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let mut previous = (start, "then");
    let mut line = |b: &mut Builder, message: &str, value: (u32, &str)| {
        let log = b.node("log", json!({ "message": message }));
        b.link(previous.0, previous.1, log, "run");
        b.link(value.0, value.1, log, "value");
        previous = (log, "then");
    };
    let yes = b.node("greater", json!({ "a": 2.0, "b": 1.0 }));
    let no = b.node("greater", json!({ "a": 1.0, "b": 2.0 }));
    let me = b.node("thisObject", json!({}));
    let seven = b.node("wholeNumber", json!({ "value": 7 }));
    let half = b.node("number", json!({ "value": 0.5 }));
    // Log writes any one value.
    line(&mut b, "bool", (yes, "result"));
    line(&mut b, "object", (me, "object"));
    let words = b.node("text", json!({ "value": "hi" }));
    line(&mut b, "text", (words, "result"));
    // On their own: true/false into a whole number and a number, whole numbers and true/false into text.
    let over = b.node("greater", json!({ "b": 0.75 }));
    b.link(yes, "result", over, "a");
    line(&mut b, "as number", (over, "result"));
    let rest = b.node("remainder", json!({ "a": 5 }));
    b.link(yes, "result", rest, "b");
    line(&mut b, "as whole", (rest, "result"));
    let joined = b.node("joinText", json!({}));
    b.link(seven, "result", joined, "a");
    b.link(no, "result", joined, "b");
    line(&mut b, "as text", (joined, "result"));
    // Through nodes: what loses something.
    let whole = b.node("toWhole", json!({}));
    b.link(no, "result", whole, "value");
    line(&mut b, "to whole", (whole, "result"));
    let number = b.node("toNumber", json!({}));
    b.link(yes, "result", number, "value");
    line(&mut b, "to number", (number, "result"));
    for (message, from) in [("zero is", (b.node("number", json!({ "value": 0.0 })), "value")), ("text is", (words, "result")), ("object is", (me, "object"))] {
        let truth = b.node("toTrueFalse", json!({}));
        b.link(from.0, from.1, truth, "value");
        line(&mut b, message, (truth, "result"));
    }
    let spelled = b.node("numberToText", json!({}));
    b.link(half, "value", spelled, "value");
    line(&mut b, "spelled", (spelled, "result"));
    // A number into a whole number, or a whole number into true/false, takes a node.
    for (from, to, pin) in [((half, "value"), rest, "a"), ((seven, "result"), b.node("not", json!({})), "value")] {
        let link = Link { from: PinRef::new(from.0, from.1), to: PinRef::new(to, pin) };
        assert!(b.0.connect(&CATALOG, link).is_err(), "{from:?} into {pin} needs a conversion node");
    }

    let (_, _, mut host) = run(&b.bytes(), &[]);
    assert!(host.take_faults().is_empty());
    let lines: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(
        lines,
        [
            "bool true",
            "object Scripted",
            "text hi",
            "as number true",
            "as whole 0",
            "as text 7false",
            "to whole 0",
            "to number 1",
            "zero is false",
            "text is true",
            "object is true",
            "spelled 0.5",
        ]
    );
}

/// Object, text and colour variables keep their values from step to step; an object variable says
/// when its object is gone, and a text variable cuts long text at a character.
#[test]
fn object_text_and_color_variables_last_from_step_to_step() {
    let mut b = Builder::new();
    b.0.add_variable("note", bayleaf_graph::VariableType::Text, Some(json!("Hi"))).unwrap();
    b.0.add_variable("tint", bayleaf_graph::VariableType::Color, Some(json!([0.5, 0.25, 1.0]))).unwrap();
    // On Start: keep the Box, and a text of 256 groups "aéé" (5 bytes each, 1280 bytes).
    let start = b.node("start", json!({}));
    let found = b.node("findNamed", json!({ "name": "Box" }));
    let keep = b.node("setObjectVariable", json!({ "name": "box" }));
    b.link(start, "then", keep, "run");
    b.link(found, "object", keep, "value");
    let long = b.node("replaceText", json!({ "text": "x".repeat(256), "find": "x", "with": "aéé" }));
    let keep_long = b.node("setTextVariable", json!({ "name": "long" }));
    b.link(keep, "then", keep_long, "run");
    b.link(long, "result", keep_long, "value");
    // On Update: say whether the Box is still there, the note, the long text's length and the tint.
    let update = b.node("update", json!({}));
    let read = b.node("objectVariable", json!({ "name": "box" }));
    let there = b.node("choose", json!({ "a": 1.0, "b": 0.0 }));
    b.link(read, "found", there, "condition");
    let log = b.node("log", json!({ "message": "box" }));
    b.link(update, "then", log, "run");
    b.link(there, "result", log, "value");
    let note = b.node("textVariable", json!({ "name": "note" }));
    let said = b.node("log", json!({ "message": "note" }));
    b.link(log, "then", said, "run");
    b.link(note, "value", said, "text");
    let long_now = b.node("textVariable", json!({ "name": "long" }));
    let length = b.node("textLength", json!({}));
    b.link(long_now, "value", length, "text");
    let measured = b.node("log", json!({ "message": "long" }));
    b.link(said, "then", measured, "run");
    b.link(length, "result", measured, "value");
    let tint = b.node("colorVariable", json!({ "name": "tint" }));
    let green = b.node("split", json!({}));
    b.link(tint, "value", green, "vector");
    let shade = b.node("log", json!({ "message": "green" }));
    b.link(measured, "then", shade, "run");
    b.link(green, "y", shade, "value");
    let bytes = b.bytes();

    let mut scene = Scene::new();
    let id = scene.create_object(None, "Scripted").unwrap();
    let crate_box = scene.create_object(None, "Box").unwrap();
    let script = ScriptRef { module: "keeper.bscript".into(), properties: BTreeMap::new() };
    let input = Arc::new(Input::default());
    let mut host = ScriptHost::new();
    host.load_bytes(id, 0, Path::new("keeper.bscript"), None, &bytes, &script, &mut scene, 0.0, &input).unwrap();
    host.update(&mut scene, 0.1, 0.1, &input);
    // A new object before the Box changes its handle, which the variable outlasts; then it goes.
    scene.create_object(None, "Newcomer").unwrap();
    scene.reparent(crate_box, None, Some(2)).unwrap();
    host.update(&mut scene, 0.1, 0.2, &input);
    scene.delete_object(crate_box).unwrap();
    host.update(&mut scene, 0.1, 0.3, &input);
    assert!(host.take_faults().is_empty());
    let lines: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    // 204 whole groups (1020 bytes), then "a" and one "é": 1023 bytes, cut before the next "é".
    let step = |there: &str| [format!("box {there}"), "note Hi".to_owned(), "long 614".to_owned(), "green 0.25".to_owned()];
    let expected: Vec<String> = [step("1"), step("1"), step("0")].concat();
    assert_eq!(lines, expected);
}

/// Whole numbers stay whole through math, divide without trapping, round as asked, and print every
/// digit; mixed with a number they take part as a number.
#[test]
fn whole_numbers_add_divide_round_and_print_exactly() {
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let mut previous = (start, "then");
    let mut line = |b: &mut Builder, message: &str, value: (u32, &str)| {
        let log = b.node("log", json!({ "message": message }));
        b.link(previous.0, previous.1, log, "run");
        b.link(value.0, value.1, log, "value");
        previous = (log, "then");
    };
    let whole = |b: &mut Builder, n: i64| b.node("wholeNumber", json!({ "value": n }));
    let math = |b: &mut Builder, kind: &str, a: u32, c: u32| {
        let node = b.node(kind, json!({}));
        b.link(a, "result", node, "a");
        b.link(c, "result", node, "b");
        node
    };
    let (seven, two, zero, minus_seven) = (whole(&mut b, 7), whole(&mut b, 2), whole(&mut b, 0), whole(&mut b, -7));
    let sum = math(&mut b, "add", seven, two);
    line(&mut b, "sum", (sum, "result"));
    let quotient = math(&mut b, "divide", seven, two);
    line(&mut b, "quotient", (quotient, "result"));
    let by_zero = math(&mut b, "divide", seven, zero);
    line(&mut b, "by zero", (by_zero, "result"));
    let rest = math(&mut b, "remainder", minus_seven, two);
    line(&mut b, "remainder", (rest, "result"));
    let big = whole(&mut b, 123_456_789);
    line(&mut b, "big", (big, "result"));
    for (value, rounding) in [(2.5, "Nearest"), (-2.5, "Nearest"), (-1.5, "Down"), (1.2, "Up"), (-1.9, "Toward Zero")] {
        let made = b.node("toWhole", json!({ "value": value, "rounding": rounding }));
        line(&mut b, rounding, (made, "result"));
    }
    let half = b.node("number", json!({ "value": 0.5 }));
    let mixed = b.node("add", json!({}));
    b.link(seven, "result", mixed, "a");
    b.link(half, "value", mixed, "b");
    line(&mut b, "mixed", (mixed, "result"));

    let (_, _, mut host) = run(&b.bytes(), &[]);
    assert!(host.take_faults().is_empty());
    let lines: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(
        lines,
        ["sum 9", "quotient 3", "by zero 0", "remainder -1", "big 123456789", "Nearest 3", "Nearest -3", "Down -2", "Up 2", "Toward Zero -1", "mixed 7.5",]
    );
}

/// Whole numbers whose bits are flags (an enum of flags' names): flags added stay once, flags
/// removed leave the others, and a value has flags only when it holds every one of them.
#[test]
fn flags_are_added_removed_and_checked_bit_by_bit() {
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    // Each line runs after every flow out of the one before.
    let mut previous = vec![(start, "then")];
    let follow = |b: &mut Builder, previous: &mut Vec<(u32, &'static str)>, node: u32| {
        for (from, pin) in std::mem::take(previous) {
            b.link(from, pin, node, "run");
        }
    };
    let with = |b: &mut Builder, kind: &str, value: u32, flags: i64| {
        let node = b.node(kind, json!({ "flags": flags }));
        b.link(value, "result", node, "value");
        node
    };
    // Fire (1) and Poison (4), then Fire again and Ice (2): each flag once.
    let fire_poison = b.node("wholeNumber", json!({ "value": 5 }));
    let all = with(&mut b, "addFlags", fire_poison, 3);
    let no_fire = with(&mut b, "removeFlags", all, 1);
    let gone = with(&mut b, "removeFlags", no_fire, 1);
    for (message, value) in [("added", all), ("removed", no_fire), ("removed again", gone)] {
        let log = b.node("log", json!({ "message": message }));
        follow(&mut b, &mut previous, log);
        b.link(value, "result", log, "value");
        previous.push((log, "then"));
    }
    for (message, flags) in [("has ice and poison", 6), ("has fire", 1), ("has fire and ice", 3), ("has none", 0)] {
        let has = with(&mut b, "hasFlags", no_fire, flags);
        let branch = b.node("branch", json!({}));
        follow(&mut b, &mut previous, branch);
        b.link(has, "result", branch, "condition");
        for (pin, answer) in [("true", "yes"), ("false", "no")] {
            let log = b.node("log", json!({ "message": format!("{message} {answer}") }));
            b.link(branch, pin, log, "run");
            previous.push((log, "then"));
        }
    }

    let (_, _, mut host) = run(&b.bytes(), &[]);
    assert!(host.take_faults().is_empty());
    let lines: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(lines, ["added 7", "removed 6", "removed again 6", "has ice and poison yes", "has fire no", "has fire and ice no", "has none yes"]);
}

#[test]
fn typed_properties_read_their_defaults_and_the_values_an_object_sets() {
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let mut previous = (start, "then");
    let mut log = |b: &mut Builder, message: &str, pin: &str, from: (u32, &str)| {
        let node = b.node("log", json!({ "message": message }));
        b.link(previous.0, previous.1, node, "run");
        b.link(from.0, from.1, node, pin);
        previous = (node, "then");
    };
    let count = b.property("wholeProperty", "count", json!(3));
    log(&mut b, "count", "value", (count, "value"));
    let label = b.property("textProperty", "label", json!("hi"));
    log(&mut b, "label", "text", (label, "value"));
    let on = b.property("flagProperty", "on", json!(false));
    let on_number = b.node("choose", json!({ "a": 1.0, "b": 0.0 }));
    b.link(on, "value", on_number, "condition");
    log(&mut b, "on", "value", (on_number, "result"));
    let offset = b.property("vectorProperty", "offset", json!([1.0, 2.0, 3.0]));
    let parts = b.node("split", json!({}));
    b.link(offset, "value", parts, "vector");
    log(&mut b, "offset", "value", (parts, "z"));
    let target = b.property("objectProperty", "target", json!(null));
    let target_name = b.node("nameOf", json!({}));
    b.link(target, "value", target_name, "target");
    log(&mut b, "target", "text", (target_name, "result"));
    let bytes = b.bytes();

    // What the script declares, with types and defaults.
    let declared = ScriptHost::new().describe("typed.bscript", &bytes).unwrap();
    let types: Vec<(&str, PropertyType)> = declared.iter().map(|p| (p.name.as_str(), p.ty)).collect();
    assert_eq!(
        types,
        [
            ("count", PropertyType::WholeNumber),
            ("label", PropertyType::Text),
            ("on", PropertyType::TrueFalse),
            ("offset", PropertyType::Vector),
            ("target", PropertyType::Object)
        ]
    );

    let lines = |properties: BTreeMap<String, PropertyValue>| -> Vec<String> {
        let mut scene = Scene::new();
        let id = scene.create_object(None, "Scripted").unwrap();
        scene.create_object(None, "Box").unwrap();
        let script = ScriptRef { module: "typed.bscript".into(), properties };
        let mut host = ScriptHost::new();
        let input = Arc::new(Input::default());
        host.load_bytes(id, 0, Path::new("typed.bscript"), None, &bytes, &script, &mut scene, 0.0, &input).unwrap();
        host.update(&mut scene, 0.1, 0.1, &input);
        assert!(host.take_faults().is_empty());
        host.take_logs().into_iter().map(|l| l.text).collect()
    };
    assert_eq!(lines(BTreeMap::new()), ["count 3", "label hi", "on 0", "offset 3", "target "], "the defaults");
    let set = BTreeMap::from([
        ("count".to_owned(), PropertyValue::Number(7.0)),
        ("label".to_owned(), PropertyValue::Text("hello".to_owned())),
        ("on".to_owned(), PropertyValue::Flag(true)),
        ("offset".to_owned(), PropertyValue::Triple([0.0, 0.0, 9.0])),
        ("target".to_owned(), PropertyValue::Text("Box".to_owned())),
    ]);
    assert_eq!(lines(set), ["count 7", "label hello", "on 1", "offset 9", "target Box"], "the object's values");
    // A value of the wrong type is ignored for the default.
    let wrong = BTreeMap::from([("count".to_owned(), PropertyValue::Text("seven".to_owned()))]);
    assert_eq!(lines(wrong)[0], "count 3");
}

#[test]
fn another_script_s_whole_number_property_is_read_and_set_as_a_whole_number() {
    let mut counter = Builder::new();
    let update = counter.node("update", json!({}));
    let count = counter.property("wholeProperty", "count", json!(2));
    let log = counter.node("log", json!({ "message": "count" }));
    counter.link(update, "then", log, "run");
    counter.link(count, "value", log, "value");
    // The setter sets Counter's count on Target to 7.6 made whole: 8.
    let mut setter = Builder::new();
    let update = setter.node("update", json!({}));
    let target = setter.node("findNamed", json!({ "name": "Target" }));
    let value = setter.node("toWhole", json!({ "value": 7.6, "rounding": "Nearest" }));
    let write = setter.node("setComponent", json!({ "component": "Counter", "fields": ["count:whole"] }));
    setter.link(update, "then", write, "run");
    setter.link(target, "object", write, "target");
    setter.link(value, "result", write, "count");
    let read = setter.node("getComponent", json!({ "component": "Counter", "fields": ["count:whole"] }));
    setter.link(target, "object", read, "target");
    let said = setter.node("log", json!({ "message": "read" }));
    setter.link(write, "then", said, "run");
    setter.link(read, "count", said, "value");

    let mut scene = Scene::new();
    let target_id = scene.create_object(None, "Target").unwrap();
    let setter_id = scene.create_object(None, "Setter").unwrap();
    let mut host = ScriptHost::new();
    let input = Arc::new(Input::default());
    let plain = |module: &str| ScriptRef { module: module.into(), properties: BTreeMap::new() };
    host.load_bytes(target_id, 0, Path::new("counter.bscript"), None, &counter.bytes(), &plain("counter.bscript"), &mut scene, 0.0, &input).unwrap();
    host.load_bytes(setter_id, 0, Path::new("setter.bscript"), None, &setter.bytes(), &plain("setter.bscript"), &mut scene, 0.0, &input).unwrap();
    host.update(&mut scene, 0.1, 0.1, &input);
    host.update(&mut scene, 0.1, 0.2, &input);
    assert!(host.take_faults().is_empty());
    let lines: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(lines, ["count 2", "read 2", "count 8", "read 8"]);
}

/// Declares a function on the builder's graph with typed inputs and outputs.
fn declare(b: &mut Builder, name: &str, inputs: &[(&str, VariableType)], outputs: &[(&str, VariableType)]) {
    let params = |list: &[(&str, VariableType)]| list.iter().map(|(n, ty)| bayleaf_graph::Param::new((*n).to_owned(), *ty)).collect::<Vec<_>>();
    b.0.add_function(name).unwrap();
    b.0.set_function(&CATALOG, name, None, Some(params(inputs)), Some(params(outputs)), &FUNCTION_KINDS).unwrap();
}

/// A node of a function: Function, Return or Call Function, with the function's pins.
fn function_node(b: &mut Builder, kind: &str, function: &str) -> u32 {
    let f = b.0.function(function).cloned().unwrap();
    b.node(kind, json!({ "inputs": bayleaf_graph::param_pins(&f.inputs), "outputs": bayleaf_graph::param_pins(&f.outputs), "function": function }))
}

#[test]
fn functions_take_inputs_give_back_outputs_and_may_call_themselves() {
    let mut b = Builder::new();
    // double(x, label) gives back y = 2x and said = label + "!".
    declare(&mut b, "double", &[("x", VariableType::Number), ("label", VariableType::Text)], &[("y", VariableType::Number), ("said", VariableType::Text)]);
    let begin = function_node(&mut b, "functionStart", "double");
    let twice = b.node("multiply", json!({ "b": 2.0 }));
    b.link(begin, "x", twice, "a");
    let bang = b.node("joinText", json!({ "b": "!" }));
    b.link(begin, "label", bang, "a");
    let give = function_node(&mut b, "functionReturn", "double");
    b.link(begin, "then", give, "run");
    b.link(twice, "result", give, "y");
    b.link(bang, "result", give, "said");
    // fact(n) = n > 1 ? n * fact(n - 1) : 1.
    declare(&mut b, "fact", &[("n", VariableType::Number)], &[("r", VariableType::Number)]);
    let fact = function_node(&mut b, "functionStart", "fact");
    let more = b.node("greater", json!({ "b": 1.0 }));
    b.link(fact, "n", more, "a");
    let gate = b.node("branch", json!({}));
    b.link(fact, "then", gate, "run");
    b.link(more, "result", gate, "condition");
    let less = b.node("subtract", json!({ "b": 1.0 }));
    b.link(fact, "n", less, "a");
    let again = function_node(&mut b, "callFunction", "fact");
    b.link(gate, "true", again, "run");
    b.link(less, "result", again, "n");
    let product = b.node("multiply", json!({}));
    b.link(fact, "n", product, "a");
    b.link(again, "r", product, "b");
    let give_product = function_node(&mut b, "functionReturn", "fact");
    b.link(again, "then", give_product, "run");
    b.link(product, "result", give_product, "r");
    let give_one = function_node(&mut b, "functionReturn", "fact");
    b.link(gate, "false", give_one, "run");
    b.set_value_for_tests(give_one, "r", json!(1.0));
    // On Start calls both and logs what they gave back.
    let start = b.node("start", json!({}));
    let call = function_node(&mut b, "callFunction", "double");
    b.set_value_for_tests(call, "x", json!(21.0));
    b.set_value_for_tests(call, "label", json!("hi"));
    b.link(start, "then", call, "run");
    let said = b.node("log", json!({ "message": "double" }));
    b.link(call, "then", said, "run");
    b.link(call, "said", said, "text");
    b.link(call, "y", said, "value");
    let five = function_node(&mut b, "callFunction", "fact");
    b.set_value_for_tests(five, "n", json!(5.0));
    b.link(said, "then", five, "run");
    let told = b.node("log", json!({ "message": "fact" }));
    b.link(five, "then", told, "run");
    b.link(five, "r", told, "value");

    let (_, _, mut host) = run(&b.bytes(), &[]);
    assert!(host.take_faults().is_empty());
    let lines: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(lines, ["double hi! 42", "fact 120"]);
}

#[test]
fn a_function_s_values_and_return_belong_to_its_own_actions() {
    let mut b = Builder::new();
    declare(&mut b, "f", &[("x", VariableType::Number)], &[("y", VariableType::Number)]);
    let begin = function_node(&mut b, "functionStart", "f");
    let start = b.node("start", json!({}));
    let log = b.node("log", json!({}));
    b.link(start, "then", log, "run");
    b.link(begin, "x", log, "value");
    let problems = compile(&b.0).unwrap_err();
    assert!(problems.iter().any(|p| p.node == Some(begin) && p.message.contains("read only on f's own actions")), "{problems:?}");

    let mut b = Builder::new();
    declare(&mut b, "f", &[], &[("y", VariableType::Number)]);
    let start = b.node("start", json!({}));
    let give = function_node(&mut b, "functionReturn", "f");
    b.link(start, "then", give, "run");
    let problems = compile(&b.0).unwrap_err();
    assert!(problems.iter().any(|p| p.node == Some(give)), "{problems:?}");

    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let call = b.node("callFunction", json!({ "function": "missing" }));
    b.link(start, "then", call, "run");
    let problems = compile(&b.0).unwrap_err();
    assert!(problems.iter().any(|p| p.node == Some(call) && p.message.contains("no function missing")), "{problems:?}");
}

#[test]
fn negate_turns_the_sign_of_numbers_whole_numbers_and_vectors() {
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let number = b.node("negate", json!({ "value": 5.0 }));
    let whole = b.node("negate", json!({}));
    let minus_seven = b.node("wholeNumber", json!({ "value": -7 }));
    b.link(minus_seven, "result", whole, "value");
    let vector = b.node("negate", json!({}));
    let made = b.node("vector", json!({ "x": 1.0, "y": -2.0, "z": 3.0 }));
    b.link(made, "vector", vector, "value");
    let parts = b.node("split", json!({}));
    b.link(vector, "result", parts, "vector");
    let mut previous = (start, "then");
    for (message, from, pin) in [("number", number, "result"), ("whole", whole, "result"), ("y", parts, "y")] {
        let log = b.node("log", json!({ "message": message }));
        b.link(previous.0, previous.1, log, "run");
        b.link(from, pin, log, "value");
        previous = (log, "then");
    }
    let (_, _, mut host) = run(&b.bytes(), &[]);
    let lines: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(lines, ["number -5", "whole 7", "y 2"]);
}

#[test]
fn set_property_changes_this_object_s_property_for_the_rest_of_play() {
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let set_count = b.node("setWholeProperty", json!({ "name": "count", "value": 9 }));
    b.link(start, "then", set_count, "run");
    let set_label = b.node("setTextProperty", json!({ "name": "label", "value": "changed" }));
    b.link(set_count, "then", set_label, "run");
    let count = b.property("wholeProperty", "count", json!(3));
    let label = b.property("textProperty", "label", json!("hi"));
    let log = b.node("log", json!({ "message": "now" }));
    b.link(set_label, "then", log, "run");
    b.link(label, "value", log, "text");
    b.link(count, "value", log, "value");
    // A Set Property of the wrong type for the declared property is a problem on that node.
    let wrong = b.node("setProperty", json!({ "name": "label" }));
    b.link(log, "then", wrong, "run");
    let problems = compile(&b.0).unwrap_err();
    assert!(problems.iter().any(|p| p.node == Some(wrong) && p.message.contains("text property")), "{problems:?}");
    b.0.remove_node(wrong).unwrap();

    let (_, _, mut host) = run(&b.bytes(), &[]);
    assert!(host.take_faults().is_empty());
    let lines: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(lines, ["now changed 9"]);
}

#[test]
fn property_defaults_kept_on_nodes_in_older_scripts_move_into_declared_properties() {
    let old = r#"{
      "format": "bayleaf.graph", "version": 4, "domain": "script",
      "nodes": [
        { "id": 1, "kind": "property", "position": [0, 0], "values": { "name": "speed", "default": 45.0 } },
        { "id": 2, "kind": "flagProperty", "position": [0, 60], "values": { "name": "on", "default": "True" } },
        { "id": 3, "kind": "textProperty", "position": [0, 120] }
      ]
    }"#;
    let graph = Graph::from_json(old, &CATALOG).unwrap();
    let declared: Vec<(&str, VariableType, &serde_json::Value)> = graph.properties.iter().map(|p| (p.name.as_str(), p.ty, &p.default)).collect();
    assert_eq!(
        declared,
        [("speed", VariableType::Number, &json!(45.0)), ("on", VariableType::TrueFalse, &json!(true)), ("label", VariableType::Text, &json!(""))]
    );
    assert!(graph.nodes.iter().all(|n| !n.values.contains_key("default")), "the nodes keep only the name");
    assert_eq!(graph.value(3, "name"), Some(&json!("label")), "a node without a name keeps the name it had");
}

#[test]
fn a_visual_scripts_inspector_options_reach_its_description() {
    use bayleaf_graph::PropertyOptions;
    use bayleaf_scene::inspector::InspectorItem;
    let mut b = spinner();
    let options = PropertyOptions { label: "Turn rate".into(), group: "Motion".into(), range: Some([0.0, 360.0]), slider: true, ..PropertyOptions::default() };
    b.0.set_property_options("speed", options).unwrap();
    super::check_inspector(&b.0).unwrap();
    let described = ScriptHost::new().describe_all("spin.bscript", &b.bytes()).unwrap();
    let [InspectorItem::Group { title, items, .. }] = described.inspector.as_slice() else { panic!("one group: {:?}", described.inspector) };
    assert_eq!(title, "Motion");
    let [InspectorItem::Property(speed)] = items.as_slice() else { panic!("{items:?}") };
    assert_eq!((speed.label.as_deref(), speed.range, speed.slider), (Some("Turn rate"), Some((0.0, 360.0)), true));

    // Options the host would refuse are found before the script is saved.
    b.0.set_property_options("speed", PropertyOptions { choices: vec!["a".into()], ..PropertyOptions::default() }).unwrap();
    assert!(super::check_inspector(&b.0).unwrap_err().contains("choices"));
}

#[test]
fn lerp_goes_between_and_past_its_ends_and_inverse_lerp_undoes_it() {
    use bayleaf_graph::PinType;
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let quarter = b.node("lerp", json!({ "a": 2.0, "b": 6.0, "factor": 0.25 }));
    let past = b.node("lerp", json!({ "a": 2.0, "b": 6.0, "factor": 1.5 }));
    let (two, three) = (b.node("wholeNumber", json!({ "value": 2 })), b.node("wholeNumber", json!({ "value": 3 })));
    let whole = b.node("lerp", json!({}));
    b.link(two, "result", whole, "a");
    b.link(three, "result", whole, "b");
    let position = b.node("vector", json!({ "x": 4.0, "y": 8.0 }));
    let moved = b.node("lerp", json!({ "factor": 0.5 }));
    b.link(position, "vector", moved, "b");
    let parts = b.node("split", json!({}));
    b.link(moved, "result", parts, "vector");
    let back = b.node("inverseLerp", json!({ "a": 2.0, "b": 6.0 }));
    b.link(quarter, "result", back, "value");
    let flat = b.node("inverseLerp", json!({ "a": 3.0, "b": 3.0, "value": 7.0 }));
    let mut previous = (start, "then");
    for (message, node, pin) in [
        ("quarter", quarter, "result"),
        ("past", past, "result"),
        ("whole", whole, "result"),
        ("y", parts, "y"),
        ("back", back, "result"),
        ("flat", flat, "result"),
    ] {
        let log = b.node("log", json!({ "message": message }));
        b.link(previous.0, previous.1, log, "run");
        b.link(node, pin, log, "value");
        previous = (log, "then");
    }
    let ty = |b: &Builder, node: u32| b.0.output_type(&CATALOG, &PinRef::new(node, "result"));
    assert_eq!(ty(&b, whole), PinType::Float, "between two whole numbers lies a fraction");
    assert_eq!(ty(&b, moved), PinType::Vec3, "between vectors lies a vector");

    let (mut scene, _, mut host) = run(&b.bytes(), &[]);
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["quarter 3", "past 8", "whole 2.5", "y 4", "back 0.25", "flat 0"]);
}

#[test]
fn power_root_length_and_normalize_give_their_values_and_math_outputs_take_their_inputs_type() {
    use bayleaf_graph::PinType;
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let whole = |b: &mut Builder, v: i64| b.node("wholeNumber", json!({ "value": v }));
    let (three, four) = (whole(&mut b, 3), whole(&mut b, 4));
    let (minus_two, minus_three) = (whole(&mut b, -2), whole(&mut b, -3));
    let power = |b: &mut Builder, base: u32, exponent: u32| {
        let p = b.node("power", json!({}));
        b.link(base, "result", p, "base");
        b.link(exponent, "result", p, "exponent");
        p
    };
    let whole_power = power(&mut b, three, four);
    let negative_power = power(&mut b, minus_two, minus_three);
    let half_power = b.node("power", json!({ "base": 2.0, "exponent": 0.5 }));
    let root = b.node("squareRoot", json!({ "value": 16.0 }));
    let below_zero = b.node("squareRoot", json!({ "value": -4.0 }));
    let length = b.node("vectorLength", json!({ "vector": [3.0, 4.0, 0.0] }));
    // Normalize keeps the direction at length 1, and leaves a vector of no length at 0 (not NaN).
    let unit = b.node("normalize", json!({ "vector": [3.0, 4.0, 0.0] }));
    let unit_x = b.node("split", json!({}));
    b.link(unit, "vector", unit_x, "vector");
    let zero = b.node("normalize", json!({}));
    let zero_length = b.node("vectorLength", json!({}));
    b.link(zero, "vector", zero_length, "vector");
    let mut previous = (start, "then");
    for (message, node, pin) in [
        ("whole", whole_power, "result"),
        ("negative", negative_power, "result"),
        ("half", half_power, "result"),
        ("root", root, "result"),
        ("below", below_zero, "result"),
        ("length", length, "length"),
        ("unit", unit_x, "x"),
        ("still", zero_length, "length"),
    ] {
        let log = b.node("log", json!({ "message": message }));
        b.link(previous.0, previous.1, log, "run");
        b.link(node, pin, log, "value");
        previous = (log, "then");
    }

    // What each output gives, from its inputs.
    let ty = |b: &Builder, node: u32| b.0.output_type(&CATALOG, &PinRef::new(node, "result"));
    assert_eq!(ty(&b, whole_power), PinType::Int, "whole to a whole power stays whole");
    assert_eq!(ty(&b, half_power), PinType::Float);
    assert_eq!(ty(&b, root), PinType::Float, "a root is a number even of a whole number");
    let sum = b.node("add", json!({}));
    b.link(three, "result", sum, "a");
    b.link(four, "result", sum, "b");
    assert_eq!(ty(&b, sum), PinType::Int);
    let position = b.node("position", json!({}));
    let moved = b.node("add", json!({}));
    b.link(position, "position", moved, "a");
    assert_eq!(ty(&b, moved), PinType::Vec3, "a vector in makes a vector out");
    // A whole sum feeding a whole number input cannot then take a vector.
    let remainder = b.node("remainder", json!({}));
    b.link(sum, "result", remainder, "a");
    let vector = b.0.connect(&CATALOG, Link { from: PinRef::new(position, "position"), to: PinRef::new(sum, "a") });
    assert!(vector.is_err(), "the remainder would get a vector");

    let (mut scene, _, mut host) = run(&b.bytes(), &[]);
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["whole 81", "negative 0", "half 1.414", "root 4", "below 0", "length 5", "unit 0.6", "still 0"]);
}

#[test]
fn contact_events_run_for_their_own_contact_with_the_other_object() {
    let mut b = Builder::new();
    let entered = b.node("triggerEntered", json!({}));
    let name = b.node("nameOf", json!({}));
    b.link(entered, "other", name, "target");
    let log = b.node("log", json!({ "message": "" }));
    b.link(entered, "then", log, "run");
    b.link(name, "result", log, "text");
    for (kind, message) in [("triggerLeft", "left"), ("collisionStarted", "hit"), ("collisionEnded", "parted")] {
        let event = b.node(kind, json!({}));
        let log = b.node("log", json!({ "message": message }));
        b.link(event, "then", log, "run");
    }
    let (mut scene, id, mut host) = run(&b.bytes(), &[]);
    let coin = scene.create_object(None, "Coin").unwrap();
    let input = Arc::new(Input::default());
    for contact in ["triggerEnter", "collision", "triggerExit", "collisionEnd"] {
        host.notify(&mut scene, &[(id, contact, coin)], 0.0, &input);
    }
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["Coin", "hit", "left", "parted"], "each event once, for its own contact, naming the other object");
}

#[test]
fn an_event_triggered_with_its_values_runs_on_event_which_reads_each_of_them() {
    use bayleaf_graph::Param;
    let mut b = Builder::new();
    b.0.add_event("Damaged").unwrap();
    let declared: Vec<Param> = [
        ("amount", VariableType::Number),
        ("by", VariableType::Object),
        ("note", VariableType::Text),
        ("at", VariableType::Vector),
        ("crit", VariableType::TrueFalse),
        ("count", VariableType::WholeNumber),
    ]
    .into_iter()
    .map(|(name, ty)| Param::new(name, ty))
    .collect();
    b.0.set_event(&CATALOG, "Damaged", None, Some(declared.clone()), &super::EVENT_KINDS).unwrap();
    let pins = bayleaf_graph::param_pins(&declared);
    // On start the object triggers the event on itself, with a value of each kind.
    let start = b.node("start", json!({}));
    let trigger = b.node("triggerEvent", json!({ "event": "Damaged", "params": pins }));
    for (name, value) in [("amount", json!(2.5)), ("note", json!("ouch")), ("at", json!([1.0, 2.0, 3.0])), ("crit", json!(true)), ("count", json!(7))] {
        b.0.set_value(&CATALOG, trigger, name, value).unwrap();
    }
    b.link(start, "then", trigger, "run");
    let me = b.node("thisObject", json!({}));
    b.link(me, "object", trigger, "target");
    b.link(me, "object", trigger, "by");
    // On Event logs what it brought.
    let on = b.node("eventStart", json!({ "event": "Damaged", "params": pins }));
    let by = b.node("nameOf", json!({}));
    b.link(on, "by", by, "target");
    let at = b.node("split", json!({}));
    b.link(on, "at", at, "vector");
    let mut previous = (on, "then");
    for (message, value, text) in [
        ("amount", Some((on, "amount")), None),
        ("by", None, Some((by, "result"))),
        ("note", None, Some((on, "note"))),
        ("at", Some((at, "y")), None),
        ("count", Some((on, "count")), None),
    ] {
        let log = b.node("log", json!({ "message": message }));
        b.link(previous.0, previous.1, log, "run");
        if let Some((node, pin)) = value {
            b.link(node, pin, log, "value");
        }
        if let Some((node, pin)) = text {
            b.link(node, pin, log, "text");
        }
        previous = (log, "then");
    }
    let crit = b.node("branch", json!({}));
    b.link(previous.0, previous.1, crit, "run");
    b.link(on, "crit", crit, "condition");
    let critical = b.node("log", json!({ "message": "critical" }));
    b.link(crit, "true", critical, "run");

    let (mut scene, _, mut host) = run(&b.bytes(), &[]);
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["amount 2.5", "by Scripted", "note ouch", "at 2", "count 7", "critical"], "each value arrives as it was sent");
    // The script says which events it declares, so the editor can offer them.
    let declared = ScriptHost::new().describe_all("events.bscript", &b.bytes()).unwrap().events;
    assert_eq!(declared.len(), 1);
    assert_eq!((declared[0].name.as_str(), declared[0].params.len()), ("Damaged", 6));
}

#[test]
fn an_on_events_values_are_read_only_on_its_own_actions() {
    let mut b = Builder::new();
    b.0.add_event("Ping").unwrap();
    let declared = vec![bayleaf_graph::Param::new("n".to_owned(), VariableType::Number)];
    b.0.set_event(&CATALOG, "Ping", None, Some(declared.clone()), &super::EVENT_KINDS).unwrap();
    let on = b.node("eventStart", json!({ "event": "Ping", "params": bayleaf_graph::param_pins(&declared) }));
    let update = b.node("update", json!({}));
    let log = b.node("log", json!({}));
    b.link(update, "then", log, "run");
    b.link(on, "n", log, "value");
    let problems = compile(&b.0).unwrap_err();
    assert!(problems.iter().any(|p| p.message.contains("read only on its own actions")), "{problems:?}");
}

#[test]
fn a_plain_message_such_as_an_interface_click_runs_on_event_with_its_values_at_zero() {
    let mut b = Builder::new();
    b.0.add_event("OpenDoor").unwrap();
    let declared = vec![bayleaf_graph::Param::new("speed".to_owned(), VariableType::Number)];
    b.0.set_event(&CATALOG, "OpenDoor", None, Some(declared.clone()), &super::EVENT_KINDS).unwrap();
    let on = b.node("eventStart", json!({ "event": "OpenDoor", "params": bayleaf_graph::param_pins(&declared) }));
    let log = b.node("log", json!({ "message": "open" }));
    b.link(on, "then", log, "run");
    b.link(on, "speed", log, "value");
    let (mut scene, id, mut host) = run(&b.bytes(), &[]);
    // What an element's On Click sends: the event's name, with no values.
    host.send(&mut scene, id, "OpenDoor", 0.0, 0.0, &Arc::new(Input::default()));
    host.send(&mut scene, id, "SomethingElse", 0.0, 0.0, &Arc::new(Input::default()));
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["open 0"], "the event runs once, for its own name, its value read as zero");
}

#[test]
fn a_behaviour_tree_calls_a_function_with_its_values_as_inputs_and_keeps_what_it_gives_back() {
    let mut b = Builder::new();
    // dig() logs; say(t) gives back echo = t + "!"; count(items) takes a list and gives it back as
    // kept, and grade(scores) a map by text as graded; ranks(m) takes a map by whole numbers,
    // which a tree does not hold, so no tree calls it; aim(x, spot) gives back y = 2x and back = spot.
    declare(&mut b, "dig", &[], &[]);
    let dig = function_node(&mut b, "functionStart", "dig");
    let log = b.node("log", json!({ "message": "digging" }));
    b.link(dig, "then", log, "run");
    declare(&mut b, "say", &[("t", VariableType::Text)], &[("echo", VariableType::Text)]);
    let say = function_node(&mut b, "functionStart", "say");
    let said = b.node("log", json!({ "message": "saying" }));
    b.link(say, "then", said, "run");
    let join = b.node("joinText", json!({ "b": "!" }));
    b.link(say, "t", join, "a");
    let echo = function_node(&mut b, "functionReturn", "say");
    b.link(said, "then", echo, "run");
    b.link(join, "result", echo, "echo");
    let shaped = |name: &str, ty: VariableType, shape: bayleaf_graph::Shape, key: VariableType| bayleaf_graph::Param {
        shape,
        key,
        ..bayleaf_graph::Param::new(name.to_owned(), ty)
    };
    let (list, map) = (bayleaf_graph::Shape::List, bayleaf_graph::Shape::Map);
    let pass_through = |b: &mut Builder, function: &str, input: bayleaf_graph::Param, output: bayleaf_graph::Param| {
        let (from, to) = (input.name.clone(), output.name.clone());
        b.0.add_function(function).unwrap();
        b.0.set_function(&CATALOG, function, None, Some(vec![input]), Some(vec![output]), &FUNCTION_KINDS).unwrap();
        let start = function_node(b, "functionStart", function);
        let logged = b.node("log", json!({ "message": format!("running {function}") }));
        b.link(start, "then", logged, "run");
        let give = function_node(b, "functionReturn", function);
        b.link(logged, "then", give, "run");
        b.link(start, &from, give, &to);
    };
    pass_through(
        &mut b,
        "count",
        shaped("items", VariableType::Number, list, VariableType::Text),
        shaped("kept", VariableType::Number, list, VariableType::Text),
    );
    pass_through(&mut b, "grade", shaped("scores", VariableType::Text, map, VariableType::Text), shaped("graded", VariableType::Text, map, VariableType::Text));
    pass_through(
        &mut b,
        "rank",
        shaped("m", VariableType::Number, map, VariableType::WholeNumber),
        shaped("n", VariableType::Number, map, VariableType::WholeNumber),
    );
    declare(&mut b, "aim", &[("x", VariableType::Number), ("spot", VariableType::Vector)], &[("y", VariableType::Number), ("back", VariableType::Vector)]);
    let aim = function_node(&mut b, "functionStart", "aim");
    let twice = b.node("multiply", json!({ "b": 2.0 }));
    b.link(aim, "x", twice, "a");
    let give = function_node(&mut b, "functionReturn", "aim");
    b.link(aim, "then", give, "run");
    b.link(twice, "result", give, "y");
    b.link(aim, "spot", give, "back");
    let (mut scene, id, mut host) = run(&b.bytes(), &[]);
    let values = vec![
        ("x".to_owned(), crate::TreeValue::Number(4.0)),
        ("spot".to_owned(), crate::TreeValue::Vector([1.0, 2.0, 3.0])),
        ("t".to_owned(), crate::TreeValue::Text("hi".into())),
        ("items".to_owned(), crate::TreeValue::List(Arc::from([crate::EventArg::Number(1.5), crate::EventArg::Number(-2.0)]))),
        ("scores".to_owned(), crate::TreeValue::Map(Arc::from([("ann".to_owned(), crate::EventArg::Text("A".to_owned()))]))),
    ];
    host.set_behaviour(crate::BehaviourView { objects: [(id, values)].into_iter().collect() });
    let input = Arc::new(Input::default());
    for message in ["call:dig", "call:rank", "dig", "call:say", "call:aim", "call:count", "call:grade"] {
        host.send(&mut scene, id, message, 0.0, 0.0, &input);
    }
    assert!(host.take_faults().is_empty());
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["digging", "saying", "running count", "running grade"], "a function taking a map by whole numbers answers no call");
    let set: Vec<crate::BehaviourRequest> =
        host.take_requests().into_iter().filter_map(|r| if let crate::Request::Behaviour { request, .. } = r { Some(request) } else { None }).collect();
    assert_eq!(
        set,
        [
            crate::BehaviourRequest::Set { name: "echo".to_owned(), value: crate::TreeValue::Text("hi!".into()) },
            crate::BehaviourRequest::Set { name: "y".to_owned(), value: crate::TreeValue::Number(8.0) },
            crate::BehaviourRequest::Set { name: "back".to_owned(), value: crate::TreeValue::Vector([1.0, 2.0, 3.0]) },
            crate::BehaviourRequest::Set {
                name: "kept".to_owned(),
                value: crate::TreeValue::List(Arc::from([crate::EventArg::Number(1.5), crate::EventArg::Number(-2.0)]))
            },
            crate::BehaviourRequest::Set {
                name: "graded".to_owned(),
                value: crate::TreeValue::Map(Arc::from([("ann".to_owned(), crate::EventArg::Text("A".to_owned()))]))
            },
        ],
        "say read the tree's text, aim its x and spot, count its list and grade its map, and what they gave back goes to the tree"
    );
}

#[test]
fn a_script_subscribes_to_a_components_event_hears_it_with_its_source_and_values_and_can_stop() {
    use bayleaf_scene::components::Scripts;
    let died = vec![bayleaf_graph::Param::new("amount".to_owned(), VariableType::Number)];
    let pins = bayleaf_graph::param_pins(&died);
    // The publisher declares Died and logs when it happens on it.
    let mut publisher = Builder::new();
    publisher.0.add_event("Died").unwrap();
    publisher.0.set_event(&CATALOG, "Died", None, Some(died.clone()), &super::EVENT_KINDS).unwrap();
    let on = publisher.node("eventStart", json!({ "event": "Died", "params": pins }));
    let said = publisher.node("log", json!({ "message": "died" }));
    publisher.link(on, "then", said, "run");
    publisher.link(on, "amount", said, "value");

    // The subscriber finds the Publisher component, subscribes to Died, and triggers it there; a
    // message later it cancels and triggers it again.
    let mut subscriber = Builder::new();
    let component = |b: &mut Builder| {
        let found = b.node("findNamed", json!({ "name": "Boss" }));
        let get = b.node("getComponent", json!({ "component": "Publisher", "fields": [] }));
        b.link(found, "object", get, "target");
        get
    };
    let start = subscriber.node("start", json!({}));
    let get = component(&mut subscriber);
    let subscribe = subscriber.node("subscribeEvent", json!({ "script": "Publisher", "event": "Died", "params": pins }));
    subscriber.link(start, "then", subscribe, "run");
    subscriber.link(get, "component", subscribe, "component");
    let trigger = subscriber.node("triggerComponentEvent", json!({ "script": "Publisher", "event": "Died", "params": pins }));
    subscriber.0.set_value(&CATALOG, trigger, "amount", json!(3.0)).unwrap();
    subscriber.link(subscribe, "then", trigger, "run");
    subscriber.link(get, "component", trigger, "component");
    let heard = subscriber.node("componentEventStart", json!({ "script": "Publisher", "event": "Died", "params": pins }));
    let source = subscriber.node("componentObject", json!({}));
    subscriber.link(heard, "source", source, "component");
    let name = subscriber.node("nameOf", json!({}));
    subscriber.link(source, "object", name, "target");
    let log = subscriber.node("log", json!({ "message": "heard" }));
    subscriber.link(heard, "then", log, "run");
    subscriber.link(name, "result", log, "text");
    subscriber.link(heard, "amount", log, "value");
    let stop = subscriber.node("message", json!({ "message": "stop" }));
    let get_again = component(&mut subscriber);
    let unsubscribe = subscriber.node("unsubscribeEvent", json!({ "script": "Publisher", "event": "Died", "params": pins }));
    subscriber.link(stop, "then", unsubscribe, "run");
    subscriber.link(get_again, "component", unsubscribe, "component");
    let again = subscriber.node("triggerComponentEvent", json!({ "script": "Publisher", "event": "Died", "params": pins }));
    subscriber.0.set_value(&CATALOG, again, "amount", json!(4.0)).unwrap();
    subscriber.link(unsubscribe, "then", again, "run");
    subscriber.link(get_again, "component", again, "component");

    let mut scene = Scene::new();
    let input = Arc::new(Input::default());
    let boss = scene.create_object(None, "Boss").unwrap();
    let watcher = scene.create_object(None, "Watcher").unwrap();
    let script = |module: &str| ScriptRef { module: module.to_owned(), properties: BTreeMap::new() };
    scene.set(boss, Scripts(vec![script("publisher.bscript")])).unwrap();
    scene.set(watcher, Scripts(vec![script("watcher.bscript")])).unwrap();
    let mut host = ScriptHost::new();
    host.load_bytes(boss, 0, Path::new("publisher.bscript"), None, &publisher.bytes(), &script("publisher.bscript"), &mut scene, 0.0, &input).unwrap();
    host.load_bytes(watcher, 0, Path::new("watcher.bscript"), None, &subscriber.bytes(), &script("watcher.bscript"), &mut scene, 0.0, &input).unwrap();
    host.update(&mut scene, 0.1, 0.0, &input);
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["died 3", "heard Boss 3"], "the event runs on the component, then the subscriber hears it with where it happened");
    host.send(&mut scene, watcher, "stop", 0.0, 0.0, &input);
    host.update(&mut scene, 0.1, 0.1, &input);
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["died 4"], "after cancelling, the subscriber no longer hears it");
}

#[test]
fn lists_keep_their_order_and_maps_their_keys_for_the_whole_of_play() {
    let mut b = Builder::new();
    shaped_variable(&mut b, "Scores", VariableType::Number, Shape::List, Some(json!([3.0])));
    shaped_variable(&mut b, "Words", VariableType::Text, Shape::Map, None);
    let list = |extra: serde_json::Value| {
        let mut values = json!({ "name": "Scores", "item": ["number"] });
        values.as_object_mut().unwrap().extend(extra.as_object().cloned().unwrap_or_default());
        values
    };
    let map = |extra: serde_json::Value| {
        let mut values = json!({ "name": "Words", "item": ["text"] });
        values.as_object_mut().unwrap().extend(extra.as_object().cloned().unwrap_or_default());
        values
    };
    let start = b.node("start", json!({}));
    // [3] (as it starts) → [3, 1] → [5, 3, 1] → [5, 3, 7] → [5, 7]; inserting past the end does nothing.
    let steps = [
        b.node("listAdd", list(json!({ "value": 1.0 }))),
        b.node("listInsert", list(json!({ "index": 0, "value": 5.0 }))),
        b.node("listInsert", list(json!({ "index": 9, "value": 8.0 }))),
        b.node("listSet", list(json!({ "index": 2, "value": 7.0 }))),
        b.node("listRemove", list(json!({ "index": 1 }))),
        b.node("mapSet", map(json!({ "key": "b", "value": "two" }))),
        b.node("mapSet", map(json!({ "key": "c", "value": "three" }))),
        b.node("mapSet", map(json!({ "key": "a", "value": "one" }))),
        b.node("mapRemove", map(json!({ "key": "c" }))),
    ];
    let mut previous = (start, "then");
    for step in steps {
        b.link(previous.0, previous.1, step, "run");
        previous = (step, "then");
    }
    // Every item in order, then every key in key order with its value.
    let each = b.node("listForEach", list(json!({})));
    b.link(previous.0, previous.1, each, "run");
    let item = b.node("log", json!({ "message": "item" }));
    b.link(each, "each", item, "run");
    b.link(each, "value", item, "value");
    let entries = b.node("mapForEach", map(json!({})));
    b.link(each, "then", entries, "run");
    let key = b.node("log", json!({ "message": "" }));
    b.link(entries, "each", key, "run");
    b.link(entries, "key", key, "text");
    let word = b.node("log", json!({ "message": "" }));
    b.link(key, "then", word, "run");
    b.link(entries, "value", word, "text");
    // What the list and map hold now, and what they do not.
    let mut previous = (entries, "then");
    let reads = [
        ("listLength", list(json!({})), "length", "length"),
        ("listFind", list(json!({ "value": 7.0 })), "index", "seven at"),
        ("listFind", list(json!({ "value": 3.0 })), "index", "three at"),
        ("mapCount", map(json!({})), "count", "count"),
    ];
    for (kind, settings, pin, message) in reads {
        let read = b.node(kind, settings);
        let said = b.node("log", json!({ "message": message }));
        b.link(previous.0, previous.1, said, "run");
        b.link(read, pin, said, "value");
        previous = (said, "then");
    }
    let past = b.node("listItem", list(json!({ "index": 2 })));
    let missing = b.node("mapGet", map(json!({ "key": "c" })));
    let neither = b.node("or", json!({}));
    b.link(past, "found", neither, "a");
    b.link(missing, "found", neither, "b");
    let gate = b.node("branch", json!({}));
    b.link(previous.0, previous.1, gate, "run");
    b.link(neither, "result", gate, "condition");
    let none = b.node("log", json!({ "message": "none past the end" }));
    b.link(gate, "false", none, "run");
    let first = b.node("listItem", list(json!({ "index": 1 })));
    let one = b.node("mapGet", map(json!({ "key": "a" })));
    let found = b.node("log", json!({ "message": "second" }));
    b.link(none, "then", found, "run");
    b.link(first, "value", found, "value");
    b.link(one, "value", found, "text");
    // Each step adds to the list, which lasts from step to step.
    let update = b.node("update", json!({}));
    let grow = b.node("listAdd", list(json!({ "value": 2.0 })));
    b.link(update, "then", grow, "run");
    let length = b.node("listLength", list(json!({})));
    let grown = b.node("log", json!({ "message": "now" }));
    b.link(grow, "then", grown, "run");
    b.link(length, "length", grown, "value");

    let (mut scene, _, mut host) = run(&b.bytes(), &[]);
    for _ in 0..2 {
        host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    }
    assert!(host.take_faults().is_empty());
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(
        logs,
        ["item 5", "item 7", "a", "one", "b", "two", "length 2", "seven at 1", "three at -1", "count 2", "none past the end", "second one 7", "now 3", "now 4"],
        "lists keep their order, maps their keys, and both last from step to step"
    );
}

#[test]
fn a_list_node_with_nothing_linked_and_a_get_list_naming_a_map_or_nothing_are_problems_on_those_nodes() {
    let mut b = Builder::new();
    shaped_variable(&mut b, "Words", VariableType::Text, Shape::Map, None);
    let start = b.node("start", json!({}));
    let clear = b.node("listClear", json!({ "item": ["text"] }));
    b.link(start, "then", clear, "run");
    let problem = compile(&b.0).unwrap_err();
    assert!(problem.iter().any(|p| p.node == Some(clear) && p.message.contains("link a list")), "a list node works only on a list linked in: {problem:?}");
    let words = b.node("getList", json!({ "name": "Words", "item": ["text"] }));
    b.link(words, "list", clear, "list");
    let problem = compile(&b.0).unwrap_err();
    assert!(problem.iter().any(|p| p.node == Some(words)), "the Get List that names a map as a list is the one in trouble: {problem:?}");
    b.0.remove_variable("Words").unwrap();
    assert!(compile(&b.0).unwrap_err().iter().any(|p| p.node == Some(words)), "and so is one naming a list or map the script lost");
}

/// Declares a variable of `ty` in `shape`, starting with `start` (else empty).
fn shaped_variable(b: &mut Builder, name: &str, ty: VariableType, shape: Shape, start: Option<serde_json::Value>) {
    b.0.add_variable(name, ty, None).unwrap();
    b.0.retype_variable(name, ty, shape, VariableType::Text).unwrap();
    if let Some(start) = start {
        b.0.set_variable(name, None, Some(start), &[]).unwrap();
    }
}

/// Declares a property of `ty` in `shape`, with `default` (else empty).
fn shaped_property(b: &mut Builder, name: &str, ty: VariableType, shape: Shape, default: Option<serde_json::Value>) {
    b.0.add_property(name, ty, None).unwrap();
    b.0.retype_property(name, ty, shape, VariableType::Text).unwrap();
    if let Some(default) = default {
        b.0.set_property(name, None, Some(default), &[]).unwrap();
    }
}

#[test]
fn a_list_property_starts_with_what_the_object_sets_objects_found_by_name() {
    let mut b = Builder::new();
    shaped_property(&mut b, "Targets", VariableType::Object, Shape::List, None);
    let start = b.node("start", json!({}));
    let each = b.node("listForEach", json!({ "name": "Targets", "item": ["object"] }));
    b.link(start, "then", each, "run");
    let named = b.node("nameOf", json!({}));
    b.link(each, "value", named, "target");
    let said = b.node("log", json!({ "message": "target" }));
    b.link(each, "each", said, "run");
    b.link(named, "result", said, "text");

    // The script says the property is a list of objects, so the Inspector can edit it as one.
    let declared = ScriptHost::new().describe_all("targets.bscript", &b.bytes()).unwrap().properties;
    assert_eq!((declared[0].ty, declared[0].shape), (PropertyType::Object, bayleaf_scene::components::PropertyShape::List));

    let mut scene = Scene::new();
    let id = scene.create_object(None, "Scripted").unwrap();
    scene.create_object(None, "Door").unwrap();
    let names = PropertyValue::List { list: vec![PropertyValue::Text("Door".into()), PropertyValue::Text("Nobody".into())] };
    let script = ScriptRef { module: "test.bscript".into(), properties: BTreeMap::from([("Targets".to_owned(), names)]) };
    let mut host = ScriptHost::new();
    host.load_bytes(id, 0, Path::new("test.bscript"), None, &b.bytes(), &script, &mut scene, 0.0, &Arc::new(Input::default())).unwrap();
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    assert!(host.take_faults().is_empty());
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["target Door", "target "], "the object's own items, in order; a name no object has is none (no name)");
}

#[test]
fn a_list_goes_through_pins_into_functions_as_itself_and_into_events_as_a_copy() {
    let mut b = Builder::new();
    shaped_variable(&mut b, "Scores", VariableType::Number, Shape::List, Some(json!([1.0, 2.0])));
    let scores = json!({ "name": "Scores", "item": ["number"] });
    let list_of_numbers = bayleaf_graph::Param { name: "scores".to_owned(), ty: VariableType::Number, shape: Shape::List, key: VariableType::Text };
    // A function that adds 10 to the list it is given.
    b.0.add_function("addTen").unwrap();
    b.0.set_function(&CATALOG, "addTen", None, Some(vec![list_of_numbers.clone()]), Some(Vec::new()), &FUNCTION_KINDS).unwrap();
    let begin = function_node(&mut b, "functionStart", "addTen");
    let add = b.node("listAdd", json!({ "item": ["number"], "value": 10.0 }));
    b.link(begin, "then", add, "run");
    b.link(begin, "scores", add, "list");
    // On start: the function gets Scores itself, so Scores grows.
    let start = b.node("start", json!({}));
    let call = function_node(&mut b, "callFunction", "addTen");
    b.link(start, "then", call, "run");
    let whole = b.node("getList", scores.clone());
    b.link(whole, "list", call, "scores");
    let length = b.node("listLength", scores.clone());
    let after = b.node("log", json!({ "message": "length" }));
    b.link(call, "then", after, "run");
    b.link(length, "length", after, "value");
    // An event brings Scores to this object as a copy.
    b.0.add_event("Report").unwrap();
    b.0.set_event(&CATALOG, "Report", None, Some(vec![list_of_numbers]), &super::EVENT_KINDS).unwrap();
    let pins = bayleaf_graph::param_pins(&b.0.event("Report").unwrap().params);
    let report = b.node("triggerEvent", json!({ "event": "Report", "params": pins }));
    b.link(after, "then", report, "run");
    b.link(whole, "list", report, "scores");
    let me = b.node("thisObject", json!({}));
    b.link(me, "object", report, "target");
    let heard = b.node("eventStart", json!({ "event": "Report", "params": pins }));
    let each = b.node("listForEach", json!({ "item": ["number"] }));
    b.link(heard, "then", each, "run");
    b.link(heard, "scores", each, "list");
    let got = b.node("log", json!({ "message": "got" }));
    b.link(each, "each", got, "run");
    b.link(each, "value", got, "value");
    // Changing the copy leaves Scores as it was.
    let change = b.node("listClear", json!({ "item": ["number"] }));
    b.link(each, "then", change, "run");
    b.link(heard, "scores", change, "list");
    let original = b.node("log", json!({ "message": "still" }));
    b.link(change, "then", original, "run");
    b.link(length, "length", original, "value");

    let (mut scene, _, mut host) = run(&b.bytes(), &[]);
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    host.update(&mut scene, 0.1, 0.1, &Arc::new(Input::default()));
    assert!(host.take_faults().is_empty());
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["length 3", "got 1", "got 2", "got 10", "still 3"], "the function changes Scores; the event's copy is its own");
}

#[test]
fn a_list_pin_takes_only_a_list_of_its_type_and_a_list_node_takes_the_type_linked_into_it() {
    let mut b = Builder::new();
    shaped_variable(&mut b, "Words", VariableType::Text, Shape::List, None);
    let words = b.node("getList", json!({ "name": "Words", "item": ["text"] }));
    let count = b.node("listLength", json!({}));
    assert!(
        super::adopted_item(&b.0, &Link { from: PinRef::new(words, "list"), to: PinRef::new(count, "list") })
            == Some((count, VariableType::Text, VariableType::Text))
    );
    // A list of text does not go into a list of numbers as it is.
    let refused = b.0.connect(&CATALOG, Link { from: PinRef::new(words, "list"), to: PinRef::new(count, "list") });
    assert!(refused.is_err(), "a fresh list node holds numbers until it takes another type");
    b.set_value_for_tests(count, "item", json!(["text"]));
    b.link(words, "list", count, "list");
    // Nor into a number input.
    let log = b.node("log", json!({}));
    assert!(b.0.connect(&CATALOG, Link { from: PinRef::new(words, "list"), to: PinRef::new(log, "value") }).is_err());
}

#[test]
fn a_maps_keys_have_a_type_of_their_own_and_go_in_that_types_order() {
    let mut b = Builder::new();
    // Whole-number keys, starting as the object sets them in the scene.
    b.0.add_property("Waves", VariableType::Text, None).unwrap();
    b.0.retype_property("Waves", VariableType::Text, Shape::Map, VariableType::WholeNumber).unwrap();
    // Object keys, set while playing.
    b.0.add_variable("Scores", VariableType::Number, None).unwrap();
    b.0.retype_variable("Scores", VariableType::Number, Shape::Map, VariableType::Object).unwrap();
    let waves = json!({ "name": "Waves", "item": ["text", "whole"] });
    let scores = json!({ "name": "Scores", "item": ["number", "object"] });
    let start = b.node("start", json!({}));
    let more = b.node("mapSet", waves.clone());
    b.set_value_for_tests(more, "key", json!(5));
    b.set_value_for_tests(more, "value", json!("five"));
    b.link(start, "then", more, "run");
    // 1, 2, 5, 10: numbers by size, not as text would sort them.
    let each = b.node("mapForEach", waves.clone());
    b.link(more, "then", each, "run");
    let said = b.node("log", json!({ "message": "wave" }));
    b.link(each, "each", said, "run");
    b.link(each, "key", said, "value");
    b.link(each, "value", said, "text");
    // An object as a key: this one.
    let me = b.node("thisObject", json!({}));
    let score = b.node("mapSet", scores.clone());
    b.set_value_for_tests(score, "value", json!(7.0));
    b.link(me, "object", score, "key");
    b.link(each, "then", score, "run");
    let mine = b.node("mapGet", scores);
    b.link(me, "object", mine, "key");
    let got = b.node("log", json!({ "message": "mine" }));
    b.link(score, "then", got, "run");
    b.link(mine, "value", got, "value");
    let ten = b.node("mapGet", waves);
    b.set_value_for_tests(ten, "key", json!(10));
    let said_ten = b.node("log", json!({ "message": "ten is" }));
    b.link(got, "then", said_ten, "run");
    b.link(ten, "value", said_ten, "text");

    let mut scene = Scene::new();
    let id = scene.create_object(None, "Scripted").unwrap();
    let text = |t: &str| PropertyValue::Text(t.to_owned());
    let set = PropertyValue::Map { map: [("10".to_owned(), text("ten")), ("2".to_owned(), text("two")), ("1".to_owned(), text("one"))].into() };
    let script = ScriptRef { module: "test.bscript".into(), properties: BTreeMap::from([("Waves".to_owned(), set)]) };
    let mut host = ScriptHost::new();
    host.load_bytes(id, 0, Path::new("test.bscript"), None, &b.bytes(), &script, &mut scene, 0.0, &Arc::new(Input::default())).unwrap();
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    assert!(host.take_faults().is_empty());
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["wave one 1", "wave two 2", "wave five 5", "wave ten 10", "mine 7", "ten is ten"]);
}

#[test]
fn objects_running_one_graph_each_keep_their_own_variables_and_text() {
    let mut b = Builder::new();
    // Each step: count += 1, and the label becomes "<this object's name>"; log both.
    let update = b.node("update", json!({}));
    let count = b.node("variable", json!({ "name": "count" }));
    let more = b.node("add", json!({ "b": 1.0 }));
    b.link(count, "value", more, "a");
    let set = b.node("setVariable", json!({ "name": "count" }));
    b.link(update, "then", set, "run");
    b.link(more, "result", set, "value");
    let me = b.node("thisObject", json!({}));
    let name = b.node("nameOf", json!({}));
    b.link(me, "object", name, "target");
    let label = b.node("setTextVariable", json!({ "name": "label" }));
    b.link(set, "then", label, "run");
    b.link(name, "result", label, "value");
    let said = b.node("log", json!({ "message": "" }));
    b.link(label, "then", said, "run");
    let read = b.node("textVariable", json!({ "name": "label" }));
    b.link(read, "value", said, "text");
    let now = b.node("variable", json!({ "name": "count" }));
    b.link(now, "value", said, "value");
    let bytes = b.bytes();
    assert!(wat_exports(&bytes).contains(&"bayleaf_update_all".to_owned()), "a graph runs every object of its file in one instance");

    let mut scene = Scene::new();
    let first = scene.create_object(None, "First").unwrap();
    let second = scene.create_object(None, "Second").unwrap();
    let mut host = ScriptHost::new();
    let input = Arc::new(Input::default());
    let script = ScriptRef { module: "count.bscript".into(), properties: BTreeMap::new() };
    for id in [first, second] {
        host.load_bytes(id, 0, Path::new("count.bscript"), None, &bytes, &script, &mut scene, 0.0, &input).unwrap();
    }
    host.update(&mut scene, 0.1, 0.0, &input);
    host.update(&mut scene, 0.1, 0.1, &input);
    assert!(host.take_faults().is_empty());
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["First 1", "Second 1", "First 2", "Second 2"], "each object counts on its own and keeps its own text");
}

#[test]
fn objects_running_one_graph_see_another_object_where_they_last_moved_it() {
    let mut b = Builder::new();
    // Each step: Target's x += 1, then log Target's x, read again.
    let update = b.node("update", json!({}));
    let before = b.node("positionOf", json!({ "object": "Target" }));
    let parts = b.node("split", json!({}));
    b.link(before, "position", parts, "vector");
    let more = b.node("add", json!({ "b": 1.0 }));
    b.link(parts, "x", more, "a");
    let moved = b.node("vector", json!({}));
    b.link(more, "result", moved, "x");
    let set = b.node("setPositionOf", json!({ "object": "Target" }));
    b.link(update, "then", set, "run");
    b.link(moved, "vector", set, "position");
    let after = b.node("positionOf", json!({ "object": "Target" }));
    let now = b.node("split", json!({}));
    b.link(after, "position", now, "vector");
    let said = b.node("log", json!({ "message": "" }));
    b.link(set, "then", said, "run");
    b.link(now, "x", said, "value");
    let bytes = b.bytes();
    assert!(wat_exports(&bytes).contains(&"bayleaf_update_all".to_owned()), "a graph runs every object of its file in one instance");

    let mut scene = Scene::new();
    scene.create_object(None, "Target").unwrap();
    let movers = [scene.create_object(None, "First").unwrap(), scene.create_object(None, "Second").unwrap()];
    let mut host = ScriptHost::new();
    let input = Arc::new(Input::default());
    let script = ScriptRef { module: "push.bscript".into(), properties: BTreeMap::new() };
    for id in movers {
        host.load_bytes(id, 0, Path::new("push.bscript"), None, &bytes, &script, &mut scene, 0.0, &input).unwrap();
    }
    let read = |host: &mut ScriptHost| -> Vec<f64> { host.take_logs().into_iter().map(|l| l.text.parse().unwrap()).collect() };
    host.update(&mut scene, 0.1, 0.0, &input);
    let first_step = read(&mut host);
    host.update(&mut scene, 0.1, 0.1, &input);
    let second_step = read(&mut host);
    assert!(host.take_faults().is_empty());
    // Within a step, each object sees the move it just made; the next step starts where the last left it.
    assert!(first_step.iter().all(|x| *x > 0.0), "a move shows at once: {first_step:?}");
    assert!(
        second_step.iter().zip(&first_step).all(|(later, earlier)| later > earlier),
        "each step goes on from the last: {first_step:?} then {second_step:?}"
    );
}

#[test]
fn objects_running_one_graph_lose_the_object_they_keep_when_it_goes() {
    let mut b = Builder::new();
    // At start, keep the object named Target; each step, log 1 while it is still there, else 0.
    let start = b.node("start", json!({}));
    let found = b.node("findNamed", json!({ "name": "Target" }));
    let keep = b.node("setObjectVariable", json!({ "name": "target" }));
    b.link(start, "then", keep, "run");
    b.link(found, "object", keep, "value");
    let update = b.node("update", json!({}));
    let kept = b.node("objectVariable", json!({ "name": "target" }));
    let there = b.node("choose", json!({ "a": 1.0, "b": 0.0 }));
    b.link(kept, "found", there, "condition");
    let said = b.node("log", json!({ "message": "" }));
    b.link(update, "then", said, "run");
    b.link(there, "result", said, "value");
    let bytes = b.bytes();

    let mut scene = Scene::new();
    let watchers = [scene.create_object(None, "First").unwrap(), scene.create_object(None, "Second").unwrap()];
    let target = scene.create_object(None, "Target").unwrap();
    scene.create_object(None, "Bystander").unwrap();
    let mut host = ScriptHost::new();
    let input = Arc::new(Input::default());
    let script = ScriptRef { module: "watch.bscript".into(), properties: BTreeMap::new() };
    for id in watchers {
        host.load_bytes(id, 0, Path::new("watch.bscript"), None, &bytes, &script, &mut scene, 0.0, &input).unwrap();
    }
    let step = |host: &mut ScriptHost, scene: &mut Scene| -> Vec<String> {
        host.update(scene, 0.1, 0.0, &input);
        host.take_logs().into_iter().map(|l| l.text).collect()
    };
    assert_eq!(step(&mut host, &mut scene), ["1", "1"]);
    assert_eq!(step(&mut host, &mut scene), ["1", "1"], "kept from step to step");
    // The object after it takes its place in the hierarchy; what each watcher keeps is still gone.
    scene.delete_object(target).unwrap();
    assert_eq!(step(&mut host, &mut scene), ["0", "0"]);
    assert!(host.take_faults().is_empty());
}

/// The names a module exports.
fn wat_exports(bytes: &[u8]) -> Vec<String> {
    let module = wasmi::Module::new(&wasmi::Engine::default(), bytes).unwrap();
    module.exports().map(|e| e.name().to_owned()).collect()
}

#[test]
fn data_file_nodes_read_the_fields_of_the_file_named_or_linked() {
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let fields = json!(["hp:number", "waves:list:whole", "name:text", "tough:bool"]);
    let data = b.node("dataFile", json!({ "file": "data/goblin.bdata", "fields": fields }));
    assert!(CATALOG.def_of(b.0.node(data).unwrap()).unwrap().outputs.iter().all(|p| p.name != "waves"), "a list field has no pin");
    let hp = b.node("log", json!({ "message": "hp" }));
    b.link(start, "then", hp, "run");
    b.link(data, "hp", hp, "value");
    let named = b.node("log", json!({ "message": "" }));
    b.link(hp, "then", named, "run");
    b.link(data, "name", named, "text");
    // The file's path from a linked text: the same file again.
    let path = b.node("text", json!({ "value": "data/goblin.bdata" }));
    let linked = b.node("dataFile", json!({ "fields": fields }));
    b.link(path, "result", linked, "file");
    let again = b.node("log", json!({ "message": "again" }));
    b.link(named, "then", again, "run");
    b.link(linked, "hp", again, "value");

    let mut scene = Scene::new();
    let id = scene.create_object(None, "Goblin").unwrap();
    let script = ScriptRef { module: "test.bscript".into(), properties: BTreeMap::new() };
    let mut host = ScriptHost::new();
    let mut goblin = crate::DataValues::new();
    goblin.insert("hp".to_owned(), (PropertyType::Number, PropertyShape::Single, PropertyValue::Number(40.0)));
    goblin.insert("name".to_owned(), (PropertyType::Text, PropertyShape::Single, PropertyValue::Text("Gob".to_owned())));
    host.set_data(std::collections::HashMap::from([("data/goblin.bdata".to_owned(), goblin)]));
    host.load_bytes(id, 0, Path::new("test.bscript"), None, &b.bytes(), &script, &mut scene, 0.0, &Arc::new(Input::default())).unwrap();
    assert!(host.take_faults().is_empty());
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["hp 40", "Gob", "again 40"]);
}

/// A variable or property of a file type holds a path of a file of its kind: nodes read it as text,
/// and the Inspector is told its kind, so it offers the project's files of that kind.
#[test]
fn file_variables_and_properties_hold_paths_of_their_kind_and_read_as_text() {
    let mut b = Builder::new();
    b.0.add_variable("enemy", VariableType::Prefab, Some(json!("enemies/goblin.bprefab"))).unwrap();
    b.0.add_property("hit", VariableType::Sound, Some(json!("sfx/hit.wav"))).unwrap();
    let start = b.node("start", json!({}));
    let enemy = b.node("variable", json!({ "name": "enemy", "item": ["prefab"] }));
    let say = b.node("log", json!({ "message": "spawns" }));
    b.link(start, "then", say, "run");
    b.link(enemy, "value", say, "text");
    // Spawn Prefab takes the variable's prefab before its own.
    let spawn = b.node("spawn", json!({ "prefab": "other.bprefab" }));
    b.link(say, "then", spawn, "run");
    b.link(enemy, "value", spawn, "file");
    let bytes = b.bytes();
    let declared = ScriptHost::new().describe("files.bscript", &bytes).unwrap();
    assert_eq!(declared.iter().map(|p| (p.name.as_str(), p.ty)).collect::<Vec<_>>(), [("hit", PropertyType::Sound)]);
    let (_, id, mut host) = run(&bytes, &[]);
    assert_eq!(host.take_logs()[0].text, "spawns enemies/goblin.bprefab");
    assert_eq!(host.take_requests(), [crate::Request::Spawn { by: id, prefab: "enemies/goblin.bprefab".into(), position: [0.0; 3] }]);

    // A path of another kind, and a map keyed by files, are refused.
    assert!(b.0.add_variable("other", VariableType::Prefab, Some(json!("goblin.png"))).is_err(), "not a prefab");
    assert!(b.0.retype_variable("enemy", VariableType::Number, Shape::Map, VariableType::Prefab).is_err(), "files are no map keys");
    // The graph's sound files are the scene's.
    assert_eq!(bayleaf_graph::SOUND_EXTENSIONS, bayleaf_scene::components::SOUND_EXTENSIONS);
}

/// An Enum Value node gives the whole number it keeps for the names chosen, which the compiler takes
/// as it is; one without an enum, or with a value no name gives, says what to choose.
#[test]
fn an_enum_value_gives_a_names_place_or_its_flags_bits() {
    let mut b = Builder::new();
    let start = b.node("start", json!({}));
    let hard = b.node("enumValue", json!({ "enum": "difficulty.benum", "value": 2 }));
    let say = b.node("log", json!({ "message": "level" }));
    b.link(start, "then", say, "run");
    b.link(hard, "value", say, "value");
    let (_, _, mut host) = run(&b.bytes(), &[]);
    assert_eq!(host.take_logs()[0].text, "level 2");

    for values in [json!({}), json!({ "enum": "difficulty.benum", "value": 1.5 }), json!({ "enum": "difficulty.benum", "value": -1 })] {
        let mut b = Builder::new();
        let start = b.node("start", json!({}));
        let bad = b.node("enumValue", values.clone());
        let say = b.node("log", json!({ "message": "level" }));
        b.link(start, "then", say, "run");
        b.link(bad, "value", say, "value");
        let problems = compile(&b.0).unwrap_err();
        assert_eq!(problems[0].node, Some(bad), "{values}");
    }
}

#[test]
fn set_sprite_image_asks_for_the_image_chosen_or_linked_and_a_path_that_is_no_image_stops_the_script() {
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let chosen = b.node("setSpriteImage", json!({ "image": "art/hero.png" }));
    b.link(update, "then", chosen, "run");
    let path = b.node("text", json!({ "value": "art\\walk.PNG" }));
    let linked = b.node("setSpriteImage", json!({}));
    b.link(chosen, "then", linked, "run");
    b.link(path, "result", linked, "file");
    let (mut scene, id, mut host) = run(&b.bytes(), &[]);
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    assert!(host.take_faults().is_empty());
    assert_eq!(
        host.take_requests(),
        [
            crate::Request::SpriteImage { by: id, object: id, image: "art/hero.png".to_owned() },
            crate::Request::SpriteImage { by: id, object: id, image: "art/walk.PNG".to_owned() },
        ]
    );

    // Chosen here, a file that is no image is a problem on the node; linked, it stops the script.
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let wrong = b.node("setSpriteImage", json!({ "image": "notes.txt" }));
    b.link(update, "then", wrong, "run");
    assert_eq!(compile(&b.0).unwrap_err()[0].node, Some(wrong));
    let mut b = Builder::new();
    let update = b.node("update", json!({}));
    let path = b.node("text", json!({ "value": "notes.txt" }));
    let linked = b.node("setSpriteImage", json!({}));
    b.link(update, "then", linked, "run");
    b.link(path, "result", linked, "file");
    let (mut scene, _, mut host) = run(&b.bytes(), &[]);
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    assert!(host.take_requests().is_empty());
    let faults = host.take_faults();
    assert!(faults.iter().any(|f| f.error.to_string().contains("notes.txt")), "{faults:?}");
}

#[test]
fn trace_points_tell_a_watching_host_what_the_watched_object_did_and_a_breakpoint_follows_any() {
    use crate::{DebugKind, DebugValue, DebugWatch};
    let b = spinner();
    let ids: Vec<u32> = b.0.nodes.iter().map(|n| n.id).collect();
    let (update, degrees, rotate) = (ids[0], ids[3], ids[4]);
    assert!(!super::to_wat(&b.0).unwrap().contains("debug_node"), "a game's module has no trace points");
    let bytes = super::compile_traced(&b.0).unwrap_or_else(|p| panic!("{p:?}"));
    let mut scene = Scene::new();
    let watched = scene.create_object(None, "Watched").unwrap();
    let other = scene.create_object(None, "Other").unwrap();
    let script = ScriptRef { module: "spin.bscript".into(), properties: BTreeMap::new() };
    let file = Path::new("spin.bscript");
    let input = Arc::new(Input::default());
    let mut host = ScriptHost::new();
    for id in [watched, other] {
        host.load_bytes(id, 0, file, None, &bytes, &script, &mut scene, 0.0, &input).unwrap();
    }
    assert!(host.traced(file));
    host.update(&mut scene, 0.1, 0.0, &input);
    assert!(host.take_debug().is_empty(), "nothing is told while the file is not watched");

    host.set_debug(vec![(file.to_path_buf(), DebugWatch { object: Some(watched), breakpoints: Vec::new() })]);
    host.update(&mut scene, 0.1, 0.0, &input);
    let events = host.take_debug();
    assert!(events.iter().all(|e| e.object == watched), "only the watched object is told: {events:?}");
    let ran: Vec<(u32, Option<u32>)> =
        events.iter().filter_map(|e| if let DebugKind::Ran { node, from } = e.kind { Some((node, from)) } else { None }).collect();
    assert_eq!(ran, [(update, None), (rotate, Some(update))]);
    let turned = events.iter().find_map(|e| match &e.kind {
        DebugKind::Value { node, pin, value: DebugValue::Part(1, y) } if *node == rotate && pin == "degrees" => Some(*y),
        _ => None,
    });
    assert!(turned.is_some_and(|y| (y - 9.0).abs() < 1e-3), "90°/s for a tenth of a second: {events:?}");
    assert!(events.iter().any(|e| matches!(&e.kind, DebugKind::Value { node, pin, .. } if *node == degrees && pin == "y")));
    // The script turns as it does without trace points.
    assert!((transform(&scene, watched).rotation[1] - transform(&scene, other).rotation[1]).abs() < 1e-4);

    // A breakpoint stops on any object: the other one is followed from there on.
    host.set_debug(vec![(file.to_path_buf(), DebugWatch { object: Some(watched), breakpoints: vec![rotate] })]);
    host.update(&mut scene, 0.1, 0.0, &input);
    let events = host.take_debug();
    for object in [watched, other] {
        assert!(events.iter().any(|e| e.object == object && e.kind == DebugKind::Hit(rotate)), "{events:?}");
    }
    let others: Vec<&DebugKind> = events.iter().filter(|e| e.object == other).map(|e| &e.kind).collect();
    assert_eq!(others.first(), Some(&&DebugKind::Hit(rotate)));
    assert!(others.iter().any(|k| matches!(k, DebugKind::Ran { node, .. } if *node == rotate)));
    assert!(!others.iter().any(|k| matches!(k, DebugKind::Ran { node, .. } if *node == update)), "nothing before the breakpoint");

    host.set_debug(Vec::new());
    host.update(&mut scene, 0.1, 0.0, &input);
    assert!(host.take_debug().is_empty());
}

/// Get Component, Try Get Component and Set Component with nothing linked into Object work on the
/// script's own object; linked to an object variable that holds none, they find nothing (a mistake
/// stays visible, not this object instead).
#[test]
fn component_nodes_with_no_object_linked_work_on_this_object_and_a_linked_none_stays_none() {
    let mut b = Builder::new();
    b.0.add_variable("nobody", VariableType::Object, None).unwrap();
    let start = b.node("start", json!({}));
    let light = b.node("getComponent", json!({ "component": "Point Light" }));
    let read = b.node("log", json!({ "message": "own" }));
    b.link(start, "then", read, "run");
    b.link(light, "intensity", read, "value");
    let mine = b.node("tryGetComponent", json!({ "component": "Point Light" }));
    let found = b.node("choose", json!({ "a": 1.0, "b": 0.0 }));
    b.link(mine, "found", found, "condition");
    let said = b.node("log", json!({ "message": "found" }));
    b.link(read, "then", said, "run");
    b.link(found, "result", said, "value");
    let nobody = b.node("variable", json!({ "name": "nobody", "item": ["object"] }));
    let none = b.node("tryGetComponent", json!({ "component": "Point Light" }));
    b.link(nobody, "value", none, "target");
    let none_found = b.node("choose", json!({ "a": 1.0, "b": 0.0 }));
    b.link(none, "found", none_found, "condition");
    let said_none = b.node("log", json!({ "message": "none" }));
    b.link(said, "then", said_none, "run");
    b.link(none_found, "result", said_none, "value");
    let set = b.node("setComponent", json!({ "component": "pointLight", "intensity": 5.0 }));
    b.link(said_none, "then", set, "run");
    b.link(light, "intensity", set, "intensity");
    let bytes = b.bytes();

    let mut scene = Scene::new();
    let id = scene.create_object(None, "Lamp").unwrap();
    scene.add_component(id, "pointLight").unwrap();
    scene.set_component(id, "pointLight", json!({ "color": [1, 1, 1], "intensity": 3, "range": 10, "shadows": false })).unwrap();
    let script = ScriptRef { module: "own.bscript".into(), properties: BTreeMap::new() };
    let mut host = ScriptHost::new();
    host.load_bytes(id, 0, Path::new("own.bscript"), None, &bytes, &script, &mut scene, 0.0, &Arc::new(Input::default())).unwrap();
    assert!(host.take_faults().is_empty());
    let lines: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(lines, ["own 3", "found 1", "none 0"]);
    let requests = host.take_requests();
    let set_own = requests
        .iter()
        .any(|r| matches!(r, crate::Request::SetField { object, component, field, .. } if *object == id && *component == "pointLight" && field == "intensity"));
    assert!(set_own, "Set Component sets this object's light: {requests:?}");
}

/// A file from before version 15: a Set Map Value and a Map Value that name the map with nothing
/// linked in open with a Get Map of it linked into each, to their left, and work as they did.
#[test]
fn list_and_map_nodes_that_named_one_get_a_get_node_linked_in_when_an_older_file_opens() {
    let old = json!({
        "format": "bayleaf.graph",
        "version": 14,
        "domain": "script",
        "nodes": [
            { "id": 1, "kind": "start", "position": [0, 0] },
            { "id": 2, "kind": "mapSet", "position": [300, 0], "values": { "name": "Scores", "item": ["number", "text"], "key": "a", "value": 3.0 } },
            { "id": 3, "kind": "mapGet", "position": [300, 200], "values": { "name": "Scores", "item": ["number", "text"], "key": "a" } },
            { "id": 4, "kind": "log", "position": [600, 0], "values": { "message": "got" } }
        ],
        "links": [
            { "from": { "node": 1, "pin": "then" }, "to": { "node": 2, "pin": "run" } },
            { "from": { "node": 2, "pin": "then" }, "to": { "node": 4, "pin": "run" } },
            { "from": { "node": 3, "pin": "value" }, "to": { "node": 4, "pin": "value" } }
        ],
        "variables": [{ "name": "Scores", "type": "number", "shape": "map", "start": {} }]
    });
    let graph = Graph::from_json(&old.to_string(), &CATALOG).unwrap();
    assert_eq!(graph.version, bayleaf_graph::VERSION);
    for (id, at) in [(2, [300.0, 0.0]), (3, [300.0, 200.0])] {
        let node = graph.node(id).unwrap();
        assert!(!node.values.contains_key("name"), "the setting is gone: {node:?}");
        let link = graph.link_into(id, "map").unwrap_or_else(|| panic!("a Get Map feeds node {id}"));
        let get = graph.node(link.from.node).unwrap();
        assert_eq!(get.kind, "getMap");
        assert_eq!(get.values.get("name"), Some(&json!("Scores")));
        assert!(get.position[0] < at[0] && (get.position[1] - at[1]).abs() < f32::EPSILON, "left of it: {:?}", get.position);
    }
    let bytes = compile(&graph).unwrap();
    let (mut scene, _, mut host) = run(&bytes, &[]);
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    assert!(host.take_faults().is_empty());
    assert_eq!(host.take_logs().into_iter().map(|l| l.text).collect::<Vec<_>>(), ["got 3"]);
}

#[test]
fn a_visual_script_draws_on_its_drawing_events_and_while_selected() {
    use crate::drawing::Shape;
    let mut b = Builder::new();
    let draw = b.node("draw", json!({}));
    let line = b.node("drawLine", json!({ "to": [0.0, 2.0, 0.0], "color": [1.0, 0.0, 0.0] }));
    b.link(draw, "then", line, "run");
    let position = b.node("position", json!({}));
    b.link(position, "position", line, "from");
    let move_by = b.node("moveBy", json!({ "offset": [5.0, 0.0, 0.0] }));
    b.link(line, "then", move_by, "run");
    let selected = b.node("drawSelected", json!({}));
    let label = b.node("drawText", json!({ "text": "Picked" }));
    b.link(selected, "then", label, "run");
    let (scene, id, mut host) = run(&b.bytes(), &[]);
    host.set_drawing(true);
    let input = Arc::new(Input::default());
    let drawn = host.draw(&scene, &[], 0.0, &input);
    assert_eq!(drawn.len(), 1, "{drawn:?}");
    assert!(matches!(drawn[0].shape, Shape::Line { to, .. } if to == [0.0, 2.0, 0.0]));
    assert_eq!(drawn[0].color, [1.0, 0.0, 0.0, 1.0]);
    let drawn = host.draw(&scene, &[id], 0.0, &input);
    assert!(matches!(&drawn[..], [_, d] if d.shape == Shape::Text { at: [0.0; 3], text: "Picked".to_owned() }), "{drawn:?}");
    assert_eq!(transform(&scene, id).position, [0.0; 3], "Move By on a drawing event does nothing");
    assert!(host.take_faults().is_empty());
}

#[test]
fn a_component_goes_as_its_type_or_a_base_and_as_says_whether_it_is_one() {
    use bayleaf_scene::components::{CharacterBody, Scripts};
    // Spin derives from Mover; the Boss runs Spin and has a Character, the Watcher neither.
    let mut spin = Builder::new();
    spin.0.base = "Mover".to_owned();
    spin.node("start", json!({}));
    let mut watcher = Builder::new();
    let start = watcher.node("start", json!({}));
    let boss = watcher.node("findNamed", json!({ "name": "Boss" }));
    let spin_of_boss = watcher.node("getComponent", json!({ "component": "Spin", "fields": [], "bases": ["Mover"] }));
    watcher.link(boss, "object", spin_of_boss, "target");
    let character_of_boss = watcher.node("getComponent", json!({ "component": "Character" }));
    watcher.link(boss, "object", character_of_boss, "target");
    let my_character = watcher.node("getComponent", json!({ "component": "Character" }));
    let checks = [
        ("spin as mover", spin_of_boss, "Mover", true),
        ("spin as spin", spin_of_boss, "Spin", true),
        ("spin as character", spin_of_boss, "Character", false),
        ("character as character", character_of_boss, "Character", true),
        ("character as mover", character_of_boss, "Mover", false),
        ("mine as character", my_character, "Character", false),
    ];
    let mut previous = (start, "then");
    for (message, from, ty, _) in checks {
        let cast = watcher.node("asComponent", json!({ "type": ty }));
        watcher.link(from, "component", cast, "component");
        let log = watcher.node("log", json!({ "message": message }));
        watcher.link(previous.0, previous.1, log, "run");
        watcher.link(cast, "found", log, "value");
        previous = (log, "then");
    }
    // A typed component goes into an object input as the object it is on.
    let name = watcher.node("nameOf", json!({}));
    watcher.link(character_of_boss, "component", name, "target");
    let log = watcher.node("log", json!({ "message": "on" }));
    watcher.link(previous.0, previous.1, log, "run");
    watcher.link(name, "result", log, "text");

    let mut scene = Scene::new();
    let input = Arc::new(Input::default());
    let boss_id = scene.create_object(None, "Boss").unwrap();
    let watcher_id = scene.create_object(None, "Watcher").unwrap();
    let script = |module: &str| ScriptRef { module: module.to_owned(), properties: BTreeMap::new() };
    scene.set(boss_id, Scripts(vec![script("spin.bscript")])).unwrap();
    scene.set(boss_id, CharacterBody::default()).unwrap();
    scene.set(watcher_id, Scripts(vec![script("watcher.bscript")])).unwrap();
    let mut host = ScriptHost::new();
    host.load_bytes(boss_id, 0, Path::new("spin.bscript"), None, &spin.bytes(), &script("spin.bscript"), &mut scene, 0.0, &input).unwrap();
    host.load_bytes(watcher_id, 0, Path::new("watcher.bscript"), None, &watcher.bytes(), &script("watcher.bscript"), &mut scene, 0.0, &input).unwrap();
    host.update(&mut scene, 0.1, 0.0, &input);
    assert!(host.take_faults().is_empty());
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    let expected: Vec<String> = checks.iter().map(|(message, _, _, is)| format!("{message} {is}")).chain(["on Boss".to_owned()]).collect();
    assert_eq!(logs, expected, "a script is its own type and its base's, a built-in only its own, and none is no type");
}

#[test]
fn typed_component_links_follow_the_types_and_a_base_into_a_derived_type_is_refused() {
    let mut b = Builder::new();
    let mover = b.node("getComponent", json!({ "component": "Mover", "fields": [] }));
    let spin = b.node("getComponent", json!({ "component": "Spin", "fields": [], "bases": ["Mover"] }));
    let as_spin = b.node("asComponent", json!({ "type": "Spin", "bases": ["Mover"] }));
    let as_mover = b.node("asComponent", json!({ "type": "Mover" }));
    let walk = b.node("walk", json!({}));
    let link = |from: u32, to: u32, pin: &str| Link { from: PinRef::new(from, "component"), to: PinRef::new(to, pin) };
    assert!(b.0.connect(&CATALOG, link(spin, as_mover, "component")).is_ok(), "any component goes into As");
    assert!(b.0.connect(&CATALOG, link(as_spin, walk, "target")).is_ok(), "a component goes into an object input");
    let typed_in = b.node("componentObject", json!({}));
    assert!(b.0.connect(&CATALOG, link(mover, typed_in, "component")).is_ok());
    // A derived type's output into a typed input of its base takes; a base's into a derived one does not.
    let catalog_def = CATALOG.def_of(b.0.node(as_spin).unwrap()).unwrap();
    assert_eq!(catalog_def.label, "As Spin");
    let spin_ty = catalog_def.output("component").unwrap().ty;
    let mover_ty = CATALOG.def_of(b.0.node(as_mover).unwrap()).unwrap().output("component").unwrap().ty;
    assert!(spin_ty.connects_to(mover_ty) && !mover_ty.connects_to(spin_ty));
}

#[test]
fn a_component_variable_and_function_input_keep_their_type_and_lists_of_components_are_refused() {
    use bayleaf_graph::{ComponentType, Variable};
    use bayleaf_scene::components::{CharacterBody, Scripts};
    let character = VariableType::from_code("component/Character").unwrap();
    let mut b = Builder::new();
    b.0.variables.push(Variable { name: "hero".to_owned(), ty: character, shape: Shape::Single, key: VariableType::Text, start: json!(null) });
    // whose(c: Character) gives back the name of the object c is on.
    declare(&mut b, "whose", &[("c", character)], &[("name", VariableType::Text)]);
    let begin = function_node(&mut b, "functionStart", "whose");
    let name = b.node("nameOf", json!({}));
    b.link(begin, "c", name, "target");
    let give = function_node(&mut b, "functionReturn", "whose");
    b.link(begin, "then", give, "run");
    b.link(name, "result", give, "name");
    // On Start: whether hero is set, then hero = the Boss's Character, then whose(hero).
    let start = b.node("start", json!({}));
    let read = |b: &mut Builder| b.node("variable", json!({ "name": "hero", "item": ["component/Character"] }));
    let before = read(&mut b);
    let said_before = b.node("log", json!({ "message": "before" }));
    b.link(start, "then", said_before, "run");
    b.link(before, "found", said_before, "value");
    let boss = b.node("findNamed", json!({ "name": "Boss" }));
    let get = b.node("getComponent", json!({ "component": "Character" }));
    b.link(boss, "object", get, "target");
    let keep = b.node("setVariable", json!({ "name": "hero", "item": ["component/Character"] }));
    b.link(said_before, "then", keep, "run");
    b.link(get, "component", keep, "value");
    let after = read(&mut b);
    let call = function_node(&mut b, "callFunction", "whose");
    b.link(keep, "then", call, "run");
    b.link(after, "value", call, "c");
    let said = b.node("log", json!({ "message": "hero is on" }));
    b.link(call, "then", said, "run");
    b.link(call, "name", said, "text");
    // The variable gives a Character: it goes where a Character or any component goes, not a Spin.
    let value_ty = CATALOG.def_of(b.0.node(after).unwrap()).unwrap().output("value").unwrap().ty;
    let spin = bayleaf_graph::PinType::ComponentOf(ComponentType::script("Spin", &[]).unwrap());
    assert!(value_ty.connects_to(bayleaf_graph::PinType::Component) && !value_ty.connects_to(spin));

    let mut scene = Scene::new();
    let input = Arc::new(Input::default());
    let boss_id = scene.create_object(None, "Boss").unwrap();
    scene.set(boss_id, CharacterBody::default()).unwrap();
    let me = scene.create_object(None, "Me").unwrap();
    let script = ScriptRef { module: "me.bscript".to_owned(), properties: BTreeMap::new() };
    scene.set(me, Scripts(vec![script.clone()])).unwrap();
    let mut host = ScriptHost::new();
    host.load_bytes(me, 0, Path::new("me.bscript"), None, &b.bytes(), &script, &mut scene, 0.0, &input).unwrap();
    host.update(&mut scene, 0.1, 0.0, &input);
    assert!(host.take_faults().is_empty());
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["before false", "hero is on Boss"]);

    // Lists of components are not kept yet: the script says so instead of compiling.
    let mut listed = Builder::new();
    listed.0.variables.push(Variable { name: "crew".to_owned(), ty: character, shape: Shape::List, key: VariableType::Text, start: json!([]) });
    let problems = compile(&listed.0).unwrap_err();
    assert!(problems.iter().any(|p| p.message.contains("crew")), "{problems:?}");
}

#[test]
fn a_component_type_gives_its_own_field_and_action_nodes_and_a_derived_script_answers_for_its_base() {
    use bayleaf_scene::components::{CharacterBody, Scripts};
    // The nodes a type offers: a field's Get and Set, its actions; physics fields only read.
    let labels = |ty: &str| -> Vec<String> {
        let ty = bayleaf_graph::ComponentType::parse(ty).unwrap();
        super::type_nodes(ty, &["speed".to_owned(), "name:text".to_owned()]).into_iter().map(|n| n.label).collect()
    };
    let character = labels("Character");
    for action in ["Walk", "Jump", "On Ground", "Character Velocity", "Set Character Velocity", "Push Character", "Character Height"] {
        assert!(character.contains(&action.to_owned()), "Character offers {action}: {character:?}");
    }
    assert!(!character.iter().any(|l| l.starts_with("Set Character Height")), "physics reads a Character's fields at play start");
    assert!(labels("PointLight").contains(&"Set Point Light Intensity".to_owned()));
    let mover = labels("script.Mover");
    assert!(mover.contains(&"Mover Speed".to_owned()) && mover.contains(&"Set Mover Speed".to_owned()));
    assert!(!mover.iter().any(|l| l.contains("Name")), "text is not a field");

    // Spin derives from Mover and declares speed; the Boss runs Spin and has a Character.
    let mut spin = Builder::new();
    spin.0.base = "Mover".to_owned();
    spin.property("property", "speed", json!(2.0));
    let mut watcher = Builder::new();
    let start = watcher.node("start", json!({}));
    let boss = watcher.node("findNamed", json!({ "name": "Boss" }));
    let as_mover = watcher.node("asComponent", json!({ "type": "Mover" }));
    let spin_of_boss = watcher.node("getComponent", json!({ "component": "Spin", "fields": ["speed"], "bases": ["Mover"] }));
    watcher.link(boss, "object", spin_of_boss, "target");
    watcher.link(spin_of_boss, "component", as_mover, "component");
    // Mover Speed of the Boss's Spin, read as a Mover's field.
    let speed = watcher.node("componentField", json!({ "type": "Mover", "field": "speed", "fields": ["speed"] }));
    watcher.link(as_mover, "component", speed, "component");
    let said = watcher.node("log", json!({ "message": "speed" }));
    watcher.link(start, "then", said, "run");
    watcher.link(speed, "value", said, "value");
    // The Boss's Character goes into On Ground and Character Height as itself.
    let body = watcher.node("getComponent", json!({ "component": "Character" }));
    watcher.link(boss, "object", body, "target");
    let height = watcher.node("componentField", json!({ "type": "Character", "field": "height" }));
    watcher.link(body, "component", height, "component");
    let grounded = watcher.node("onGround", json!({}));
    watcher.link(body, "component", grounded, "target");
    let told = watcher.node("log", json!({ "message": "height" }));
    watcher.link(said, "then", told, "run");
    watcher.link(height, "value", told, "value");
    let standing = watcher.node("log", json!({ "message": "grounded" }));
    watcher.link(told, "then", standing, "run");
    watcher.link(grounded, "grounded", standing, "value");
    // A Character's fields are refused for setting.
    let mut setter = Builder::new();
    let go = setter.node("start", json!({}));
    let taller = setter.node("setComponentField", json!({ "type": "Character", "field": "height" }));
    setter.link(go, "then", taller, "run");
    let problems = compile(&setter.0).unwrap_err();
    assert!(problems.iter().any(|p| p.message.contains("read only")), "{problems:?}");

    let mut scene = Scene::new();
    let input = Arc::new(Input::default());
    let boss_id = scene.create_object(None, "Boss").unwrap();
    scene.set(boss_id, CharacterBody { height: 2.5, ..CharacterBody::default() }).unwrap();
    let watcher_id = scene.create_object(None, "Watcher").unwrap();
    let script = |module: &str| ScriptRef { module: module.to_owned(), properties: BTreeMap::new() };
    scene.set(boss_id, Scripts(vec![script("spin.bscript")])).unwrap();
    scene.set(watcher_id, Scripts(vec![script("watcher.bscript")])).unwrap();
    let mut host = ScriptHost::new();
    host.load_bytes(boss_id, 0, Path::new("spin.bscript"), None, &spin.bytes(), &script("spin.bscript"), &mut scene, 0.0, &input).unwrap();
    host.load_bytes(watcher_id, 0, Path::new("watcher.bscript"), None, &watcher.bytes(), &script("watcher.bscript"), &mut scene, 0.0, &input).unwrap();
    host.update(&mut scene, 0.1, 0.0, &input);
    assert!(host.take_faults().is_empty());
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["speed 2", "height 2.5", "grounded false"], "a Spin answers as a Mover, and a Character goes in as itself");
}

#[test]
fn call_function_on_a_component_gives_back_the_function_s_outputs_in_the_same_step() {
    use bayleaf_scene::components::Scripts;
    // Health's hurt(amount) logs what it took and gives back what is left of 10, and a text it
    // makes while it runs.
    let mut health = Builder::new();
    declare(&mut health, "hurt", &[("amount", VariableType::Number)], &[("left", VariableType::Number), ("said", VariableType::Text)]);
    let begin = function_node(&mut health, "functionStart", "hurt");
    let said = health.node("log", json!({ "message": "hurt" }));
    health.link(begin, "then", said, "run");
    health.link(begin, "amount", said, "value");
    let left = health.node("subtract", json!({}));
    health.set_value_for_tests(left, "a", json!(10.0));
    health.link(begin, "amount", left, "b");
    let words = health.node("joinText", json!({ "a": "ouch " }));
    let amount = health.node("numberToText", json!({}));
    health.link(begin, "amount", amount, "value");
    health.link(amount, "result", words, "b");
    let give = function_node(&mut health, "functionReturn", "hurt");
    health.link(said, "then", give, "run");
    health.link(left, "result", give, "left");
    health.link(words, "result", give, "said");
    // A function that takes a list is not one another script can call.
    health.0.add_function("many").unwrap();
    let names = bayleaf_graph::Param { name: "names".to_owned(), ty: VariableType::Text, shape: Shape::List, key: VariableType::Text };
    health.0.set_function(&CATALOG, "many", None, Some(vec![names]), None, &FUNCTION_KINDS).unwrap();

    // The caller hurts the Boss's Health by 3 and its own Health by 1 (no component linked: its
    // object's Health), each at once, then logs what each gave back; a Ghost has no Health.
    let mut caller = Builder::new();
    let update = caller.node("update", json!({}));
    let health_of = |caller: &mut Builder, name: &str| {
        let found = caller.node("findNamed", json!({ "name": name }));
        let component = caller.node("getComponent", json!({ "component": "Health", "fields": [] }));
        caller.link(found, "object", component, "target");
        component
    };
    let hurt = json!({ "script": "Health", "function": "hurt", "inputs": ["amount:number"], "outputs": ["left:number", "said:text"] });
    let boss_health = health_of(&mut caller, "Boss");
    let call = caller.node("callFunction", hurt.clone());
    caller.link(update, "then", call, "run");
    caller.link(boss_health, "component", call, "component");
    caller.set_value_for_tests(call, "amount", json!(3.0));
    let mine = caller.node("callFunction", hurt.clone());
    caller.link(call, "then", mine, "run");
    caller.set_value_for_tests(mine, "amount", json!(1.0));
    let ghost_health = health_of(&mut caller, "Ghost");
    let ghost = caller.node("callFunction", hurt);
    caller.link(mine, "then", ghost, "run");
    caller.link(ghost_health, "component", ghost, "component");
    caller.set_value_for_tests(ghost, "amount", json!(5.0));
    let mut last = ghost;
    for (node, pin, message) in [
        (call, "left", "boss left"),
        (call, "said", "boss said"),
        (mine, "left", "mine left"),
        (mine, "said", "mine said"),
        (call, "called", "boss called"),
        (ghost, "called", "ghost called"),
        (ghost, "left", "ghost left"),
    ] {
        let told = caller.node("log", json!({ "message": message }));
        caller.link(last, "then", told, "run");
        caller.link(node, pin, told, "value");
        last = told;
    }
    // Its pins follow the function's inputs and outputs, Called first, and its Component takes a Health.
    let def = CATALOG.def_of(caller.0.node(call).unwrap()).unwrap();
    assert!(def.input("amount").is_some() && def.input("component").and_then(|p| p.ty.component_type()).is_some_and(|t| t.label() == "Health"));
    let outputs: Vec<&str> = def.outputs.iter().map(|p| p.name).collect();
    assert_eq!(outputs, ["then", "called", "left", "said"]);

    let description = crate::ScriptHost::new().describe_all("health.bscript", &health.bytes()).unwrap();
    let listed = |name: &str| description.functions.iter().find(|f| f.name == name).cloned();
    let hurt = listed("hurt").expect("hurt is listed");
    assert!(hurt.invoke && hurt.inputs == ["amount:number"] && hurt.outputs == ["left:number", "said:text"], "{hurt:?}");
    assert!(listed("many").is_none_or(|f| !f.invoke), "a function of lists is not called through a component");

    let mut scene = Scene::new();
    let input = Arc::new(Input::default());
    let boss_id = scene.create_object(None, "Boss").unwrap();
    let me = scene.create_object(None, "Me").unwrap();
    scene.create_object(None, "Ghost").unwrap();
    let script = |module: &str| ScriptRef { module: module.to_owned(), properties: BTreeMap::new() };
    scene.set(boss_id, Scripts(vec![script("health.bscript")])).unwrap();
    scene.set(me, Scripts(vec![script("caller.bscript"), script("health.bscript")])).unwrap();
    let mut host = ScriptHost::new();
    host.load_bytes(boss_id, 0, Path::new("health.bscript"), None, &health.bytes(), &script("health.bscript"), &mut scene, 0.0, &input).unwrap();
    host.load_bytes(me, 0, Path::new("caller.bscript"), None, &caller.bytes(), &script("caller.bscript"), &mut scene, 0.0, &input).unwrap();
    host.load_bytes(me, 1, Path::new("health.bscript"), None, &health.bytes(), &script("health.bscript"), &mut scene, 0.0, &input).unwrap();
    host.update(&mut scene, 0.1, 0.0, &input);
    assert!(host.take_faults().is_empty());
    let logs: Vec<(String, String)> = host.take_logs().into_iter().map(|l| (l.script, l.text)).collect();
    let at = |text: &str| logs.iter().position(|(_, t)| t == text).unwrap_or_else(|| panic!("{text:?} in {logs:?}"));
    // Each Health ran hurt once, at once: its line comes before the caller's, in the same step.
    assert!(at("hurt 3") < at("hurt 1") && at("hurt 1") < at("boss left 7"), "{logs:?}");
    assert_eq!(logs[at("hurt 3")].0, "Health", "a called function's lines are its own script's");
    assert!(at("mine left 9") > 0 && at("boss called true") > 0, "{logs:?}");
    // Each text came back whole, though the second call made its own where the first's had been.
    assert!(at("boss said ouch 3") > 0 && at("mine said ouch 1") > 0, "{logs:?}");
    // A component that is none: the function did not run, and its outputs are zeros.
    assert!(at("ghost called false") > 0 && at("ghost left 0") > 0, "{logs:?}");
    assert_eq!(logs.iter().filter(|(_, t)| t.starts_with("hurt")).count(), 2, "{logs:?}");
}

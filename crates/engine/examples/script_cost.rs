//! How long a play step's scripts take in a scene of many still objects and a few scripted ones.
//!
//! `cargo run --release -p bayleaf-engine --features physics --example script_cost -- [objects] [steps] [plain|busy]`
//! (1000 objects and 200 steps unless given). A fourth script reads a component field each step,
//! unless `plain` is given. With `busy`, more scripts change the scene each step as games do: one
//! sets a light's intensity, one spawns a prefab whose own script destroys it the step after, and
//! one casts a long ray across the boxes. It prints the average of `profile.frames`: the whole
//! step, the scripts, the scripts' own calls (`byScript`) and physics, in milliseconds. The host's
//! own share is the scripts' time less their calls'.

use bayleaf_engine::{CommandRegistry, Session};
use serde_json::{Value, json};

/// Turns its object a little each step.
const SPIN: &str = r#"(module
    (import "bayleaf" "transform_get" (func $get (param i32)))
    (import "bayleaf" "transform_set" (func $set (param i32)))
    (memory (export "memory") 1)
    (func (export "bayleaf_abi") (result i32) i32.const 1)
    (func (export "bayleaf_update") (param $dt f32)
      (call $get (i32.const 0))
      (f32.store (i32.const 16) (f32.add (f32.load (i32.const 16)) (local.get $dt)))
      (call $set (i32.const 0))))"#;

/// Finds an object by name each step and reads its transform.
const FIND: &str = r#"(module
    (import "bayleaf" "find" (func $find (param i32 i32) (result i32)))
    (import "bayleaf" "transform_get_of" (func $of (param i32 i32)))
    (memory (export "memory") 1)
    (data (i32.const 100) "Box 7")
    (func (export "bayleaf_abi") (result i32) i32.const 1)
    (func (export "bayleaf_update") (param $dt f32)
      (call $of (call $find (i32.const 100) (i32.const 5)) (i32.const 0))))"#;

/// Reads a component field of its own object each step, as a character controller reads its
/// gravity scale: with this, scripts see every object's component fields.
const FIELD: &str = r#"(module
    (import "bayleaf" "self_handle" (func $me (result i32)))
    (import "bayleaf" "component_get" (func $get (param i32 i32 i32 i32 i32 i32) (result i32)))
    (memory (export "memory") 1)
    (data (i32.const 100) "transform")
    (data (i32.const 120) "scale")
    (func (export "bayleaf_abi") (result i32) i32.const 1)
    (func (export "bayleaf_update") (param $dt f32)
      (drop (call $get (call $me) (i32.const 100) (i32.const 9) (i32.const 120) (i32.const 5) (i32.const 0)))))"#;

/// Casts a ray down each step.
const LOOK: &str = r#"(module
    (import "bayleaf" "raycast" (func $ray (param f32 f32 f32 f32 f32 f32 f32 i32) (result i32)))
    (memory (export "memory") 1)
    (func (export "bayleaf_abi") (result i32) i32.const 1)
    (func (export "bayleaf_update") (param $dt f32)
      (drop (call $ray (f32.const 0) (f32.const 10) (f32.const 0) (f32.const 0) (f32.const -1) (f32.const 0) (f32.const 100) (i32.const 0)))))"#;

/// Sets its Point Light's intensity each step, so a component other than a transform changes.
const TINT: &str = r#"(module
    (import "bayleaf" "self_handle" (func $me (result i32)))
    (import "bayleaf" "component_set" (func $set (param i32 i32 i32 i32 i32 i32) (result i32)))
    (memory (export "memory") 1)
    (data (i32.const 100) "pointLight")
    (data (i32.const 120) "intensity")
    (func (export "bayleaf_abi") (result i32) i32.const 1)
    (func (export "bayleaf_update") (param $dt f32)
      (f32.store (i32.const 0) (f32.add (f32.load (i32.const 0)) (local.get $dt)))
      (drop (call $set (call $me) (i32.const 100) (i32.const 10) (i32.const 120) (i32.const 9) (i32.const 0)))))"#;

/// Spawns a spark each step.
const SPAWN: &str = r#"(module
    (import "bayleaf" "spawn" (func $spawn (param i32 i32 f32 f32 f32) (result i32)))
    (memory (export "memory") 1)
    (data (i32.const 100) "spark.bprefab")
    (func (export "bayleaf_abi") (result i32) i32.const 1)
    (func (export "bayleaf_update") (param $dt f32)
      (drop (call $spawn (i32.const 100) (i32.const 13) (f32.const 0) (f32.const 5) (f32.const 0)))))"#;

/// A spark's script: it destroys its object in its first step.
const FIZZLE: &str = r#"(module
    (import "bayleaf" "self_handle" (func $me (result i32)))
    (import "bayleaf" "destroy" (func $destroy (param i32) (result i32)))
    (memory (export "memory") 1)
    (func (export "bayleaf_abi") (result i32) i32.const 1)
    (func (export "bayleaf_update") (param $dt f32)
      (drop (call $destroy (call $me)))))"#;

/// Casts a long ray over the boxes each step, which meets none of them.
const SCAN: &str = r#"(module
    (import "bayleaf" "raycast" (func $ray (param f32 f32 f32 f32 f32 f32 f32 i32) (result i32)))
    (memory (export "memory") 1)
    (func (export "bayleaf_abi") (result i32) i32.const 1)
    (func (export "bayleaf_update") (param $dt f32)
      (drop (call $ray (f32.const -1) (f32.const 2) (f32.const -1) (f32.const 1) (f32.const 0) (f32.const 1) (f32.const 100) (i32.const 0)))))"#;

fn run(registry: &CommandRegistry, session: &mut Session, id: &str, params: Value) -> Value {
    registry.execute(session, id, &params).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn main() {
    let mut args = std::env::args().skip(1).take(2).map(|a| a.parse::<usize>().unwrap_or_else(|_| panic!("not a number: {a}")));
    let objects = args.next().unwrap_or(1000);
    let steps = args.next().unwrap_or(200);
    let mode = std::env::args().nth(3).unwrap_or_default();
    let (plain, busy) = (mode == "plain", mode == "busy");
    let dir = std::env::temp_dir().join(format!("bayleaf-script-cost-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, text) in [("spin", SPIN), ("find", FIND), ("look", LOOK), ("field", FIELD), ("tint", TINT), ("spawn", SPAWN), ("fizzle", FIZZLE), ("scan", SCAN)]
    {
        std::fs::write(dir.join(format!("{name}.wasm")), wat::parse_str(text).unwrap()).unwrap();
    }
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    for i in 0..objects {
        let (x, z) = ((i % 40) as f64 * 1.5, (i / 40) as f64 * 1.5);
        run(
            &registry,
            &mut session,
            "scene.object.create",
            json!({"name": format!("Box {i}"), "components": {
                "transform": {"position": [x, 0, z], "rotation": [0, 0, 0], "scale": [1, 1, 1]},
                "mesh": {"color": [0.8, 0.8, 0.8, 1], "metallic": 0, "roughness": 0.5, "still": true},
                "collider": {"shape": "box", "size": [1, 1, 1], "offset": [0, 0, 0], "friction": 0.5, "restitution": 0, "trigger": false},
            }}),
        );
    }
    let scripted: &[&str] = match () {
        _ if plain => &["spin", "find", "look"],
        _ if busy => &["spin", "find", "look", "field", "tint", "spawn", "scan"],
        _ => &["spin", "find", "look", "field"],
    };
    for name in scripted {
        let mut components = json!({"scripts": [{"module": format!("{name}.wasm")}]});
        if *name == "tint" {
            components["pointLight"] = json!({"color": [1, 1, 1], "intensity": 1, "range": 8});
        }
        run(&registry, &mut session, "scene.object.create", json!({"name": name, "components": components}));
    }
    run(&registry, &mut session, "scene.saveAs", json!({"path": dir.join("cost.bscene")}));
    if busy {
        let spark = run(&registry, &mut session, "scene.object.create", json!({"name": "Spark", "components": {"scripts": [{"module": "fizzle.wasm"}]}}));
        run(&registry, &mut session, "scene.prefab.create", json!({"id": spark["id"], "path": dir.join("spark.bprefab")}));
        run(&registry, &mut session, "scene.object.delete", json!({"id": spark["id"]}));
    }
    run(&registry, &mut session, "play.start", Value::Null);
    run(&registry, &mut session, "play.step", json!({"seconds": 1.0 / 60.0, "steps": 20}));
    run(&registry, &mut session, "profile.start", json!({}));
    run(&registry, &mut session, "play.step", json!({"seconds": 1.0 / 60.0, "steps": steps}));
    let read = run(&registry, &mut session, "profile.frames", json!({}));
    run(&registry, &mut session, "play.stop", Value::Null);
    let frames = read["frames"].as_array().cloned().unwrap_or_default();
    let n = frames.len().max(1) as f64;
    let own: f64 = frames.iter().flat_map(|f| f["byScript"].as_array().cloned().unwrap_or_default()).filter_map(|s| s[1].as_f64()).sum::<f64>() / n;
    let average = &read["average"];
    let number = |key: &str| average[key].as_f64().unwrap_or(0.0);
    println!(
        "{objects} objects{}, {} steps: step {:.3} ms, scripts {:.3} ms (their own calls {own:.3} ms), physics {:.3} ms",
        match () {
            _ if plain => "",
            _ if busy => ", scripts reading and setting fields, spawning, destroying and casting rays",
            _ => ", a script reading fields",
        },
        frames.len(),
        number("step"),
        number("scripts"),
        number("physics"),
    );
    std::fs::remove_dir_all(&dir).ok();
}

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use bayleaf_core::StableId;
use bayleaf_scene::Scene;
use bayleaf_scene::components::{DeclaredProperty, PropertyType, PropertyValue, ScriptRef, Scripts, Transform};

use super::host::ScriptHost;
use crate::{Input, ScriptError};

const IMPORTS: &str = r#"
  (import "bayleaf" "log" (func $log (param i32 i32)))
  (import "bayleaf" "transform_get" (func $get (param i32)))
  (import "bayleaf" "transform_set" (func $set (param i32)))
  (import "bayleaf" "property" (func $prop (param i32 i32) (result f32)))
  (import "bayleaf" "key_down" (func $key (param i32 i32) (result i32)))
"#;

/// A module with the standard imports, one page of memory, `bayleaf_abi` returning `abi`, and `body`.
fn module(abi: i32, body: &str) -> Vec<u8> {
    let text = format!(
        r#"(module {IMPORTS}
            (memory (export "memory") 1)
            (data (i32.const 100) "speed")
            (data (i32.const 120) "hello")
            (data (i32.const 140) "W")
            (func (export "bayleaf_abi") (result i32) i32.const {abi})
            {body})"#
    );
    wat::parse_str(text).unwrap()
}

/// Turns the object `speed` degrees per second around Y.
const ROTATE: &str = r#"
  (func (export "bayleaf_update") (param $dt f32)
    (call $get (i32.const 0))
    (f32.store (i32.const 16)
      (f32.add (f32.load (i32.const 16)) (f32.mul (call $prop (i32.const 100) (i32.const 5)) (local.get $dt))))
    (call $set (i32.const 0)))"#;

fn setup(properties: &[(&str, f32)]) -> (Scene, StableId, ScriptRef) {
    let mut scene = Scene::new();
    let id = scene.create_object(None, "Scripted").unwrap();
    let script = ScriptRef {
        module: "test.wasm".into(),
        properties: properties.iter().map(|(k, v)| ((*k).to_owned(), PropertyValue::Number(f64::from(*v)))).collect::<BTreeMap<_, _>>(),
    };
    (scene, id, script)
}

fn load(host: &mut ScriptHost, scene: &mut Scene, id: StableId, script: &ScriptRef, bytes: &[u8]) -> Result<(), ScriptError> {
    load_at(host, scene, id, 0, script, bytes)
}

fn load_at(host: &mut ScriptHost, scene: &mut Scene, id: StableId, index: usize, script: &ScriptRef, bytes: &[u8]) -> Result<(), ScriptError> {
    host.load_bytes(id, index, Path::new("test.wasm"), None, bytes, script, scene, 0.0, &Arc::new(Input::default()))
}

fn rotation_y(scene: &Scene, id: StableId) -> f32 {
    scene.get::<Transform>(id).unwrap().rotation[1]
}

#[test]
fn update_moves_the_object_by_its_property() {
    let (mut scene, id, script) = setup(&[("speed", 90.0)]);
    let mut host = super::test_host();
    load(&mut host, &mut scene, id, &script, &module(1, ROTATE)).unwrap();
    let input = Arc::new(Input::default());
    for _ in 0..10 {
        host.update(&mut scene, 0.1, 0.0, &input);
    }
    assert!((rotation_y(&scene, id) - 90.0).abs() < 1e-3, "one second at 90°/s");
    assert!(host.take_faults().is_empty());
}

#[test]
fn start_runs_once_and_its_log_reaches_the_host() {
    let (mut scene, id, script) = setup(&[]);
    let mut host = super::test_host();
    let body = r#"(func (export "bayleaf_start") (call $log (i32.const 120) (i32.const 5)))"#;
    load(&mut host, &mut scene, id, &script, &module(1, body)).unwrap();
    let logs = host.take_logs();
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].text, "hello");
    assert_eq!(logs[0].object, id);
}

#[test]
fn an_endless_loop_is_stopped_and_other_scripts_keep_running() {
    let (mut scene, looping, script) = setup(&[("speed", 90.0)]);
    let healthy = scene.create_object(None, "Healthy").unwrap();
    let mut host = super::test_host();
    let endless = r#"(func (export "bayleaf_update") (param f32) (loop $l (br $l)))"#;
    load(&mut host, &mut scene, looping, &script, &module(1, endless)).unwrap();
    load(&mut host, &mut scene, healthy, &script, &module(1, ROTATE)).unwrap();
    host.update(&mut scene, 1.0, 0.0, &Arc::new(Input::default()));
    let faults = host.take_faults();
    assert_eq!(faults.len(), 1);
    assert_eq!(faults[0].object, looping);
    assert!(faults[0].error.to_string().contains("limit"), "{}", faults[0].error);
    assert!(rotation_y(&scene, healthy) > 0.0);
    assert_eq!(host.running(), 1);
}

#[test]
fn the_game_sets_how_long_a_call_may_run() {
    // Two million turns of a loop: past the least limit, well within the most.
    let busy = r#"(func (export "bayleaf_update") (param f32) (local $i i32)
        (loop $more
          (local.set $i (i32.add (local.get $i) (i32.const 1)))
          (br_if $more (i32.lt_u (local.get $i) (i32.const 2000000)))))"#;
    let run = |fuel: u64| {
        let (mut scene, id, script) = setup(&[]);
        let mut host = super::test_host();
        let kept = host.set_fuel_per_call(fuel);
        load(&mut host, &mut scene, id, &script, &module(1, busy)).unwrap();
        host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
        (kept, host.take_faults())
    };
    let (kept, faults) = run(1);
    assert_eq!(kept, crate::MIN_FUEL_PER_CALL, "a limit below the least is raised to it");
    assert_eq!(faults.len(), 1, "a low limit stops the busy call");
    assert!(faults[0].error.to_string().contains(&format!("limit of {kept} instructions")), "the fault names the limit set: {}", faults[0].error);
    let (kept, faults) = run(u64::MAX);
    assert_eq!(kept, crate::MAX_FUEL_PER_CALL, "a limit above the most is lowered to it");
    assert!(faults.is_empty(), "a high limit lets it finish: {faults:?}");
}

#[test]
fn memory_stays_within_the_limit() {
    let (mut scene, id, script) = setup(&[]);
    let mut host = super::test_host();
    let pages = |bytes: usize| bytes / 65536;
    // Growing past the limit fails (the script sees -1 and logs); growing within it works.
    let body = format!(
        r#"(func (export "bayleaf_start")
             (if (i32.eq (memory.grow (i32.const {over})) (i32.const -1)) (then (call $log (i32.const 120) (i32.const 5))))
             (if (i32.ne (memory.grow (i32.const 4)) (i32.const -1)) (then (call $log (i32.const 140) (i32.const 1)))))"#,
        over = pages(crate::MEMORY_LIMIT) + 1
    );
    load(&mut host, &mut scene, id, &script, &module(1, &body)).unwrap();
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["hello", "W"], "the large growth was refused and the small one allowed");

    // A module that asks for more memory than the limit at the start does not load.
    let greedy = wat::parse_str(format!(
        r#"(module (memory (export "memory") {}) (func (export "bayleaf_abi") (result i32) i32.const 1))"#,
        pages(crate::MEMORY_LIMIT) + 1
    ))
    .unwrap();
    let (mut scene, id, script) = setup(&[]);
    assert!(load(&mut host, &mut scene, id, &script, &greedy).is_err());
}

#[test]
fn modules_that_break_the_abi_are_refused() {
    let (mut scene, id, script) = setup(&[]);
    let mut host = super::test_host();
    assert!(matches!(load(&mut host, &mut scene, id, &script, &module(7, "")), Err(ScriptError::AbiMismatch { found: 7, .. })));
    let no_abi = wat::parse_str(r#"(module (memory (export "memory") 1))"#).unwrap();
    assert!(matches!(load(&mut host, &mut scene, id, &script, &no_abi), Err(ScriptError::Invalid(..))));
    assert!(matches!(load(&mut host, &mut scene, id, &script, b"not wasm"), Err(ScriptError::Invalid(..))));
    let unknown_import = wat::parse_str(
        r#"(module (import "bayleaf" "launch_missiles" (func)) (memory (export "memory") 1) (func (export "bayleaf_abi") (result i32) i32.const 1))"#,
    )
    .unwrap();
    assert!(load(&mut host, &mut scene, id, &script, &unknown_import).is_err());
}

#[test]
fn bad_pointers_and_values_stop_only_that_script_with_a_reason() {
    let input = Arc::new(Input::default());
    for (body, expected) in [
        (r#"(func (export "bayleaf_update") (param f32) (call $log (i32.const 65530) (i32.const 100)))"#, "outside"),
        (r#"(func (export "bayleaf_update") (param f32) (call $log (i32.const -1) (i32.const 3)))"#, "negative"),
        (r#"(func (export "bayleaf_update") (param f32) (f32.store (i32.const 0) (f32.div (f32.const 0) (f32.const 0))) (call $set (i32.const 0)))"#, "finite"),
        (r#"(func (export "bayleaf_update") (param f32) unreachable)"#, "unreachable"),
    ] {
        let (mut scene, id, script) = setup(&[]);
        let before = scene.get::<Transform>(id).cloned();
        let mut host = super::test_host();
        load(&mut host, &mut scene, id, &script, &module(1, body)).unwrap();
        host.update(&mut scene, 0.1, 0.0, &input);
        let faults = host.take_faults();
        assert_eq!(faults.len(), 1, "{body}");
        assert!(faults[0].error.to_string().contains(expected), "{} does not mention {expected}", faults[0].error);
        assert_eq!(scene.get::<Transform>(id).cloned(), before, "a failing call must not change the object");
        host.update(&mut scene, 0.1, 0.0, &input);
        assert!(host.take_faults().is_empty(), "a stopped script does not run again");
    }
}

#[test]
fn key_down_sees_the_keys_held_this_frame() {
    let (mut scene, id, script) = setup(&[]);
    let mut host = super::test_host();
    // position.x = key_down("W")
    let body = r#"(func (export "bayleaf_update") (param f32)
        (call $get (i32.const 0))
        (f32.store (i32.const 0) (f32.convert_i32_s (call $key (i32.const 140) (i32.const 1))))
        (call $set (i32.const 0)))"#;
    load(&mut host, &mut scene, id, &script, &module(1, body)).unwrap();
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    assert_eq!(scene.get::<Transform>(id).unwrap().position[0], 0.0);
    let held = Arc::new(Input { keys: ["W".to_owned()].into_iter().collect(), ..Input::default() });
    host.update(&mut scene, 0.1, 0.0, &held);
    assert_eq!(scene.get::<Transform>(id).unwrap().position[0], 1.0);
}

#[test]
fn a_changed_module_file_is_reloaded_and_restarted() {
    let dir = std::env::temp_dir().join(format!("bayleaf-script-reload-{}-{}", std::process::id(), module_path!().replace("::", "-")));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("hot.wasm");
    std::fs::write(&path, module(1, "")).unwrap();
    let (mut scene, id, mut script) = setup(&[]);
    script.module = "hot.wasm".into();
    scene.set(id, Scripts(vec![script.clone()])).unwrap();

    let mut host = super::test_host();
    let input = Arc::new(Input::default());
    host.load_scene(&mut scene, &dir, 0.0, &input);
    assert!(host.take_faults().is_empty());
    assert!(host.reload_changed(&mut scene, 0.0, &input).is_empty(), "nothing changed yet");

    let body = r#"(func (export "bayleaf_start") (call $log (i32.const 120) (i32.const 5)))"#;
    std::fs::write(&path, module(1, body)).unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(later).unwrap();
    assert_eq!(host.reload_changed(&mut scene, 0.0, &input), ["hot.wasm"]);
    assert_eq!(host.take_logs().len(), 1, "the new module's start ran");
    assert_eq!(host.len(), 1, "the old instance was replaced");
    std::fs::remove_dir_all(&dir).ok();
}

/// A module declaring `speed` = 45 through `bayleaf_describe`, then rotating by it.
fn described(body_extra: &str) -> Vec<u8> {
    let json = r#"{\"properties\": [[\"speed\", 45.0]]}"#;
    let len = json.replace("\\\"", "\"").len();
    module(
        1,
        &format!(
            r#"(data (i32.const 400) "{json}")
               (func (export "bayleaf_describe") (result i64) (i64.or (i64.shl (i64.const 400) (i64.const 32)) (i64.const {len})))
               {ROTATE} {body_extra}"#
        ),
    )
}

#[test]
fn declared_defaults_apply_unless_the_scene_overrides_them() {
    let input = Arc::new(Input::default());
    let (mut scene, id, script) = setup(&[]);
    let mut host = super::test_host();
    load(&mut host, &mut scene, id, &script, &described("")).unwrap();
    host.update(&mut scene, 1.0, 0.0, &input);
    assert!((rotation_y(&scene, id) - 45.0).abs() < 1e-3, "the declared default 45 is used");

    let (mut scene, id, script) = setup(&[("speed", 10.0)]);
    let mut host = super::test_host();
    load(&mut host, &mut scene, id, &script, &described("")).unwrap();
    host.update(&mut scene, 1.0, 0.0, &input);
    assert!((rotation_y(&scene, id) - 10.0).abs() < 1e-3, "the scene's value wins");

    let declared = host.describe("d.wasm", &described("")).unwrap();
    assert_eq!(
        declared,
        [DeclaredProperty {
            name: "speed".to_owned(),
            ty: PropertyType::Number,
            shape: bayleaf_scene::components::PropertyShape::Single,
            default: PropertyValue::Number(45.0)
        }]
    );
    assert!(host.describe("plain.wasm", &module(1, "")).unwrap().is_empty());
}

#[test]
fn two_scripts_on_one_object_both_run() {
    let (mut scene, id, script) = setup(&[("speed", 30.0)]);
    let mut host = super::test_host();
    load_at(&mut host, &mut scene, id, 0, &script, &module(1, ROTATE)).unwrap();
    load_at(&mut host, &mut scene, id, 1, &script, &module(1, ROTATE)).unwrap();
    assert_eq!(host.len(), 2);
    host.update(&mut scene, 1.0, 0.0, &Arc::new(Input::default()));
    assert!((rotation_y(&scene, id) - 60.0).abs() < 1e-3, "each script turned the object 30°");
}

#[test]
fn scripts_move_other_objects_read_the_mouse_and_ask_for_spawns_and_destroys() {
    let text = r#"(module
        (import "bayleaf" "find" (func $find (param i32 i32) (result i32)))
        (import "bayleaf" "transform_get_of" (func $get_of (param i32 i32)))
        (import "bayleaf" "transform_set_of" (func $set_of (param i32 i32)))
        (import "bayleaf" "mouse_down" (func $mouse (param i32) (result i32)))
        (import "bayleaf" "pointer" (func $pointer (param i32) (result i32)))
        (import "bayleaf" "spawn" (func $spawn (param i32 i32 f32 f32 f32) (result i32)))
        (import "bayleaf" "destroy" (func $destroy (param i32) (result i32)))
        (memory (export "memory") 1)
        (data (i32.const 100) "Target")
        (data (i32.const 120) "Junk")
        (data (i32.const 140) "crate.bprefab")
        (func (export "bayleaf_abi") (result i32) i32.const 1)
        (func (export "bayleaf_update") (param $dt f32) (local $h i32)
          (local.set $h (call $find (i32.const 100) (i32.const 6)))
          (call $get_of (local.get $h) (i32.const 0))
          (f32.store (i32.const 0) (f32.add (f32.load (i32.const 0)) (f32.const 1)))
          (call $set_of (local.get $h) (i32.const 0))
          ;; The pointer's x goes into the target's z.
          (drop (call $pointer (i32.const 64)))
          (call $get_of (local.get $h) (i32.const 0))
          (f32.store (i32.const 8) (f32.load (i32.const 64)))
          (call $set_of (local.get $h) (i32.const 0))
          (if (call $mouse (i32.const 0))
            (then
              (drop (call $spawn (i32.const 140) (i32.const 13) (f32.const 1) (f32.const 2) (f32.const 3)))
              (drop (call $destroy (call $find (i32.const 120) (i32.const 4))))))))"#;
    let bytes = wat::parse_str(text).unwrap();
    let (mut scene, mover, script) = setup(&[]);
    let target = scene.create_object(None, "Target").unwrap();
    let junk = scene.create_object(None, "Junk").unwrap();
    let mut host = super::test_host();
    load(&mut host, &mut scene, mover, &script, &bytes).unwrap();

    let idle = Arc::new(Input { pointer: Some([0.25, -0.5]), ..Input::default() });
    host.update(&mut scene, 0.1, 0.0, &idle);
    let t = scene.get::<Transform>(target).unwrap().clone();
    assert_eq!(t.position[0], 1.0, "another object moved");
    assert_eq!(t.position[2], 0.25, "the pointer was read");
    assert!(host.take_requests().is_empty(), "nothing asked without the button");
    assert!(host.take_faults().is_empty());

    let clicking = Arc::new(Input { buttons: 1, ..Input::default() });
    host.update(&mut scene, 0.1, 0.0, &clicking);
    assert_eq!(
        host.take_requests(),
        [crate::Request::Spawn { by: mover, prefab: "crate.bprefab".into(), position: [1.0, 2.0, 3.0] }, crate::Request::Destroy(junk)]
    );
    assert!(scene.contains(junk), "the play loop does the destroy, not the host");
}

/// The objects the host reads in a step of a scene of `still` objects that never move and one script
/// that turns its object and reads a component field (so scripts see every object's fields). With
/// `changes`, between steps one still object is renamed, one comes and the one before goes.
fn objects_read_per_step(still: usize, changes: bool) -> u64 {
    let text = r#"(module
        (import "bayleaf" "transform_get" (func $get (param i32)))
        (import "bayleaf" "transform_set" (func $set (param i32)))
        (import "bayleaf" "self_handle" (func $me (result i32)))
        (import "bayleaf" "component_get" (func $field (param i32 i32 i32 i32 i32 i32) (result i32)))
        (memory (export "memory") 1)
        (data (i32.const 100) "transform")
        (data (i32.const 120) "scale")
        (func (export "bayleaf_abi") (result i32) i32.const 1)
        (func (export "bayleaf_update") (param $dt f32)
          (drop (call $field (call $me) (i32.const 100) (i32.const 9) (i32.const 120) (i32.const 5) (i32.const 64)))
          (call $get (i32.const 0))
          (f32.store (i32.const 16) (f32.add (f32.load (i32.const 16)) (f32.load (i32.const 64))))
          (call $set (i32.const 0))))"#;
    let (mut scene, id, script) = setup(&[]);
    let walls: Vec<StableId> = (0..still).map(|i| scene.create_object(None, &format!("Wall {i}")).unwrap()).collect();
    let mut host = super::test_host();
    load(&mut host, &mut scene, id, &script, &wat::parse_str(text).unwrap()).unwrap();
    let input = Arc::new(Input::default());
    host.update(&mut scene, 0.1, 0.0, &input);
    let before = (host.objects_read(), rotation_y(&scene, id));
    let mut spark = None;
    for step in 0..10 {
        if changes {
            scene.set(walls[still / 2], bayleaf_scene::components::Name(format!("Wall {step}"))).unwrap();
            if let Some(old) = spark.replace(scene.create_object(None, "Spark").unwrap()) {
                scene.delete_object(old).unwrap();
            }
        }
        host.update(&mut scene, 0.1, 0.0, &input);
    }
    assert!(host.take_faults().is_empty());
    assert!(rotation_y(&scene, id) > before.1, "the script ran and read its scale");
    (host.objects_read() - before.0) / 10
}

#[test]
fn a_step_reads_the_objects_that_moved_not_the_scene() {
    let small = objects_read_per_step(10, false);
    let large = objects_read_per_step(1000, false);
    assert_eq!(small, large, "objects that never move cost a step nothing");
    assert!(large < 10, "a step reads about the one object that moves: {large}");
}

#[test]
fn a_step_reads_the_objects_that_changed_came_or_went_not_the_scene() {
    let small = objects_read_per_step(10, true);
    let large = objects_read_per_step(1000, true);
    assert_eq!(small, large, "objects that never change cost a step nothing");
    assert!(large < 10, "a step reads about the objects that moved, changed or came: {large}");
}

/// Each step, a script on `Probe` asks what most queries see and puts the answers in its transform:
/// what a ray along +X from (-1, 0, 0) hits first and how far, the first object named `Box 7`, how
/// many objects have a Point Light, the first of them and its intensity, how many colliders a ball
/// around (4, 0, 0) touches and the first of them, and how many children the first object has.
const PROBE: &str = r#"(module
    (import "bayleaf" "transform_set" (func $set (param i32)))
    (import "bayleaf" "find" (func $find (param i32 i32) (result i32)))
    (import "bayleaf" "count_with" (func $count (param i32 i32) (result i32)))
    (import "bayleaf" "find_with" (func $with (param i32 i32 i32) (result i32)))
    (import "bayleaf" "component_get" (func $field (param i32 i32 i32 i32 i32 i32) (result i32)))
    (import "bayleaf" "raycast" (func $ray (param f32 f32 f32 f32 f32 f32 f32 i32) (result i32)))
    (import "bayleaf" "overlap" (func $overlap (param i32 i32 i32 i32 i32) (result i32)))
    (import "bayleaf" "child_count" (func $children (param i32) (result i32)))
    (memory (export "memory") 1)
    (data (i32.const 100) "Box 7")
    (data (i32.const 120) "pointLight")
    (data (i32.const 140) "intensity")
    (data (i32.const 300) "\00\00\80\40\00\00\00\00\00\00\00\00\00\00\20\40\00\00\00\00\00\00\00\00\00\00\00\00\00\00\00\00\00\00\00\00")
    (func (export "bayleaf_abi") (result i32) i32.const 1)
    (func (export "bayleaf_update") (param $dt f32)
      (local $light i32)
      (f32.store (i32.const 0) (f32.convert_i32_s
        (call $ray (f32.const -1) (f32.const 0) (f32.const 0) (f32.const 1) (f32.const 0) (f32.const 0) (f32.const 100) (i32.const 200))))
      (f32.store (i32.const 4) (f32.load (i32.const 200)))
      (f32.store (i32.const 8) (f32.convert_i32_s (call $find (i32.const 100) (i32.const 5))))
      (f32.store (i32.const 12) (f32.convert_i32_s (call $count (i32.const 120) (i32.const 10))))
      (local.set $light (call $with (i32.const 120) (i32.const 10) (i32.const 0)))
      (f32.store (i32.const 16) (f32.convert_i32_s (local.get $light)))
      (drop (call $field (local.get $light) (i32.const 120) (i32.const 10) (i32.const 140) (i32.const 9) (i32.const 500)))
      (f32.store (i32.const 20) (f32.load (i32.const 500)))
      (i32.store (i32.const 400) (i32.const 0))
      (f32.store (i32.const 24) (f32.convert_i32_s (call $overlap (i32.const 0) (i32.const -1) (i32.const 300) (i32.const 400) (i32.const 16))))
      (f32.store (i32.const 28) (f32.convert_i32_s (i32.load (i32.const 400))))
      (f32.store (i32.const 32) (f32.convert_i32_s (call $children (i32.const 1))))
      (call $set (i32.const 0))))"#;

fn probe_answers(scene: &Scene, probe: StableId) -> [f32; 9] {
    let t = scene.get::<Transform>(probe).cloned().unwrap_or_default();
    [t.position[0] as f32, t.position[1] as f32, t.position[2] as f32, t.rotation[0], t.rotation[1], t.rotation[2], t.scale[0], t.scale[1], t.scale[2]]
}

fn box_at(scene: &mut Scene, parent: Option<StableId>, name: &str, x: f64) -> StableId {
    let id = scene.create_object(parent, name).unwrap();
    scene.set(id, Transform { position: [x, 0.0, 0.0], ..Transform::default() }).unwrap();
    scene.set(id, bayleaf_scene::components::Collider { shape: bayleaf_scene::components::ColliderShape::Box, size: [1.0; 3], ..Default::default() }).unwrap();
    id
}

/// What the probe saw at each step of a scene that changes between steps as games change it:
/// fields set, objects coming, going, moving in the hierarchy, switched off and renamed. With
/// `fresh`, the host makes what scripts see anew each step instead of following the changes.
fn probed(fresh: bool) -> Vec<[f32; 9]> {
    let mut scene = Scene::new();
    let probe = scene.create_object(None, "Probe").unwrap();
    let light = scene.create_object(None, "Light").unwrap();
    scene.add_component(light, "pointLight").unwrap();
    let boxes: Vec<StableId> = (0..30).map(|i| box_at(&mut scene, None, &format!("Box {i}"), 2.0 * f64::from(i) + 2.0)).collect();
    let script = ScriptRef { module: "probe.wasm".into(), properties: BTreeMap::new() };
    let mut host = super::test_host();
    host.load_bytes(probe, 0, Path::new("probe.wasm"), None, &wat::parse_str(PROBE).unwrap(), &script, &mut scene, 0.0, &Arc::new(Input::default())).unwrap();
    let input = Arc::new(Input::default());
    let mut seen = Vec::new();
    let mut spark = None;
    for step in 0..48 {
        let k = step as f64;
        scene.set_component(light, "pointLight", serde_json::json!({"color": [1, 1, 1], "intensity": k + 1.0, "range": 8})).unwrap();
        // Some steps change which objects there are or where they are in the hierarchy, others
        // only what objects have.
        match step % 6 {
            0 => spark = Some(box_at(&mut scene, None, &format!("Spark {step}"), 0.0)),
            1 => {
                if let Some(old) = spark.take() {
                    scene.delete_object(old).unwrap();
                }
            }
            2 => {
                let name = if scene.name(boxes[7]) == Some("Box 7") { "Box 7b" } else { "Box 7" };
                scene.set(boxes[7], bayleaf_scene::components::Name(name.to_owned())).unwrap();
            }
            3 => {
                let (moved, under) = (boxes[step % 10 + 3], boxes[(step + 1) % 10 + 3]);
                let parent = if scene.parent(moved).is_some() { None } else { Some(under) };
                if !parent.is_some_and(|p| scene.is_inside(p, moved)) {
                    scene.reparent(moved, parent, None).unwrap();
                }
            }
            4 => {
                let on = scene.is_active_self(boxes[0]);
                scene.set_active(boxes[0], !on).unwrap();
                if scene.has_component(boxes[1], "pointLight") {
                    scene.remove_component(boxes[1], "pointLight").unwrap();
                } else {
                    scene.add_component(boxes[1], "pointLight").unwrap();
                }
            }
            _ => {}
        }
        scene.set(boxes[2], Transform { position: [6.0 + 0.25 * k, 0.0, 0.0], ..Transform::default() }).unwrap();
        if fresh {
            host.forget_view();
        }
        host.update(&mut scene, 0.1, k * 0.1, &input);
        seen.push(probe_answers(&scene, probe));
    }
    assert!(host.take_faults().is_empty());
    seen
}

#[test]
fn what_scripts_see_follows_fields_objects_and_hierarchy_changes_as_a_new_view_would_show() {
    let followed = probed(false);
    assert_eq!(followed, probed(true), "following the scene's changes shows what making the view anew shows");
    for (step, seen) in followed.iter().enumerate() {
        assert_eq!(seen[5], step as f32 + 1.0, "the light's intensity set before step {step} is read in it");
    }
    // A spark comes in front of the boxes on some steps and goes on the next.
    let (with_spark, without) = (followed[6], followed[7]);
    assert!(with_spark[1] < without[1], "the ray meets the spark that came, and not after it went: {with_spark:?} {without:?}");
    assert!(followed.iter().any(|s| s[2] == 0.0) && followed.iter().any(|s| s[2] > 0.0), "Box 7 is found by its name only while it has it");
}

/// Numbers that look random and come out the same each run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % below.max(1)
    }

    fn pick(&mut self, scene: &Scene) -> Option<StableId> {
        let ids = scene.ids_in_order();
        (!ids.is_empty()).then(|| ids[self.roll(ids.len())])
    }
}

/// One change of a kind a game or an editor makes to a scene, chosen by the dice.
fn change(scene: &mut Scene, dice: &mut Dice) {
    use bayleaf_scene::components::{Active, Layer, Name, Prefab, Tags};
    let Some(id) = dice.pick(scene) else {
        box_at(scene, None, "Fresh", 0.0);
        return;
    };
    let other = dice.pick(scene).filter(|_| dice.roll(3) > 0);
    let at = |dice: &mut Dice| Transform {
        position: [dice.roll(20) as f64, dice.roll(3) as f64, dice.roll(3) as f64],
        rotation: [0.0, dice.roll(4) as f32 * 30.0, 0.0],
        scale: [1.0 + dice.roll(2) as f32, 1.0, 1.0],
    };
    let flip = |scene: &mut Scene, component: &str| {
        if scene.has_component(id, component) {
            scene.remove_component(id, component).unwrap();
        } else {
            scene.add_component(id, component).unwrap();
        }
    };
    match dice.roll(22) {
        0 => drop(box_at(scene, other, &format!("Box {}", dice.roll(9)), dice.roll(20) as f64)),
        1 => drop(scene.delete_object(id).unwrap()),
        2 => drop(scene.reparent(id, other, Some(dice.roll(3)))),
        3 => drop(scene.reparent_keeping_world(id, other, None)),
        4 | 5 => scene.set(id, at(dice)).unwrap(),
        6 => assert!(scene.set_transform(scene.key(id).unwrap(), at(dice))),
        7 => scene.set(id, Name(format!("Box {}", dice.roll(9)))).unwrap(),
        8 | 9 => drop(scene.set_active(id, !scene.is_active_self(id)).unwrap()),
        10 => scene.set(id, Active(dice.roll(2) == 0)).unwrap(),
        11 => flip(scene, "collider"),
        12 => flip(scene, "pointLight"),
        13 => flip(scene, "playerControl"),
        14 => scene.set(id, Tags(vec![format!("tag {}", dice.roll(4))])).unwrap(),
        15 => scene.set(id, Layer(dice.roll(3) as u8)).unwrap(),
        // A prefab's copy placed, or one of a pack or a scene loaded on top.
        16 => {
            let copied = scene.export(&[id]).unwrap();
            let copies = scene.import(&copied, other, Some(dice.roll(3))).unwrap();
            scene.set(copies[0], Prefab { source: "copy.bprefab".to_owned(), ..Prefab::default() }).unwrap();
        }
        // An object back with the id it had, as a save game puts it.
        17 => {
            let parent = scene.parent(id);
            let copied = scene.export(&[id]).unwrap();
            let ids: Vec<StableId> = copied.iter().map(|o| o.id).collect();
            scene.delete_object(id).unwrap();
            scene.import_as(&copied, parent, None, &ids).unwrap();
        }
        // Changed in place, as a plugin's systems do.
        18 => {
            let mut moved = Vec::new();
            scene.world_mut().each_pair_mut::<StableId, Transform>(|_, id, place| {
                place.position[0] += 1.0;
                moved.push(*id);
            });
            scene.transforms_moved(moved);
            if dice.roll(2) == 0 {
                for (_, name) in scene.world_mut().query_mut::<Name>().take(3) {
                    name.0.push('!');
                }
                scene.note_changed();
            }
        }
        // Undone, and sometimes done again.
        19 => {
            if let Some(changes) = scene.take_changes() {
                let redo = scene.undo_changes(&changes).unwrap();
                if dice.roll(2) == 0 {
                    scene.undo_changes(&redo).unwrap();
                }
            }
            scene.record_changes();
        }
        // More changes than the scene keeps note of.
        20 if dice.roll(6) == 0 => {
            for i in 0..2 * scene.object_count() + 1100 {
                scene.set(id, Name(format!("Box {}", i % 9))).unwrap();
            }
        }
        // Another scene in its place, as play's stop and a scene load put one.
        21 if dice.roll(3) == 0 => {
            *scene = Scene::from_doc(&scene.to_doc()).unwrap();
            scene.record_changes();
        }
        _ => {}
    }
}

/// Fails unless what the host kept shows what a view made anew shows.
fn assert_as_new(kept: &crate::WorldView, scene: &Scene, when: &str) {
    let files = crate::ShapeFiles::default();
    let new = crate::WorldView::of(scene, kept.has_fields().then(Default::default), &mut None, &files);
    let (a, b) = (kept.layout().unwrap(), new.layout().unwrap());
    assert_eq!((&a.ids, &a.parents, &a.children, &a.players, &a.on), (&b.ids, &b.parents, &b.children, &b.players, &b.on), "{when}: the objects");
    assert_eq!((&a.index, &a.by_name, &a.shared_names), (&b.index, &b.by_name, &b.shared_names), "{when}: finding them");
    assert_eq!((&kept.transforms, &kept.positions, &kept.fields), (&new.transforms, &new.positions, &new.fields), "{when}: transforms and fields");
    assert_eq!(kept.spatial().worlds(), new.spatial().worlds(), "{when}: world matrices");
    for (i, (x, y)) in a.objects.iter().zip(&b.objects).enumerate() {
        assert_eq!(
            (&x.key, &x.name, x.prefab_copy, &x.kinds, &x.script_names, x.layer, x.active, x.control),
            (&y.key, &y.name, y.prefab_copy, &y.kinds, &y.script_names, y.layer, y.active, y.control),
            "{when}: object {i}"
        );
        let shape = |o: &crate::Seen| o.shape.as_ref().map(|s| format!("{:?}", s.placed(new.spatial().worlds()[i])));
        assert_eq!(shape(x), shape(y), "{when}: the shape of object {i}");
    }
    use bayleaf_core::math::{DMat4, DVec3};
    let nobody = StableId::from_u128(0);
    for i in 0..12 {
        let from = DVec3::new(f64::from(i) * 2.0 - 2.0, 0.25, 0.25);
        for (direction, radius) in [(DVec3::X, 0.0), (DVec3::Z, 0.3), (DVec3::NEG_Y, 0.0)] {
            assert_eq!(
                kept.hits(from, direction, radius, 100.0, nobody, u32::MAX),
                new.hits(from, direction, radius, 100.0, nobody, u32::MAX),
                "{when}: a ray"
            );
        }
        let area = crate::Area { kind: crate::AreaKind::Ball(1.5), pose: DMat4::from_translation(from) };
        assert_eq!(kept.overlap(&area, nobody, 0b101), new.overlap(&area, nobody, 0b101), "{when}: an area");
    }
}

#[test]
fn what_scripts_see_after_any_changes_is_what_a_new_view_shows() {
    let input = Arc::new(Input::default());
    for seed in 0..60 {
        let mut dice = Dice(seed);
        let mut scene = Scene::new();
        let script = ScriptRef { module: "test.wasm".into(), properties: BTreeMap::new() };
        // Two hosts that look at the scene at different times, one of them reading fields too.
        let mut hosts = [super::test_host(), super::test_host()];
        for i in 0..12 {
            box_at(&mut scene, None, &format!("Box {i}"), 2.0 * f64::from(i));
        }
        let turning = scene.ids_in_order()[dice.roll(12)];
        load(&mut hosts[0], &mut scene, turning, &script, &module(1, ROTATE)).unwrap();
        load(&mut hosts[1], &mut scene, turning, &script, &wat::parse_str(PROBE).unwrap()).unwrap();
        scene.record_changes();
        for round in 0..40 {
            for _ in 0..dice.roll(6) {
                change(&mut scene, &mut dice);
            }
            for (which, host) in hosts.iter_mut().enumerate() {
                if dice.roll(2) == 0 {
                    continue;
                }
                if dice.roll(2) == 0 {
                    host.update(&mut scene, 0.1, 0.0, &input);
                }
                assert_as_new(&host.world_view(&scene), &scene, &format!("seed {seed}, round {round}, host {which}"));
            }
        }
    }
}

#[test]
fn an_object_property_points_into_its_own_prefab_copy_before_the_whole_scene() {
    // Moves the object its `target` property names 1 along X each step.
    let json = r#"{\"properties\": [[\"target\", \"\", \"object\"]]}"#;
    let len = json.replace("\\\"", "\"").len();
    let text = format!(
        r#"(module
        (import "bayleaf" "property_object" (func $object (param i32 i32) (result i32)))
        (import "bayleaf" "transform_get_of" (func $get_of (param i32 i32)))
        (import "bayleaf" "transform_set_of" (func $set_of (param i32 i32)))
        (memory (export "memory") 1)
        (data (i32.const 100) "target")
        (data (i32.const 400) "{json}")
        (func (export "bayleaf_abi") (result i32) i32.const 1)
        (func (export "bayleaf_describe") (result i64) (i64.or (i64.shl (i64.const 400) (i64.const 32)) (i64.const {len})))
        (func (export "bayleaf_update") (param $dt f32) (local $h i32)
          (local.set $h (call $object (i32.const 100) (i32.const 6)))
          (if (local.get $h)
            (then
              (call $get_of (local.get $h) (i32.const 0))
              (f32.store (i32.const 0) (f32.add (f32.load (i32.const 0)) (f32.const 1)))
              (call $set_of (local.get $h) (i32.const 0))))))"#
    );
    let bytes = wat::parse_str(text).unwrap();
    let mut scene = Scene::new();
    // An object of the same name outside the copies, first in the hierarchy.
    let outside = scene.create_object(None, "Lid").unwrap();
    let pointing =
        |name: &str| ScriptRef { module: "test.wasm".into(), properties: BTreeMap::from([("target".to_owned(), PropertyValue::Text(name.to_owned()))]) };
    let mut host = super::test_host();
    let mut lids = Vec::new();
    for _ in 0..2 {
        let copy = scene.create_object(None, "Crate").unwrap();
        scene.set(copy, bayleaf_scene::components::Prefab::new("crate.bprefab")).unwrap();
        // The script sits on the copy's root and on a child beside the lid.
        let handle = scene.create_object(Some(copy), "Handle").unwrap();
        lids.push(scene.create_object(Some(copy), "Lid").unwrap());
        load(&mut host, &mut scene, copy, &pointing("Lid"), &bytes).unwrap();
        load(&mut host, &mut scene, handle, &pointing("Lid"), &bytes).unwrap();
    }
    // A script outside any copy points at a name only one object has, as before.
    let loner = scene.create_object(None, "Loner").unwrap();
    let away = scene.create_object(None, "Away").unwrap();
    load(&mut host, &mut scene, loner, &pointing("Away"), &bytes).unwrap();
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    assert!(host.take_faults().is_empty());
    let x = |id: StableId| scene.get::<Transform>(id).unwrap().position[0];
    for lid in &lids {
        assert!(x(*lid) > 0.0, "the scripts of each copy moved that copy's own lid");
    }
    assert_eq!(x(outside), 0.0, "the first object of that name in the scene is not the copies' lid");
    assert!(x(away) > 0.0, "a name only one object has still finds it");
}

#[test]
fn bad_handles_stop_the_script_with_a_reason() {
    let text = r#"(module
        (import "bayleaf" "transform_get_of" (func $get_of (param i32 i32)))
        (memory (export "memory") 1)
        (func (export "bayleaf_abi") (result i32) i32.const 1)
        (func (export "bayleaf_update") (param f32) (call $get_of (i32.const 999) (i32.const 0))))"#;
    let (mut scene, id, script) = setup(&[]);
    let mut host = super::test_host();
    load(&mut host, &mut scene, id, &script, &wat::parse_str(text).unwrap()).unwrap();
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    let faults = host.take_faults();
    assert!(faults[0].error.to_string().contains("no object with handle 999"), "{}", faults[0].error);
}

/// Scripts built into the game (native mode), registered as the SDK's `script!` does natively.
mod natives {
    use bayleaf_script_sdk::{Property, Script, Transform, log, property};

    /// Turns around Y by `speed` degrees a second, and moves to x = the steps it counted itself.
    #[derive(Default)]
    pub struct Spin {
        steps: u32,
    }

    impl Script for Spin {
        const PROPERTIES: &'static [Property] = &[Property::Number("speed", 90.0)];

        fn start(&mut self) {
            log("native start");
        }

        fn update(&mut self, dt: f32) {
            self.steps += 1;
            let mut t = Transform::get();
            t.rotation[1] += property("speed").unwrap_or(0.0) * dt;
            t.position[0] = self.steps as f32;
            t.set();
        }
    }

    /// Sets a transform that is not a number.
    #[derive(Default)]
    pub struct Broken;

    impl Script for Broken {
        fn update(&mut self, _dt: f32) {
            let mut t = Transform::get();
            t.position[0] = f32::NAN;
            t.set();
        }
    }

    /// Panics on its first step.
    #[derive(Default)]
    pub struct Panicky;

    impl Script for Panicky {
        fn update(&mut self, _dt: f32) {
            let steps: Vec<u32> = Vec::new();
            let _ = steps[3];
        }
    }

    /// Declares Ring with a level, and says when it rings.
    #[derive(Default)]
    pub struct Alarm;

    impl Script for Alarm {
        const EVENTS: &'static [bayleaf_script_sdk::Event] =
            &[bayleaf_script_sdk::Event { name: "Ring", values: &[("level", bayleaf_script_sdk::ValueKind::Number)] }];

        fn message(&mut self, name: &str, _value: f32) {
            if name == "Ring" {
                log(&format!("ring {}", bayleaf_script_sdk::event::number(0)));
            }
        }
    }

    /// Subscribes to the Bell's Alarm, rings it, and says what it heard and from where.
    #[derive(Default)]
    pub struct Listener;

    impl Script for Listener {
        fn start(&mut self) {
            let alarm = bayleaf_script_sdk::Object::find("Bell").and_then(|bell| bell.component("Alarm"));
            if let Some(alarm) = alarm {
                alarm.subscribe("Ring");
                alarm.trigger_event("Ring", &[bayleaf_script_sdk::EventValue::Number(2.0)]);
            }
        }

        fn message(&mut self, name: &str, _value: f32) {
            if name == "Alarm/Ring" {
                let from = bayleaf_script_sdk::event::source().map(|c| c.object().name()).unwrap_or_default();
                log(&format!("heard {from} {}", bayleaf_script_sdk::event::number(0)));
            }
        }
    }

    /// Keeps `speed` in a field, counting how often it read it, and turns all its objects at once:
    /// around Y by `speed`, to x = how many times it read its properties.
    #[derive(Default)]
    pub struct Counted {
        speed: f32,
        reads: u32,
    }

    impl Script for Counted {
        const PROPERTIES: &'static [Property] = &[Property::Number("speed", 0.0)];

        fn read_properties(&mut self) {
            self.reads += 1;
            self.speed = property("speed").unwrap_or(0.0);
        }

        fn update_many(objects: &mut bayleaf_script_sdk::Many<'_, Self>, dt: f32) {
            for (counted, t) in objects.iter_mut() {
                t.rotation[1] += counted.speed * dt;
                t.position[0] = counted.reads as f32;
            }
        }
    }

    pub mod spin {
        bayleaf_script_sdk::script!(super::Spin);
    }
    pub mod counted {
        bayleaf_script_sdk::script!(super::Counted);
    }
    pub mod alarm {
        bayleaf_script_sdk::script!(super::Alarm);
    }
    pub mod listener {
        bayleaf_script_sdk::script!(super::Listener);
    }
    pub mod broken {
        bayleaf_script_sdk::script!(super::Broken);
    }
    pub mod panicky {
        bayleaf_script_sdk::script!(super::Panicky);
    }

    /// Reads its object's tree: the text `label`, the list `stops` and the map `grades`, and asks
    /// to change them.
    #[derive(Default)]
    pub struct TreeLists;

    impl Script for TreeLists {
        fn update(&mut self, _dt: f32) {
            let Some(me) = bayleaf_script_sdk::Object::this() else { return };
            let label = me.tree_text("label").unwrap_or_else(|| "none".to_owned());
            let stops = me.tree_list("stops").map(|items| format!("{items:?}")).unwrap_or_else(|| "none".to_owned());
            log(&format!("{label} {stops} {}", me.tree_text("missing").is_none()));
            me.set_tree_text("label", "Night Guard");
            me.tree_list_add("stops", bayleaf_script_sdk::EventValue::Text("gate"));
            me.tree_list_insert("stops", 0, bayleaf_script_sdk::EventValue::Whole(3));
            me.tree_list_set("stops", 1, bayleaf_script_sdk::EventValue::Flag(true));
            me.tree_list_remove("stops", 2);
            me.tree_list_clear("stops");
            let grades = me.tree_map("grades").map(|entries| format!("{entries:?}")).unwrap_or_else(|| "none".to_owned());
            log(&format!("{grades} {}", me.tree_map("stops").is_none()));
            me.tree_map_set("grades", "cy", bayleaf_script_sdk::EventValue::Text("C"));
            me.tree_map_remove("grades", "ann");
            me.tree_map_clear("grades");
        }
    }

    pub mod tree_lists {
        bayleaf_script_sdk::script!(super::TreeLists);
    }

    /// Says where its object is in the world and what is around it in the hierarchy, then puts the
    /// object Marker (a child of its parent) one unit above it in the world, turned as it is.
    #[derive(Default)]
    pub struct Aim;

    impl Script for Aim {
        fn update(&mut self, _dt: f32) {
            let Some(me) = bayleaf_script_sdk::Object::this() else { return };
            let round = |v: [f32; 3]| v.map(|x| (x * 1000.0).round() / 1000.0 + 0.0);
            let parent = me.parent().map(|p| p.name()).unwrap_or_default();
            let siblings: Vec<String> = me.parent().map(|p| p.children().map(|c| c.name()).collect()).unwrap_or_default();
            log(&format!("{parent} {siblings:?} {}", me.child_count()));
            log(&format!("{:?} {:?} {:?}", round(me.world_position()), round(me.forward()), round(me.world_rotation())));
            log(&format!("{:?} {:?}", round(me.right()), round(me.up())));
            let mut above = me.world_position();
            above[1] += 1.0;
            if let Some(marker) = bayleaf_script_sdk::Object::find("Marker") {
                marker.set_world_place(above, me.world_rotation());
            }
        }
    }

    pub mod aim {
        bayleaf_script_sdk::script!(super::Aim);
    }

    /// Lets others call greet(name): a line naming them and how many it greeted so far.
    #[derive(Default)]
    pub struct Greeter {
        greeted: i32,
    }

    impl Script for Greeter {
        const FUNCTIONS: &'static [bayleaf_script_sdk::Function] = &[bayleaf_script_sdk::Function {
            name: "greet",
            inputs: &[("name", bayleaf_script_sdk::ValueKind::Text)],
            outputs: &[("line", bayleaf_script_sdk::ValueKind::Text), ("count", bayleaf_script_sdk::ValueKind::Whole)],
            invoke: true,
            tree: false,
        }];

        fn call(&mut self, name: &str) -> Option<Vec<bayleaf_script_sdk::CallValue>> {
            use bayleaf_script_sdk::CallValue;
            (name == "greet").then(|| {
                self.greeted += 1;
                log("greeting");
                vec![CallValue::Text(format!("hello {}", bayleaf_script_sdk::event::text(0))), CallValue::Whole(self.greeted)]
            })
        }
    }

    /// Calls the Host's Greeter twice in its update and says what came back, then asks for a
    /// function it lacks and a component that is not there.
    #[derive(Default)]
    pub struct Visitor;

    impl Script for Visitor {
        const ALONE: bool = true;

        fn update(&mut self, _dt: f32) {
            use bayleaf_script_sdk::{CallError, EventValue, Object};
            let Some(greeter) = Object::find("Host").and_then(|host| host.component("Greeter")) else { return };
            let first = greeter.call("greet", &[EventValue::Text("Ann")]);
            let second = greeter.call("greet", &[EventValue::Text("Bo")]);
            if let (Ok(first), Ok(second)) = (first, second) {
                log(&format!("{} {} / {} {}", first.text(0), first.whole(1), second.text(0), second.whole(1)));
            }
            let lacking = greeter.call("wave", &[]);
            let gone = Object::this().and_then(|me| me.component("Greeter")).map(|c| c.call("greet", &[]));
            log(&format!("{} {}", lacking == Err(CallError::NoFunction), gone.is_none_or(|g| g == Err(CallError::NoComponent))));
        }
    }

    /// Picked up; an Interactable.
    #[derive(Default)]
    pub struct Pickup;

    impl Script for Pickup {
        const BASE: &'static str = "Interactable";
    }

    /// Opens; an Interactable too.
    #[derive(Default)]
    pub struct Door;

    impl Script for Door {
        const BASE: &'static str = "Interactable";
    }

    /// Says, for each object it looks at, how many scripts it has, whether one is an Interactable,
    /// and whether that one is a Pickup or a Door, without naming every interactable script.
    #[derive(Default)]
    pub struct Seeker;

    impl Script for Seeker {
        fn start(&mut self) {
            use bayleaf_script_sdk::Object;
            for name in ["Crate", "Gate", "Rock"] {
                let Some(object) = Object::find(name) else { continue };
                let found = object.component_of("Interactable");
                let what = found.map_or("none", |c| {
                    if c.is("Pickup") {
                        "pickup"
                    } else if c.is("Door") {
                        "door"
                    } else {
                        "other"
                    }
                });
                let interactable = object.components().filter(|c| c.is("interactable")).count();
                log(&format!("{name} {} {what} {interactable}", object.components().count()));
            }
        }
    }

    pub mod greeter {
        bayleaf_script_sdk::script!(super::Greeter);
    }
    pub mod pickup {
        bayleaf_script_sdk::script!(super::Pickup);
    }
    pub mod door {
        bayleaf_script_sdk::script!(super::Door);
    }
    pub mod seeker {
        bayleaf_script_sdk::script!(super::Seeker);
    }
    pub mod visitor {
        bayleaf_script_sdk::script!(super::Visitor);
    }
}

/// A Rust script calls a Rust script's function through its component and gets its outputs back
/// at once, a text whole after a second call; what the called script logs comes first.
#[test]
fn a_native_script_calls_another_s_function_and_gets_its_outputs_back() {
    let mut host = super::test_host();
    host.set_natives(vec![
        (std::path::PathBuf::from("scripts/greeter.wasm"), natives::greeter::bayleaf_native()),
        (std::path::PathBuf::from("scripts/visitor.wasm"), natives::visitor::bayleaf_native()),
    ]);
    let mut scene = Scene::new();
    let greeter = scene.create_object(None, "Host").unwrap();
    let visitor = scene.create_object(None, "Visitor").unwrap();
    let script = |module: &str| ScriptRef { module: module.into(), properties: Default::default() };
    scene.set(greeter, Scripts(vec![script("game/scripts/greeter.wasm")])).unwrap();
    scene.set(visitor, Scripts(vec![script("game/scripts/visitor.wasm")])).unwrap();
    load_native(&mut host, &mut scene, greeter, "game/scripts/greeter.wasm").unwrap();
    load_native(&mut host, &mut scene, visitor, "game/scripts/visitor.wasm").unwrap();
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    assert!(host.take_faults().is_empty());
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["greeting", "greeting", "hello Ann 1 / hello Bo 2", "true true"]);
}

/// A native script reads a tree's text and list values through the SDK, and its changes reach the
/// tree as requests, each with what it asked.
#[test]
fn a_native_script_reads_and_changes_a_trees_text_lists_and_maps() {
    use crate::{BehaviourRequest, EventArg, TreeListChange, TreeMapChange, TreeValue};
    let mut host = super::test_host();
    host.set_natives(vec![(std::path::PathBuf::from("scripts/tree_lists.wasm"), natives::tree_lists::bayleaf_native())]);
    let mut scene = Scene::new();
    let guard = scene.create_object(None, "Guard").unwrap();
    scene.set(guard, Scripts(vec![ScriptRef { module: "game/scripts/tree_lists.wasm".into(), properties: Default::default() }])).unwrap();
    load_native(&mut host, &mut scene, guard, "game/scripts/tree_lists.wasm").unwrap();
    let stops: Arc<[EventArg]> = Arc::from([EventArg::Text("door".to_owned()), EventArg::Object(Some(guard)), EventArg::Vector([1.0, 2.0, 3.0])]);
    let grades: Arc<[(String, EventArg)]> = Arc::from([("ann".to_owned(), EventArg::Text("A".to_owned())), ("bo".to_owned(), EventArg::Whole(2))]);
    let values = vec![
        ("label".to_owned(), TreeValue::Text("Guard".into())),
        ("stops".to_owned(), TreeValue::List(stops)),
        ("grades".to_owned(), TreeValue::Map(grades)),
    ];
    host.set_behaviour(crate::BehaviourView { objects: [(guard, values)].into_iter().collect() });
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    assert!(host.take_faults().is_empty());
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs.len(), 2, "{logs:?}");
    assert_eq!(logs[1], "[(\"ann\", Text(\"A\")), (\"bo\", Whole(2))] true", "a map's keys and values in order; a list is no map");
    assert!(logs[0].starts_with("Guard [Text(\"door\"), Object(Some("), "the text and the list's items: {}", logs[0]);
    assert!(logs[0].ends_with("Vector([1.0, 2.0, 3.0])] true"), "an object item reads as its handle; a value it lacks is none: {}", logs[0]);
    let asked: Vec<BehaviourRequest> =
        host.take_requests().into_iter().filter_map(|r| if let crate::Request::Behaviour { request, .. } = r { Some(request) } else { None }).collect();
    let list = |change| BehaviourRequest::List { name: "stops".to_owned(), change };
    let map = |change| BehaviourRequest::Map { name: "grades".to_owned(), change };
    assert_eq!(
        asked,
        [
            BehaviourRequest::Set { name: "label".to_owned(), value: TreeValue::Text("Night Guard".into()) },
            list(TreeListChange::Add(EventArg::Text("gate".to_owned()))),
            list(TreeListChange::Insert(0, EventArg::Whole(3))),
            list(TreeListChange::Replace(1, EventArg::Flag(true))),
            list(TreeListChange::Remove(2)),
            list(TreeListChange::Clear),
            map(TreeMapChange::Set("cy".to_owned(), EventArg::Text("C".to_owned()))),
            map(TreeMapChange::Remove("ann".to_owned())),
            map(TreeMapChange::Clear),
        ]
    );
}

/// A Rust script finds the scripts of an object that derive from a base, and asks a component
/// whether it is one, through the SDK, in the Inspector's order.
#[test]
fn a_native_script_finds_scripts_by_the_base_they_derive_from() {
    let mut host = super::test_host();
    host.set_natives(vec![
        (std::path::PathBuf::from("scripts/pickup.wasm"), natives::pickup::bayleaf_native()),
        (std::path::PathBuf::from("scripts/door.wasm"), natives::door::bayleaf_native()),
        (std::path::PathBuf::from("scripts/spin.wasm"), natives::spin::bayleaf_native()),
        (std::path::PathBuf::from("scripts/seeker.wasm"), natives::seeker::bayleaf_native()),
    ]);
    let mut scene = Scene::new();
    let script = |module: &str| ScriptRef { module: module.into(), properties: Default::default() };
    let objects = [("Crate", &["spin", "pickup"][..]), ("Gate", &["door"][..]), ("Rock", &["spin"][..])];
    let mut placed = Vec::new();
    for (name, scripts) in objects {
        let id = scene.create_object(None, name).unwrap();
        scene.set(id, Scripts(scripts.iter().map(|s| script(&format!("game/scripts/{s}.wasm"))).collect())).unwrap();
        placed.push((id, scripts));
    }
    for (id, scripts) in placed {
        for (index, name) in scripts.iter().enumerate() {
            let path = format!("game/scripts/{name}.wasm");
            host.load_bytes(id, index, Path::new(&path), None, b"", &script(&path), &mut scene, 0.0, &Arc::new(Input::default())).unwrap();
        }
    }
    let seeker = scene.create_object(None, "Seeker").unwrap();
    scene.set(seeker, Scripts(vec![script("game/scripts/seeker.wasm")])).unwrap();
    load_native(&mut host, &mut scene, seeker, "game/scripts/seeker.wasm").unwrap();
    assert!(host.take_faults().is_empty());
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).filter(|l| l != "native start").collect();
    assert_eq!(logs, ["Crate 2 pickup 1", "Gate 1 door 1", "Rock 1 none 0"], "each object's own interactable script, found by its base");
}

/// Loads the module at `path` (bytes unused when a native script stands for it) on `object`.
fn load_native(host: &mut ScriptHost, scene: &mut Scene, object: StableId, path: &str) -> Result<(), ScriptError> {
    let script =
        ScriptRef { module: path.into(), properties: scene.get::<Scripts>(object).and_then(|s| s.0.first().map(|s| s.properties.clone())).unwrap_or_default() };
    host.load_bytes(object, 0, Path::new(path), None, b"", &script, scene, 0.0, &Arc::new(Input::default()))
}

#[test]
fn a_rust_script_reads_its_parent_children_and_place_in_the_world_and_places_another_there() {
    // Eye is 2 ahead of Rig (its -Z); Rig stands at x 10, turned a quarter round Y, so ahead is -X.
    let mut host = super::test_host();
    host.set_natives(vec![(std::path::PathBuf::from("scripts/aim.wasm"), natives::aim::bayleaf_native())]);
    let mut scene = Scene::new();
    let rig = scene.create_object(None, "Rig").unwrap();
    scene.set(rig, Transform { position: [10.0, 0.0, 0.0], rotation: [0.0, 90.0, 0.0], scale: [1.0; 3] }).unwrap();
    let eye = scene.create_object(Some(rig), "Eye").unwrap();
    scene.set(eye, Transform { position: [0.0, 1.5, -2.0], ..Transform::default() }).unwrap();
    let marker = scene.create_object(Some(rig), "Marker").unwrap();
    scene.set(eye, Scripts(vec![ScriptRef { module: "game/scripts/aim.wasm".into(), properties: Default::default() }])).unwrap();
    load_native(&mut host, &mut scene, eye, "game/scripts/aim.wasm").unwrap();
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    assert!(host.take_faults().is_empty());
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs[0], r#"Rig ["Eye", "Marker"] 0"#);
    assert_eq!(logs[1], "[8.0, 1.5, 0.0] [-1.0, 0.0, 0.0] [0.0, 90.0, 0.0]", "the parent's place and turn carry the child");
    assert_eq!(logs[2], "[0.0, 0.0, -1.0] [0.0, 1.0, 0.0]");
    // One above Eye in the world, turned as Eye is: under Rig, that is above Eye's own place.
    let placed = scene.get::<Transform>(marker).unwrap();
    let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4);
    assert!(near(placed.position, [0.0, 2.5, -2.0]), "{placed:?}");
    assert!(placed.rotation.iter().all(|r| r.abs() < 1e-3), "{placed:?}");
}

#[test]
fn native_scripts_trigger_and_subscribe_to_a_components_event_as_visual_scripts_do() {
    let mut host = super::test_host();
    host.set_natives(vec![
        (std::path::PathBuf::from("scripts/alarm.wasm"), natives::alarm::bayleaf_native()),
        (std::path::PathBuf::from("scripts/listener.wasm"), natives::listener::bayleaf_native()),
    ]);
    let mut scene = Scene::new();
    let bell = scene.create_object(None, "Bell").unwrap();
    let ear = scene.create_object(None, "Ear").unwrap();
    let script = |module: &str| ScriptRef { module: module.into(), properties: Default::default() };
    scene.set(bell, Scripts(vec![script("game/scripts/alarm.wasm")])).unwrap();
    scene.set(ear, Scripts(vec![script("game/scripts/listener.wasm")])).unwrap();
    load_native(&mut host, &mut scene, bell, "game/scripts/alarm.wasm").unwrap();
    load_native(&mut host, &mut scene, ear, "game/scripts/listener.wasm").unwrap();
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    assert!(host.take_faults().is_empty());
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["ring 2", "heard Bell 2"], "the alarm rings, and the listener hears it with where it rang");
}

#[test]
fn native_scripts_run_through_the_host_each_object_with_its_own_value() {
    let mut host = super::test_host();
    host.set_natives(vec![(std::path::PathBuf::from("scripts/spin.wasm"), natives::spin::bayleaf_native())]);
    let (mut scene, fast, script) = setup(&[("speed", 45.0)]);
    scene.set(fast, Scripts(vec![script])).unwrap();
    let plain = scene.create_object(None, "Plain").unwrap();
    load_native(&mut host, &mut scene, fast, "game/scripts/spin.wasm").unwrap();
    load_native(&mut host, &mut scene, plain, "game/scripts/spin.wasm").unwrap();
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["native start", "native start"], "each object's script started");

    let input = Arc::new(Input::default());
    host.update(&mut scene, 1.0, 0.0, &input);
    host.update(&mut scene, 1.0, 0.0, &input);
    assert!(host.take_faults().is_empty());
    assert!((rotation_y(&scene, fast) - 90.0).abs() < 1e-3, "the scene's speed: {}", rotation_y(&scene, fast));
    assert!((rotation_y(&scene, plain) - 180.0).abs() < 1e-3, "the declared default: {}", rotation_y(&scene, plain));
    let x = |id| scene.get::<Transform>(id).unwrap().position[0];
    assert_eq!((x(fast), x(plain)), (2.0, 2.0), "each object counts its own steps");
}

#[test]
fn a_native_script_reads_its_properties_once_and_again_after_another_script_sets_one() {
    let input = Arc::new(Input::default());
    let mut host = super::test_host();
    host.set_natives(vec![(std::path::PathBuf::from("test.wasm"), natives::counted::bayleaf_native())]);
    let (mut scene, id, script) = setup(&[("speed", 45.0)]);
    scene.set(id, Scripts(vec![script])).unwrap();
    load_native(&mut host, &mut scene, id, "test.wasm").unwrap();
    // In its second update, sets `speed` of the script `test` on the object named Scripted.
    let writer = format!(
        r#"(module {IMPORTS}
            (import "bayleaf" "find" (func $find (param i32 i32) (result i32)))
            (import "bayleaf" "component_set" (func $component_set (param i32 i32 i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 16) "Scriptedtestspeed")
            (global $steps (mut i32) (i32.const 0))
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param $dt f32)
              (global.set $steps (i32.add (global.get $steps) (i32.const 1)))
              (if (i32.eq (global.get $steps) (i32.const 2))
                (then
                  (f32.store (i32.const 64) (f32.const 5))
                  (drop (call $component_set (call $find (i32.const 16) (i32.const 8)) (i32.const 24) (i32.const 4) (i32.const 28) (i32.const 5) (i32.const 64)))))))"#
    );
    let setter = scene.create_object(None, "Setter").unwrap();
    let none = ScriptRef { module: "setter.wasm".into(), properties: BTreeMap::new() };
    host.load_bytes(setter, 0, Path::new("setter.wasm"), None, &wat::parse_str(writer).unwrap(), &none, &mut scene, 0.0, &input).unwrap();
    let mut step = |scene: &mut Scene| {
        host.update(scene, 1.0, 0.0, &input);
        let t = scene.get::<Transform>(id).unwrap();
        (t.position[0], t.rotation[1])
    };
    let (reads, _) = step(&mut scene);
    let (same, turned) = step(&mut scene);
    assert_eq!(reads, same, "not read again while nothing changed");
    assert!((turned - 90.0).abs() < 1e-3, "the scene's speed, from the field: {turned}");
    let (again, _) = step(&mut scene);
    assert!(again > same, "read again after another script set one");
    let (_, faster) = step(&mut scene);
    let (_, fastest) = step(&mut scene);
    assert!((fastest - faster - 5.0).abs() < 1e-3, "the new speed: {}", fastest - faster);
    assert!(host.take_faults().is_empty());
}

#[test]
fn a_native_script_that_breaks_the_rules_or_panics_stops_alone_with_a_reason() {
    let input = Arc::new(Input::default());
    for (native, expected) in [(natives::broken::bayleaf_native(), "finite"), (natives::panicky::bayleaf_native(), "panicked")] {
        let mut host = super::test_host();
        host.set_natives(vec![(std::path::PathBuf::from("bad.wasm"), native), (std::path::PathBuf::from("spin.wasm"), natives::spin::bayleaf_native())]);
        let (mut scene, bad, _) = setup(&[]);
        let good = scene.create_object(None, "Good").unwrap();
        load_native(&mut host, &mut scene, bad, "bad.wasm").unwrap();
        load_native(&mut host, &mut scene, good, "spin.wasm").unwrap();
        host.update(&mut scene, 1.0, 0.0, &input);
        let faults = host.take_faults();
        assert_eq!(faults.len(), 1, "{expected}: {faults:?}");
        assert!(faults[0].error.to_string().contains(expected), "{} does not mention {expected}", faults[0].error);
        assert!(rotation_y(&scene, good) > 0.0, "the other script keeps running");
        host.update(&mut scene, 1.0, 0.0, &input);
        assert!(host.take_faults().is_empty(), "a stopped script does not run again");
    }
}

#[test]
fn a_layout_the_sdk_writes_is_one_the_host_reads() {
    use bayleaf_scene::inspector::InspectorItem;
    use bayleaf_script_sdk::{Is, Layout, Property};
    const LAYOUT: &[Layout] = &[
        Layout::foldout(
            "Movement",
            &[
                Layout::property("speed").label("Top speed").slider(0.0, 20.0).overridable().hint("Units a second"),
                Layout::property("boost").when("mode", Is::Whole(1)),
            ],
        ),
        Layout::property("mode").choices(&["Walk", "Run"]),
        Layout::button("Jump now", "jump"),
        Layout::warning("Careful \"here\""),
    ];
    let text =
        bayleaf_script_sdk::describe(&[Property::Number("speed", 3.0), Property::Number("boost", 1.0), Property::Whole("mode", 0)], "", LAYOUT, &[], false);
    let bytes = text.as_bytes();
    let wat = format!(
        r#"(module (memory (export "memory") 1) (data (i32.const 0) "{}")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_describe") (result i64) i64.const {}))"#,
        bytes.iter().map(|b| format!("\\{b:02x}")).collect::<String>(),
        bytes.len()
    );
    let described = super::test_host().describe_all("layout.wasm", &wat::parse_str(wat).unwrap()).unwrap();
    assert_eq!(described.inspector.len(), 4, "{:?}", described.inspector);
    let InspectorItem::Group { closed: true, items, .. } = &described.inspector[0] else { panic!("a foldout first: {:?}", described.inspector) };
    let InspectorItem::Property(speed) = &items[0] else { panic!("{items:?}") };
    assert_eq!((speed.label.as_deref(), speed.range, speed.slider), (Some("Top speed"), Some((0.0, 20.0)), true));
    assert!(speed.overridable, "typing may go past the slider");
    assert!(matches!(&described.inspector[2], InspectorItem::Button { message, .. } if message == "jump"));
    assert!(matches!(&described.inspector[3], InspectorItem::Note { warning: true, text, .. } if text == "Careful \"here\""));
}

#[test]
fn a_layout_that_does_not_fit_the_properties_stops_the_module_loading() {
    let text = r#"{"properties": [["speed", 1.0]], "inspector": [{"property": "speed", "choices": ["a"]}]}"#;
    let wat = format!(
        r#"(module (memory (export "memory") 1) (data (i32.const 0) "{}")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_describe") (result i64) i64.const {}))"#,
        text.replace('"', "\\\""),
        text.len()
    );
    let error = super::test_host().describe_all("bad.wasm", &wat::parse_str(wat).unwrap()).unwrap_err();
    assert!(error.to_string().contains("inspector") && error.to_string().contains("choices"), "{error}");
}

#[test]
fn a_message_sent_to_one_object_reaches_only_its_scripts() {
    let name = r#"(import "bayleaf" "message_name" (func $name (param i32 i32) (result i32)))"#;
    let listens = r#"(func (export "bayleaf_message") (param f32) (call $log (i32.const 400) (call $name (i32.const 400) (i32.const 32))))"#;
    let text = format!(r#"(module {IMPORTS} {name} (memory (export "memory") 1) (func (export "bayleaf_abi") (result i32) i32.const 1) {listens})"#);
    let bytes = wat::parse_str(text).unwrap();
    let (mut scene, first, script) = setup(&[]);
    let second = scene.create_object(None, "Second").unwrap();
    let mut host = super::test_host();
    load(&mut host, &mut scene, first, &script, &bytes).unwrap();
    load(&mut host, &mut scene, second, &script, &bytes).unwrap();
    host.send(&mut scene, second, "jump", 0.0, 0.0, &Arc::new(Input::default()));
    let logs = host.take_logs();
    assert_eq!(logs.iter().map(|l| (l.object, l.text.as_str())).collect::<Vec<_>>(), [(second, "jump")]);
}

#[test]
fn a_list_used_as_a_map_or_grown_past_its_limit_stops_the_script_with_a_reason() {
    let input = Arc::new(Input::default());
    // A number at 0 (a 16-byte value as event_send lists them); "speed" names the list.
    let imports = r#"
        (import "bayleaf" "list_put" (func $list_put (param i32 i32 i32 i32 i32) (result i32)))
        (import "bayleaf" "map_count" (func $map_count (param i32 i32) (result i32)))
        (import "bayleaf" "list_len" (func $list_len (param i32 i32) (result i32)))"#;
    let put = "(drop (call $list_put (i32.const 100) (i32.const 5) (i32.const 0) (i32.const 0) (i32.const 0)))";
    let as_map = format!(r#"(func (export "bayleaf_update") (param f32) {put} (drop (call $map_count (i32.const 100) (i32.const 5))))"#);
    let grow = format!(
        r#"(func (export "bayleaf_update") (param f32) (loop $more {put} (br_if $more (i32.le_u (call $list_len (i32.const 100) (i32.const 5)) (i32.const {})))))"#,
        crate::MAX_COLLECTION_ITEMS
    );
    for (body, expected) in [(as_map, "is a list"), (grow, "at most")] {
        let (mut scene, id, script) = setup(&[]);
        let mut host = super::test_host();
        let text = format!(
            r#"(module {IMPORTS} {imports}
                (memory (export "memory") 1)
                (data (i32.const 100) "speed")
                (func (export "bayleaf_abi") (result i32) i32.const 1)
                {body})"#
        );
        load(&mut host, &mut scene, id, &script, &wat::parse_str(text).unwrap()).unwrap();
        host.update(&mut scene, 0.1, 0.0, &input);
        let faults = host.take_faults();
        assert_eq!(faults.len(), 1, "{body}");
        assert!(faults[0].error.to_string().contains(expected), "{} does not mention {expected}", faults[0].error);
    }
}

#[test]
fn a_script_finds_an_object_by_the_name_it_has_now_after_the_scene_changes_between_steps() {
    let input = Arc::new(Input::default());
    let (mut scene, id, script) = setup(&[]);
    // Logs "found" while an object named Door is in the scene.
    let text = format!(
        r#"(module {IMPORTS}
            (import "bayleaf" "find" (func $find (param i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "Door")
            (data (i32.const 120) "found")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param f32)
              (if (call $find (i32.const 100) (i32.const 4)) (then (call $log (i32.const 120) (i32.const 5))))))"#
    );
    let mut host = super::test_host();
    load(&mut host, &mut scene, id, &script, &wat::parse_str(text).unwrap()).unwrap();
    host.update(&mut scene, 0.1, 0.0, &input);
    assert!(host.take_logs().is_empty(), "no Door yet");
    let door = scene.create_object(None, "Gate").unwrap();
    host.update(&mut scene, 0.1, 0.1, &input);
    assert!(host.take_logs().is_empty(), "a Gate is no Door");
    scene.set(door, bayleaf_scene::components::Name("Door".to_owned())).unwrap();
    host.update(&mut scene, 0.1, 0.2, &input);
    assert_eq!(host.take_logs().len(), 1, "renamed, it is found the next step");
    scene.delete_object(door).unwrap();
    host.update(&mut scene, 0.1, 0.3, &input);
    assert!(host.take_logs().is_empty(), "and not once it is gone");
    assert!(host.take_faults().is_empty());
}

/// A module that runs many objects: each step one `bayleaf_update_all` turns every object it runs
/// by one degree and logs "all" once, for the object selected first.
fn batched_turner(trap_on_second_step: bool) -> Vec<u8> {
    let trap = if trap_on_second_step { "(if (i32.eq (global.get $steps) (i32.const 2)) (then unreachable))" } else { "" };
    let text = format!(
        r#"(module {IMPORTS}
            (import "bayleaf" "slot_select" (func $select (param i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 120) "all")
            (global $n (mut i32) (i32.const 0))
            (global $steps (mut i32) (i32.const 0))
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_attach") (param $slot i32)
              (if (i32.ge_u (local.get $slot) (global.get $n)) (then (global.set $n (i32.add (local.get $slot) (i32.const 1))))))
            (func (export "bayleaf_detach") (param $slot i32))
            (func (export "bayleaf_update_all") (param $dt f32) (local $k i32) (local $logged i32)
              (global.set $steps (i32.add (global.get $steps) (i32.const 1)))
              (block $done (loop $next
                (br_if $done (i32.ge_u (local.get $k) (global.get $n)))
                (if (call $select (local.get $k))
                  (then
                    {trap}
                    (if (i32.eqz (local.get $logged)) (then (call $log (i32.const 120) (i32.const 3)) (local.set $logged (i32.const 1))))
                    (call $get (i32.const 0))
                    (f32.store (i32.const 16) (f32.add (f32.load (i32.const 16)) (f32.const 1)))
                    (call $set (i32.const 0))))
                (local.set $k (i32.add (local.get $k) (i32.const 1)))
                (br $next)))))"#
    );
    wat::parse_str(text).unwrap()
}

#[test]
fn a_module_that_runs_many_objects_runs_them_all_in_one_call_per_step() {
    let input = Arc::new(Input::default());
    let (mut scene, first, script) = setup(&[]);
    let others: Vec<StableId> = (0..2).map(|i| scene.create_object(None, &format!("Other {i}")).unwrap()).collect();
    let mut host = super::test_host();
    let bytes = batched_turner(false);
    for id in std::iter::once(first).chain(others.iter().copied()) {
        load(&mut host, &mut scene, id, &script, &bytes).unwrap();
    }
    host.update(&mut scene, 0.1, 0.0, &input);
    assert_eq!(host.take_logs().len(), 1, "one call for all three objects");
    for id in std::iter::once(first).chain(others.iter().copied()) {
        assert!((rotation_y(&scene, id) - 1.0).abs() < 1e-6, "each object turned once");
    }
    // An object that goes stops; the others go on in the same call.
    scene.delete_object(others[0]).unwrap();
    host.update(&mut scene, 0.1, 0.1, &input);
    assert_eq!(host.take_logs().len(), 1);
    assert!((rotation_y(&scene, first) - 2.0).abs() < 1e-6 && (rotation_y(&scene, others[1]) - 2.0).abs() < 1e-6);
    assert_eq!(host.running(), 2);
    assert!(host.take_faults().is_empty());
}

#[test]
fn a_scene_loads_each_file_s_objects_into_that_file_s_module_even_when_two_files_are_alike() {
    // Two files with the same bytes, two objects on each.
    let dir = std::env::temp_dir().join(format!("bayleaf-script-alike-{}-{}", std::process::id(), module_path!().replace("::", "-")));
    std::fs::create_dir_all(&dir).unwrap();
    let bytes = batched_turner(false);
    let mut scene = Scene::new();
    let mut objects = Vec::new();
    for file in ["one.wasm", "two.wasm"] {
        std::fs::write(dir.join(file), &bytes).unwrap();
        for n in 0..2 {
            let id = scene.create_object(None, &format!("{file} {n}")).unwrap();
            scene.set(id, Scripts(vec![ScriptRef { module: file.into(), properties: BTreeMap::new() }])).unwrap();
            objects.push(id);
        }
    }
    let mut host = super::test_host();
    let input = Arc::new(Input::default());
    host.load_scene(&mut scene, &dir, 0.0, &input);
    assert!(host.take_faults().is_empty());
    assert_eq!(host.len(), 4);
    host.update(&mut scene, 0.1, 0.0, &input);
    assert_eq!(host.take_logs().len(), 2, "one call per file, not one for both and not one per object");
    for id in &objects {
        assert!((rotation_y(&scene, *id) - 1.0).abs() < 1e-6, "each object turned once");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_error_in_a_module_that_runs_many_objects_stops_them_all_with_one_fault() {
    let input = Arc::new(Input::default());
    let (mut scene, first, script) = setup(&[]);
    let other = scene.create_object(None, "Other").unwrap();
    let mut host = super::test_host();
    let bytes = batched_turner(true);
    load(&mut host, &mut scene, first, &script, &bytes).unwrap();
    load(&mut host, &mut scene, other, &script, &bytes).unwrap();
    host.update(&mut scene, 0.1, 0.0, &input);
    host.update(&mut scene, 0.1, 0.1, &input);
    let faults = host.take_faults();
    assert_eq!(faults.len(), 1, "one fault for the module");
    assert_eq!(faults[0].object, first, "on the object whose update it was in");
    assert!(faults[0].error.to_string().contains("1 other"), "{}", faults[0].error);
    assert_eq!(host.running(), 0, "and every object it runs stops");
    host.update(&mut scene, 0.1, 0.2, &input);
    assert!((rotation_y(&scene, other) - 1.0).abs() < 1e-6, "a stopped module does not run again");
}

#[test]
fn a_module_that_runs_many_objects_moves_them_all_through_one_frame() {
    let input = Arc::new(Input::default());
    let (mut scene, first, script) = setup(&[]);
    let other = scene.create_object(None, "Other").unwrap();
    // Reads every object's entry, turns each running one by 2 degrees, marks it changed, hands
    // the frame back: no call per object.
    let text = format!(
        r#"(module {IMPORTS}
            (import "bayleaf" "frame_get" (func $frame_get (param i32 i32) (result i32)))
            (import "bayleaf" "frame_set" (func $frame_set (param i32 i32)))
            (memory (export "memory") 1)
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_attach") (param i32))
            (func (export "bayleaf_detach") (param i32))
            (func (export "bayleaf_update_all") (param $dt f32) (local $n i32) (local $k i32) (local $at i32)
              (local.set $n (call $frame_get (i32.const 4096) (i32.const 16)))
              (block $done (loop $next
                (br_if $done (i32.ge_u (local.get $k) (local.get $n)))
                (local.set $at (i32.add (i32.const 4096) (i32.mul (local.get $k) (i32.const 64))))
                (if (i32.and (i32.load offset=36 (local.get $at)) (i32.const 1))
                  (then
                    (f32.store offset=16 (local.get $at) (f32.add (f32.load offset=16 (local.get $at)) (f32.const 2)))
                    (i32.store offset=36 (local.get $at) (i32.or (i32.load offset=36 (local.get $at)) (i32.const 4)))))
                (local.set $k (i32.add (local.get $k) (i32.const 1)))
                (br $next)))
              (call $frame_set (i32.const 4096) (local.get $n))))"#
    );
    let bytes = wat::parse_str(text).unwrap();
    let mut host = super::test_host();
    load(&mut host, &mut scene, first, &script, &bytes).unwrap();
    load(&mut host, &mut scene, other, &script, &bytes).unwrap();
    host.update(&mut scene, 0.1, 0.0, &input);
    host.update(&mut scene, 0.1, 0.1, &input);
    assert!(host.take_faults().is_empty());
    for id in [first, other] {
        assert!((rotation_y(&scene, id) - 4.0).abs() < 1e-6, "each object turned through the frame, twice: {}", rotation_y(&scene, id));
    }
}

#[test]
fn a_frame_given_back_with_a_number_that_is_not_finite_stops_the_module_and_moves_nothing() {
    let input = Arc::new(Input::default());
    let (mut scene, first, script) = setup(&[]);
    let other = scene.create_object(None, "Other").unwrap();
    // Turns the first object by 2 degrees and sets the second's to not-a-number, both marked
    // changed, and hands the frame back.
    let text = format!(
        r#"(module {IMPORTS}
            (import "bayleaf" "frame_get" (func $frame_get (param i32 i32) (result i32)))
            (import "bayleaf" "frame_set" (func $frame_set (param i32 i32)))
            (memory (export "memory") 1)
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_attach") (param i32))
            (func (export "bayleaf_detach") (param i32))
            (func (export "bayleaf_update_all") (param $dt f32) (local $n i32)
              (local.set $n (call $frame_get (i32.const 4096) (i32.const 16)))
              (f32.store offset=16 (i32.const 4096) (f32.const 2))
              (i32.store offset=36 (i32.const 4096) (i32.or (i32.load offset=36 (i32.const 4096)) (i32.const 4)))
              (f32.store offset=16 (i32.const 4160) (f32.div (f32.const 0) (f32.const 0)))
              (i32.store offset=36 (i32.const 4160) (i32.or (i32.load offset=36 (i32.const 4160)) (i32.const 4)))
              (call $frame_set (i32.const 4096) (local.get $n))))"#
    );
    let bytes = wat::parse_str(text).unwrap();
    let mut host = super::test_host();
    load(&mut host, &mut scene, first, &script, &bytes).unwrap();
    load(&mut host, &mut scene, other, &script, &bytes).unwrap();
    host.update(&mut scene, 0.1, 0.0, &input);
    let faults = host.take_faults();
    assert_eq!(faults.len(), 1, "{faults:?}");
    assert!(faults[0].error.to_string().contains("finite"), "{}", faults[0].error);
    assert_eq!(host.running(), 0, "the module stops, with every object it runs");
    for id in [first, other] {
        assert_eq!(rotation_y(&scene, id), 0.0, "nothing of that frame is applied");
    }
}

#[test]
fn a_frame_names_each_object_by_its_handle_and_the_stamp_changes_with_the_structure() {
    let input = Arc::new(Input::default());
    let (mut scene, first, script) = setup(&[]);
    let other = scene.create_object(None, "Other").unwrap();
    // Logs the name of each entry's handle (the word of flags without its low four bits), then
    // "same" or "changed" for the world's stamp against the step before.
    let text = format!(
        r#"(module {IMPORTS}
            (import "bayleaf" "frame_get" (func $frame_get (param i32 i32) (result i32)))
            (import "bayleaf" "world_stamp" (func $stamp (result i64)))
            (import "bayleaf" "name_of" (func $name_of (param i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 16) "samechanged")
            (global $before (mut i64) (i64.const 0))
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_attach") (param i32))
            (func (export "bayleaf_detach") (param i32))
            (func (export "bayleaf_update_all") (param $dt f32) (local $n i32) (local $k i32)
              (local.set $n (call $frame_get (i32.const 4096) (i32.const 16)))
              (block $done (loop $next
                (br_if $done (i32.ge_u (local.get $k) (local.get $n)))
                (call $log (i32.const 256)
                  (call $name_of
                    (i32.shr_u (i32.load offset=36 (i32.add (i32.const 4096) (i32.mul (local.get $k) (i32.const 64)))) (i32.const 4))
                    (i32.const 256) (i32.const 64)))
                (local.set $k (i32.add (local.get $k) (i32.const 1)))
                (br $next)))
              (if (i64.eq (call $stamp) (global.get $before))
                (then (call $log (i32.const 16) (i32.const 4)))
                (else (call $log (i32.const 20) (i32.const 7))))
              (global.set $before (call $stamp))))"#
    );
    let bytes = wat::parse_str(text).unwrap();
    let mut host = super::test_host();
    load(&mut host, &mut scene, first, &script, &bytes).unwrap();
    load(&mut host, &mut scene, other, &script, &bytes).unwrap();
    let mut step = |scene: &mut Scene| -> Vec<String> {
        host.update(scene, 0.1, 0.0, &input);
        host.take_logs().into_iter().map(|l| l.text).collect()
    };
    let _ = step(&mut scene);
    assert_eq!(step(&mut scene).last().map(String::as_str), Some("same"), "nothing came or went");
    // A new object before the others: every handle moves, and the stamp says so.
    let new = scene.create_object(None, "New").unwrap();
    scene.reparent(new, None, Some(0)).unwrap();
    let logs = step(&mut scene);
    assert_eq!(logs.last().map(String::as_str), Some("changed"));
    assert!(logs.contains(&"Scripted".to_owned()) && logs.contains(&"Other".to_owned()), "each entry's handle still names its own object: {logs:?}");
}

#[test]
fn a_frame_tells_an_object_once_that_another_script_set_its_property() {
    let input = Arc::new(Input::default());
    let (mut scene, first, script) = setup(&[("speed", 1.0)]);
    let other = scene.create_object(None, "Other").unwrap();
    let setter = scene.create_object(None, "Setter").unwrap();
    // Reads the frame only (never selects an object) and logs "told" for each entry whose flags say
    // its properties changed.
    let reader = format!(
        r#"(module {IMPORTS}
            (import "bayleaf" "frame_get" (func $frame_get (param i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 16) "told")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_attach") (param i32))
            (func (export "bayleaf_detach") (param i32))
            (func (export "bayleaf_update_all") (param $dt f32) (local $n i32) (local $k i32)
              (local.set $n (call $frame_get (i32.const 4096) (i32.const 16)))
              (block $done (loop $next
                (br_if $done (i32.ge_u (local.get $k) (local.get $n)))
                (if (i32.and (i32.load offset=36 (i32.add (i32.const 4096) (i32.mul (local.get $k) (i32.const 64)))) (i32.const 2))
                  (then (call $log (i32.const 16) (i32.const 4))))
                (local.set $k (i32.add (local.get $k) (i32.const 1)))
                (br $next)))))"#
    );
    // In its first update, sets `speed` of the script `test` on the object named Other.
    let writer = format!(
        r#"(module {IMPORTS}
            (import "bayleaf" "find" (func $find (param i32 i32) (result i32)))
            (import "bayleaf" "component_set" (func $component_set (param i32 i32 i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 16) "Othertestspeed")
            (global $done (mut i32) (i32.const 0))
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_update") (param $dt f32)
              (if (i32.eqz (global.get $done))
                (then
                  (global.set $done (i32.const 1))
                  (f32.store (i32.const 64) (f32.const 5))
                  (drop (call $component_set (call $find (i32.const 16) (i32.const 5)) (i32.const 21) (i32.const 4) (i32.const 25) (i32.const 5) (i32.const 64)))))))"#
    );
    let mut host = super::test_host();
    let reader = wat::parse_str(reader).unwrap();
    load(&mut host, &mut scene, first, &script, &reader).unwrap();
    load(&mut host, &mut scene, other, &script, &reader).unwrap();
    let none = ScriptRef { module: "setter.wasm".into(), properties: BTreeMap::new() };
    host.load_bytes(setter, 0, Path::new("setter.wasm"), None, &wat::parse_str(writer).unwrap(), &none, &mut scene, 0.0, &input).unwrap();
    let mut step = |scene: &mut Scene| -> Vec<String> {
        host.update(scene, 0.1, 0.0, &input);
        host.take_logs().into_iter().map(|l| l.text).collect()
    };
    assert!(step(&mut scene).is_empty(), "nothing set before the step");
    assert_eq!(step(&mut scene), ["told"], "the one object whose property was set, in the next frame");
    assert!(step(&mut scene).is_empty(), "told once");
    assert!(host.take_faults().is_empty());
}

#[test]
fn an_error_in_an_update_of_all_is_reported_on_the_object_the_frame_marks() {
    let input = Arc::new(Input::default());
    let (mut scene, first, script) = setup(&[]);
    let other = scene.create_object(None, "Other").unwrap();
    // Marks the second object as being updated, then stops, without selecting it at the host.
    let text = format!(
        r#"(module {IMPORTS}
            (import "bayleaf" "frame_get" (func $frame_get (param i32 i32) (result i32)))
            (memory (export "memory") 1)
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_attach") (param i32))
            (func (export "bayleaf_detach") (param i32))
            (func (export "bayleaf_update_all") (param $dt f32)
              (drop (call $frame_get (i32.const 4096) (i32.const 16)))
              (i32.store offset=36 (i32.const 4160) (i32.or (i32.load offset=36 (i32.const 4160)) (i32.const 8)))
              unreachable))"#
    );
    let bytes = wat::parse_str(text).unwrap();
    let mut host = super::test_host();
    load(&mut host, &mut scene, first, &script, &bytes).unwrap();
    load(&mut host, &mut scene, other, &script, &bytes).unwrap();
    host.update(&mut scene, 0.1, 0.0, &input);
    let faults = host.take_faults();
    assert_eq!(faults.len(), 1);
    assert_eq!(faults[0].object, other, "the object being updated, not the one selected last");
}

/// The data files a test plays with: `data/goblin.bdata` with a number, a list, a map and a text.
fn goblin_data() -> std::collections::HashMap<String, crate::DataValues> {
    use bayleaf_scene::components::PropertyShape;
    let mut values = crate::DataValues::new();
    values.insert("hp".to_owned(), (PropertyType::Number, PropertyShape::Single, PropertyValue::Number(40.0)));
    values.insert(
        "waves".to_owned(),
        (PropertyType::WholeNumber, PropertyShape::List, PropertyValue::List { list: vec![PropertyValue::Number(3.0), PropertyValue::Number(7.0)] }),
    );
    let drops = BTreeMap::from([("gold".to_owned(), PropertyValue::Number(5.0))]);
    values.insert("drops".to_owned(), (PropertyType::Number, PropertyShape::Map(PropertyType::Text), PropertyValue::Map { map: drops }));
    values.insert("name".to_owned(), (PropertyType::Text, PropertyShape::Single, PropertyValue::Text("Gob".to_owned())));
    std::collections::HashMap::from([("data/goblin.bdata".to_owned(), values)])
}

#[test]
fn scripts_read_data_files_fields_lists_and_maps_and_nothing_from_files_that_are_not_there() {
    let text = r#"(module
        (import "bayleaf" "transform_get" (func $get (param i32)))
        (import "bayleaf" "transform_set" (func $set (param i32)))
        (import "bayleaf" "data_get" (func $dget (param i32 i32 i32 i32 i32) (result i32)))
        (import "bayleaf" "data_text" (func $dtext (param i32 i32 i32 i32 i32 i32) (result i32)))
        (import "bayleaf" "data_len" (func $dlen (param i32 i32 i32 i32) (result i32)))
        (import "bayleaf" "data_item" (func $ditem (param i32 i32 i32 i32 i32 i32) (result i32)))
        (import "bayleaf" "data_entry" (func $dentry (param i32 i32 i32 i32 i32 i32 i32) (result i32)))
        (memory (export "memory") 1)
        (data (i32.const 200) "data/goblin.bdata")
        (data (i32.const 220) "data\5cother.bdata")
        (data (i32.const 240) "hp")
        (data (i32.const 250) "waves")
        (data (i32.const 260) "drops")
        (data (i32.const 270) "gold")
        (data (i32.const 280) "name")
        (func (export "bayleaf_abi") (result i32) i32.const 1)
        (func (export "bayleaf_update") (param $dt f32)
          (call $get (i32.const 0))
          (drop (call $dget (i32.const 200) (i32.const 17) (i32.const 240) (i32.const 2) (i32.const 64)))
          (f32.store (i32.const 0) (f32.load (i32.const 64)))
          (f32.store (i32.const 4) (f32.convert_i32_s (call $dlen (i32.const 200) (i32.const 17) (i32.const 250) (i32.const 5))))
          (drop (call $ditem (i32.const 200) (i32.const 17) (i32.const 250) (i32.const 5) (i32.const 1) (i32.const 64)))
          (f32.store (i32.const 8) (f32.load (i32.const 64)))
          (drop (call $dentry (i32.const 200) (i32.const 17) (i32.const 260) (i32.const 5) (i32.const 270) (i32.const 4) (i32.const 64)))
          (f32.store (i32.const 12) (f32.load (i32.const 64)))
          (f32.store (i32.const 16) (f32.convert_i32_s (call $dtext (i32.const 200) (i32.const 17) (i32.const 280) (i32.const 4) (i32.const 0) (i32.const 0))))
          ;; A file the project lacks: nothing found, and the length reads -1.
          (f32.store (i32.const 20) (f32.convert_i32_s
            (i32.add (call $dget (i32.const 220) (i32.const 16) (i32.const 240) (i32.const 2) (i32.const 64))
                     (call $dlen (i32.const 220) (i32.const 16) (i32.const 250) (i32.const 5)))))
          (call $set (i32.const 0))))"#;
    let bytes = wat::parse_str(text).unwrap();
    let (mut scene, id, script) = setup(&[]);
    let mut host = super::test_host();
    host.set_data(goblin_data());
    load(&mut host, &mut scene, id, &script, &bytes).unwrap();
    host.update(&mut scene, 0.1, 1.0, &Arc::new(Input::default()));
    assert!(host.take_faults().is_empty());
    let t = scene.get::<Transform>(id).unwrap();
    assert_eq!(t.position, [40.0, 2.0, 7.0], "a number, a list's length and its second item");
    assert_eq!(&t.rotation, &[5.0, 3.0, -1.0], "a map's value by key, a text's length, and a file that is not there");
}

/// Moves the object one unit along X each step.
const MOVE_X: &str = r#"
  (func (export "bayleaf_update") (param $dt f32)
    (call $get (i32.const 0))
    (f32.store (i32.const 0) (f32.add (f32.load (i32.const 0)) (f32.const 1)))
    (call $set (i32.const 0)))"#;

#[test]
fn updates_in_stages_give_what_updates_in_turn_give() {
    // 64 objects, each with two scripts: one turns it, one moves it, and the second reads what the
    // first set this step.
    let run = |staged: bool| {
        let mut scene = Scene::new();
        let mut host = super::test_host();
        host.set_parallel(staged);
        let mut ids = Vec::new();
        for n in 0..64 {
            let id = scene.create_object(None, &format!("Object {n}")).unwrap();
            let script = ScriptRef { module: "test.wasm".into(), properties: [("speed".to_owned(), PropertyValue::Number(f64::from(n)))].into() };
            load_at(&mut host, &mut scene, id, 0, &script, &module(1, ROTATE)).unwrap();
            load_at(&mut host, &mut scene, id, 1, &script, &module(1, MOVE_X)).unwrap();
            ids.push(id);
        }
        let input = Arc::new(Input::default());
        for _ in 0..10 {
            host.update(&mut scene, 0.1, 0.0, &input);
        }
        assert!(host.take_faults().is_empty());
        ids.iter().map(|id| scene.get::<Transform>(*id).cloned().unwrap()).collect::<Vec<_>>()
    };
    let in_turn = run(false);
    assert!(in_turn.iter().all(|t| t.position[0] > 9.0), "the second script of each object moved it");
    assert!(in_turn.iter().skip(1).all(|t| t.rotation[1] > 0.0), "and kept the turn the first one set");
    assert_eq!(run(true), in_turn, "the same, whether the updates run in turn or in stages");
}

#[test]
fn rays_and_searches_in_stages_find_what_they_find_in_turn() {
    // Many scripts ask at once, the first of them making the tree of colliders, as the scene changes.
    let run = |staged: bool| {
        let mut dice = Dice(11);
        let mut scene = Scene::new();
        let mut host = super::test_host();
        host.set_parallel(staged);
        let probes: Vec<StableId> = (0..64u128).map(|i| scene.create_object_as(StableId::from_u128(i + 1), None, &format!("Probe {i}")).unwrap()).collect();
        for id in &probes {
            let script = ScriptRef { module: "test.wasm".into(), properties: BTreeMap::new() };
            load(&mut host, &mut scene, *id, &script, &wat::parse_str(PROBE).unwrap()).unwrap();
        }
        let boxes: Vec<StableId> = (0..40).map(|i| box_at(&mut scene, None, &format!("Box {i}"), 2.0 * f64::from(i))).collect();
        let mut seen = Vec::new();
        for _ in 0..12 {
            for id in &boxes {
                if dice.roll(8) > 0 {
                    continue;
                }
                scene.set(*id, Transform { position: [dice.roll(60) as f64, dice.roll(2) as f64, 0.0], ..Transform::default() }).unwrap();
                scene.set_active(*id, dice.roll(4) > 0).unwrap();
            }
            host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
            seen.extend(probes.iter().map(|id| probe_answers(&scene, *id)));
        }
        assert!(host.take_faults().is_empty());
        seen
    };
    let in_turn = run(false);
    assert!(in_turn.iter().any(|a| a[0] > 0.0) && in_turn.iter().any(|a| a[1] != in_turn[0][1]), "rays meet boxes, not always the same");
    assert_eq!(run(true), in_turn);
}

/// A module that keeps `n` = 1 in the game's state, or reads `n` into its object's X; the reader
/// may ask to run alone.
fn state_module(write: bool, alone: bool) -> Vec<u8> {
    let description = r#"{"properties": [], "alone": true}"#;
    let describe = if alone {
        format!(
            r#"(data (i32.const 400) "{}")
               (func (export "bayleaf_describe") (result i64) (i64.or (i64.shl (i64.const 400) (i64.const 32)) (i64.const {})))"#,
            description.replace('"', "\\\""),
            description.len()
        )
    } else {
        String::new()
    };
    let update = if write {
        r#"(func (export "bayleaf_update") (param $dt f32)
             (drop (call $state_set (i32.const 0) (i32.const 0) (i32.const 200) (i32.const 1) (f64.const 1))))"#
    } else {
        r#"(func (export "bayleaf_update") (param $dt f32)
             (drop (call $state_get (i32.const 0) (i32.const 0) (i32.const 200) (i32.const 1) (i32.const 300)))
             (call $get (i32.const 0))
             (f32.store (i32.const 0) (f32.demote_f64 (f64.load (i32.const 300))))
             (call $set (i32.const 0)))"#
    };
    let text = format!(
        r#"(module
            (import "bayleaf" "transform_get" (func $get (param i32)))
            (import "bayleaf" "transform_set" (func $set (param i32)))
            (import "bayleaf" "state_get" (func $state_get (param i32 i32 i32 i32 i32) (result i32)))
            (import "bayleaf" "state_set" (func $state_set (param i32 i32 i32 i32 f64) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 200) "n")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            {describe}
            {update})"#
    );
    wat::parse_str(text).unwrap()
}

#[test]
fn in_stages_a_script_reads_the_state_as_the_step_began_unless_it_runs_alone() {
    // The writer loads first, so in turn the reader sees its write in the same step.
    let read_after_one_step = |staged: bool, alone: bool| {
        let mut scene = Scene::new();
        let mut host = super::test_host();
        host.set_parallel(staged);
        let script = ScriptRef { module: "test.wasm".into(), properties: BTreeMap::new() };
        let writer = scene.create_object(None, "Writer").unwrap();
        load(&mut host, &mut scene, writer, &script, &state_module(true, false)).unwrap();
        let reader = scene.create_object(None, "Reader").unwrap();
        load(&mut host, &mut scene, reader, &script, &state_module(false, alone)).unwrap();
        host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
        assert!(host.take_faults().is_empty());
        assert_eq!(host.state().get(crate::Scope::Game, "n"), Some(1.0), "the write lands by the step's end either way");
        scene.get::<Transform>(reader).unwrap().position[0]
    };
    assert_eq!(read_after_one_step(false, false), 1.0, "in turn, the reader sees the write before it");
    assert_eq!(read_after_one_step(true, false), 0.0, "in stages, the state as the step began");
    assert_eq!(read_after_one_step(true, true), 1.0, "alone, it runs after the stage before it");
}

#[test]
fn in_stages_a_module_that_runs_many_objects_is_split_by_object_with_the_same_results() {
    // Two modules that run many objects, both on every object: one turns it, the second moves it
    // and reads the turn the first set this step.
    let turner = batched_turner(false);
    let mover = wat::parse_str(batched_mover_text()).unwrap();
    let run = |staged: bool| {
        let mut scene = Scene::new();
        let mut host = super::test_host();
        host.set_parallel(staged);
        let script = ScriptRef { module: "test.wasm".into(), properties: BTreeMap::new() };
        let ids: Vec<StableId> = (0..64).map(|n| scene.create_object(None, &format!("Object {n}")).unwrap()).collect();
        for id in &ids {
            load_at(&mut host, &mut scene, *id, 0, &script, &turner).unwrap();
            load_at(&mut host, &mut scene, *id, 1, &script, &mover).unwrap();
        }
        let input = Arc::new(Input::default());
        host.update(&mut scene, 0.1, 0.0, &input);
        let calls = host.take_logs().len();
        for _ in 0..4 {
            host.update(&mut scene, 0.1, 0.0, &input);
        }
        assert!(host.take_faults().is_empty());
        (calls, ids.iter().map(|id| scene.get::<Transform>(*id).cloned().unwrap()).collect::<Vec<_>>())
    };
    let (in_turn_calls, in_turn) = run(false);
    let (staged_calls, staged) = run(true);
    assert_eq!(in_turn_calls, 2, "in turn, one call per module");
    assert!(staged_calls > 2, "in stages, each module's objects are split across calls: {staged_calls}");
    assert!(in_turn.iter().all(|t| (t.rotation[1] - 5.0).abs() < 1e-6 && (t.position[0] - 5.0).abs() < 1e-9), "turned and moved every step");
    assert_eq!(staged, in_turn, "the same, whether split or not");
}

/// The text of a module that runs many objects and moves each one unit along X a step, logging
/// "all" once per call.
fn batched_mover_text() -> String {
    format!(
        r#"(module {IMPORTS}
            (import "bayleaf" "slot_select" (func $select (param i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 120) "all")
            (global $n (mut i32) (i32.const 0))
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_attach") (param $slot i32)
              (if (i32.ge_u (local.get $slot) (global.get $n)) (then (global.set $n (i32.add (local.get $slot) (i32.const 1))))))
            (func (export "bayleaf_detach") (param $slot i32))
            (func (export "bayleaf_update_all") (param $dt f32) (local $k i32) (local $logged i32)
              (block $done (loop $next
                (br_if $done (i32.ge_u (local.get $k) (global.get $n)))
                (if (call $select (local.get $k))
                  (then
                    (if (i32.eqz (local.get $logged)) (then (call $log (i32.const 120) (i32.const 3)) (local.set $logged (i32.const 1))))
                    (call $get (i32.const 0))
                    (f32.store (i32.const 0) (f32.add (f32.load (i32.const 0)) (f32.const 1)))
                    (call $set (i32.const 0))))
                (local.set $k (i32.add (local.get $k) (i32.const 1)))
                (br $next)))))"#
    )
}

#[test]
fn scripts_ask_a_cutscene_to_play_pause_move_and_stop_and_read_whether_it_plays() {
    let text = r#"(module
        (import "bayleaf" "self_handle" (func $me (result i32)))
        (import "bayleaf" "transform_get" (func $get (param i32)))
        (import "bayleaf" "transform_set" (func $set (param i32)))
        (import "bayleaf" "cutscene_play" (func $play (param i32) (result i32)))
        (import "bayleaf" "cutscene_pause" (func $pause (param i32 i32) (result i32)))
        (import "bayleaf" "cutscene_seek" (func $seek (param i32 f32) (result i32)))
        (import "bayleaf" "cutscene_stop" (func $stop (param i32) (result i32)))
        (import "bayleaf" "cutscene_playing" (func $playing (param i32) (result i32)))
        (memory (export "memory") 1)
        (func (export "bayleaf_abi") (result i32) i32.const 1)
        (func (export "bayleaf_update") (param $dt f32)
          (drop (call $play (call $me)))
          (drop (call $pause (call $me) (i32.const 1)))
          (drop (call $seek (call $me) (f32.const 2.5)))
          (drop (call $stop (call $me)))
          ;; Whether it plays goes into x.
          (call $get (i32.const 0))
          (f32.store (i32.const 0) (f32.convert_i32_u (call $playing (call $me))))
          (call $set (i32.const 0)))
        (func (export "bayleaf_message") (param $value f32)
          (drop (call $seek (call $me) (f32.div (f32.const 0) (f32.const 0))))))"#;
    let bytes = wat::parse_str(text).unwrap();
    let (mut scene, director, script) = setup(&[]);
    let mut host = super::test_host();
    load(&mut host, &mut scene, director, &script, &bytes).unwrap();
    let input = Arc::new(Input::default());
    host.update(&mut scene, 0.1, 0.0, &input);
    use crate::CutsceneAction::{Pause, Play, Seek, Stop};
    let asked: Vec<crate::CutsceneAction> = host
        .take_requests()
        .into_iter()
        .filter_map(|r| match r {
            crate::Request::Cutscene { by, object, action } if by == director && object == director => Some(action),
            _ => None,
        })
        .collect();
    assert_eq!(asked, [Play, Pause(true), Seek(2.5), Stop], "each call is asked of the play loop, in order");
    assert_eq!(scene.get::<Transform>(director).unwrap().position[0], 0.0, "nothing plays yet");
    host.set_cutscenes([director]);
    host.update(&mut scene, 0.1, 0.0, &input);
    assert_eq!(scene.get::<Transform>(director).unwrap().position[0], 1.0, "the script reads that it plays");
    assert!(host.take_faults().is_empty());
    host.send(&mut scene, director, "skip", 0.0, 0.0, &input);
    assert!(!host.take_faults().is_empty(), "moving a cutscene to a moment that is not a number stops the script");
}

#[test]
fn scripts_read_fingers_and_gestures_ask_the_pad_to_vibrate_and_rebind_the_project_map() {
    let text = r#"(module
        (import "bayleaf" "transform_get" (func $get (param i32)))
        (import "bayleaf" "transform_set" (func $set (param i32)))
        (import "bayleaf" "touch_count" (func $touches (result i32)))
        (import "bayleaf" "touch_point" (func $touch (param i32 i32) (result i32)))
        (import "bayleaf" "gesture" (func $gesture (param i32) (result f32)))
        (import "bayleaf" "pad_vibrate" (func $vibrate (param f32 f32 f32) (result i32)))
        (import "bayleaf" "binding_listen" (func $listen (param i32 i32 i32) (result i32)))
        (import "bayleaf" "binding_get" (func $binding (param i32 i32 i32 i32 i32 i32) (result i32)))
        (memory (export "memory") 1)
        (data (i32.const 300) "Jump")
        (func (export "bayleaf_abi") (result i32) i32.const 1)
        (func (export "bayleaf_update") (param $dt f32)
          (call $get (i32.const 0))
          (f32.store (i32.const 0) (f32.convert_i32_s (call $touches)))
          (f32.store (i32.const 4) (f32.convert_i32_s (call $touch (i32.const 0) (i32.const 200))))
          (f32.store (i32.const 8) (call $gesture (i32.const 6)))
          (f32.store (i32.const 12) (f32.convert_i32_s (call $vibrate (f32.const 2) (f32.const -1) (f32.const 30))))
          (f32.store (i32.const 16) (f32.convert_i32_s (call $listen (i32.const 300) (i32.const 4) (i32.const 0))))
          (f32.store (i32.const 20) (f32.convert_i32_s (call $binding (i32.const 300) (i32.const 4) (i32.const -1) (i32.const 0) (i32.const 0) (i32.const 0))))
          (call $set (i32.const 0)))
        (func (export "bayleaf_message") (param $value f32)
          (drop (call $vibrate (f32.div (f32.const 0) (f32.const 0)) (f32.const 1) (f32.const 1)))))"#;
    let bytes = wat::parse_str(text).unwrap();
    let (mut scene, id, script) = setup(&[]);
    let mut host = super::test_host();
    load(&mut host, &mut scene, id, &script, &bytes).unwrap();
    let finger = crate::touch::Touch { id: 3, position: [0.5, -0.25] };
    let gestures = crate::touch::Gestures { pinch: 1.5, ..crate::touch::Gestures::default() };
    let touching = Arc::new(Input { touches: vec![finger], gestures, ..Input::default() });
    host.update(&mut scene, 0.1, 0.0, &touching);
    let placed = scene.get::<Transform>(id).unwrap().clone();
    assert_eq!(placed.position, [1.0, 3.0, 1.5], "one finger, its number, and the pinch");
    assert_eq!(placed.rotation, [-1.0, 0.0, -1.0], "no gamepad to vibrate, and no project Input Map to rebind");
    assert!(!host.take_requests().iter().any(|r| matches!(r, crate::Request::Vibrate { .. })));

    let maps = crate::actions::InputMaps::new(
        &[("Player".to_owned(), vec![("Jump".to_owned(), crate::actions::ActionKind::Trigger, vec!["key:Space".to_owned()])])],
        "",
    )
    .unwrap();
    host.with_input(|set| set.project = Some(crate::actions::InputState::new(Arc::new(maps))));
    let pad = Arc::new(Input { pad: Some(crate::Pad::default()), pad_vibrates: true, ..Input::default() });
    host.update(&mut scene, 0.1, 0.0, &pad);
    let placed = scene.get::<Transform>(id).unwrap().clone();
    assert_eq!(placed.rotation, [1.0, 1.0, 1.0], "asked to vibrate, listening, and Jump has one binding");
    let asked: Vec<(f32, f32, f32)> = host
        .take_requests()
        .into_iter()
        .filter_map(|r| match r {
            crate::Request::Vibrate { strong, weak, seconds, .. } => Some((strong, weak, seconds)),
            _ => None,
        })
        .collect();
    assert_eq!(asked, [(1.0, 0.0, crate::MAX_VIBRATION_SECONDS)], "each number kept in its range");
    assert_eq!(host.with_input(|set| set.project.as_ref().and_then(|s| s.listening().map(str::to_owned))), Some("Player/Jump".to_owned()));
    assert!(host.take_faults().is_empty());
    host.send(&mut scene, id, "shake", 0.0, 0.0, &pad);
    assert!(!host.take_faults().is_empty(), "a strength that is not a number stops the script");
}

#[test]
fn rebinding_reaches_the_object_s_own_input_map_before_the_project_s() {
    let text = r#"(module
        (import "bayleaf" "transform_get" (func $get (param i32)))
        (import "bayleaf" "transform_set" (func $set (param i32)))
        (import "bayleaf" "binding_listen" (func $listen (param i32 i32 i32) (result i32)))
        (import "bayleaf" "binding_listening" (func $listening (result i32)))
        (import "bayleaf" "binding_get" (func $binding (param i32 i32 i32 i32 i32 i32) (result i32)))
        (memory (export "memory") 1)
        (data (i32.const 300) "Jump")
        (func (export "bayleaf_abi") (result i32) i32.const 1)
        (func (export "bayleaf_update") (param $dt f32)
          (call $get (i32.const 0))
          (f32.store (i32.const 0) (f32.convert_i32_s (call $binding (i32.const 300) (i32.const 4) (i32.const -1) (i32.const 0) (i32.const 0) (i32.const 0))))
          (f32.store (i32.const 4) (f32.convert_i32_s (call $listen (i32.const 300) (i32.const 4) (i32.const 0))))
          (f32.store (i32.const 8) (f32.convert_i32_s (call $listening)))
          (call $set (i32.const 0))))"#;
    let bytes = wat::parse_str(text).unwrap();
    let (mut scene, id, script) = setup(&[]);
    let mut host = super::test_host();
    load(&mut host, &mut scene, id, &script, &bytes).unwrap();
    let map = |bindings: &[&str]| {
        let jump = ("Jump".to_owned(), crate::actions::ActionKind::Trigger, bindings.iter().map(|b| (*b).to_owned()).collect());
        crate::actions::InputState::new(Arc::new(crate::actions::InputMaps::new(&[("Player".to_owned(), vec![jump])], "").unwrap()))
    };
    host.with_input(|set| {
        set.project = Some(map(&["key:Space"]));
        set.objects.insert(id, map(&["key:J", "pad:South"]));
    });
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    let placed = scene.get::<Transform>(id).unwrap().clone();
    assert_eq!(placed.position, [2.0, 1.0, 1.0], "the object's own Jump, with its two bindings, listens");
    let listening =
        host.with_input(|set| (set.project.as_ref().and_then(|s| s.listening().map(str::to_owned)), set.objects[&id].listening().map(str::to_owned)));
    assert_eq!(listening, (None, Some("Player/Jump".to_owned())), "the project's map is left as it was");
    assert!(host.take_faults().is_empty());
}

/// A module that draws (see `crate::drawing`): a line and a label on every drawing, a point while
/// selected, a wire box in each update, and `lines` more lines on each drawing. On each drawing it
/// also tries to move its object and to set a property.
fn drawer(lines: u32) -> Vec<u8> {
    let json = r#"{\"properties\": [[\"speed\", 1.0]], \"draw\": true, \"drawSelected\": true}"#;
    let len = json.replace("\\\"", "\"").len();
    let text = format!(
        r#"(module
            (import "bayleaf" "transform_get" (func $get (param i32)))
            (import "bayleaf" "transform_set" (func $set (param i32)))
            (import "bayleaf" "property_set" (func $prop_set (param i32 i32 f32 f32 f32) (result i32)))
            (import "bayleaf" "draw" (func $draw (param i32 f32 f32 f32 f32 f32 f32 f32 f32 f32 f32 f32) (result i32)))
            (import "bayleaf" "draw_text" (func $text (param i32 i32 f32 f32 f32 f32 f32 f32 f32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "speed")
            (data (i32.const 120) "Here")
            (data (i32.const 400) "{json}")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_describe") (result i64) (i64.or (i64.shl (i64.const 400) (i64.const 32)) (i64.const {len})))
            (func (export "bayleaf_update") (param $dt f32)
              (drop (call $draw (i32.const 3) (f32.const 0) (f32.const 0) (f32.const 0) (f32.const 1) (f32.const 1) (f32.const 1) (f32.const 0)
                (f32.const 0) (f32.const 1) (f32.const 0) (f32.const 1))))
            (func (export "bayleaf_draw") (local $i i32)
              (call $get (i32.const 0))
              (f32.store (i32.const 0) (f32.const 50))
              (call $set (i32.const 0))
              (drop (call $prop_set (i32.const 100) (i32.const 5) (f32.const 9) (f32.const 0) (f32.const 0)))
              (drop (call $draw (i32.const 0) (f32.const 0) (f32.const 0) (f32.const 0) (f32.const 0) (f32.const 2) (f32.const 0) (f32.const 0)
                (f32.const 1) (f32.const 0) (f32.const 0) (f32.const 1)))
              (drop (call $text (i32.const 120) (i32.const 4) (f32.const 0) (f32.const 3) (f32.const 0) (f32.const 1) (f32.const 1) (f32.const 1) (f32.const 1)))
              (block $done (loop $more
                (br_if $done (i32.ge_u (local.get $i) (i32.const {lines})))
                (drop (call $draw (i32.const 0) (f32.const 0) (f32.const 0) (f32.const 0) (f32.const 1) (f32.const 0) (f32.const 0) (f32.const 0)
                  (f32.const 1) (f32.const 1) (f32.const 1) (f32.const 1)))
                (local.set $i (i32.add (local.get $i) (i32.const 1)))
                (br $more))))
            (func (export "bayleaf_draw_selected")
              (drop (call $draw (i32.const 6) (f32.const 0) (f32.const 1) (f32.const 0) (f32.const 0) (f32.const 0) (f32.const 0) (f32.const 0)
                (f32.const 1) (f32.const 1) (f32.const 0) (f32.const 1)))))"#
    );
    wat::parse_str(text).unwrap()
}

fn kinds(drawn: &[crate::drawing::Drawn]) -> Vec<&'static str> {
    use crate::drawing::Shape;
    drawn
        .iter()
        .map(|d| match d.shape {
            Shape::Line { .. } => "line",
            Shape::Point { .. } => "point",
            Shape::WireBox { .. } => "box",
            Shape::Text { .. } => "text",
            _ => "other",
        })
        .collect()
}

#[test]
fn scripts_draw_on_each_drawing_and_while_selected_and_change_nothing() {
    let (mut scene, id, script) = setup(&[]);
    let mut host = super::test_host();
    host.set_drawing(true);
    load(&mut host, &mut scene, id, &script, &drawer(0)).unwrap();
    let input = Arc::new(Input::default());
    let before = scene.to_doc();
    let drawn = host.draw(&scene, &[], 0.0, &input);
    assert_eq!(kinds(&drawn), ["line", "text"], "not selected: the drawing event only");
    assert!(drawn.iter().all(|d| d.object == id && d.index == 0));
    let drawn = host.draw(&scene, &[id], 0.0, &input);
    assert_eq!(kinds(&drawn), ["line", "text", "point"], "selected: both events");
    assert_eq!(scene.to_doc(), before, "the events moved nothing and set no property");
    host.update(&mut scene, 0.1, 0.0, &input);
    assert!(scene.get::<Transform>(id).unwrap().position[0] < 1.0, "a drawing's move does not happen at the next step either");
    let drawn = host.draw(&scene, &[], 0.0, &input);
    assert_eq!(kinds(&drawn), ["box", "line", "text"], "what the step drew shows with the drawing's shapes");
    assert!(host.take_faults().is_empty());
    host.set_drawing(false);
    assert!(host.draw(&scene, &[id], 0.0, &input).is_empty(), "drawings off draw nothing");
}

/// `draw`'s kind keeps the line style above its low 8 bits: a module built before styles (style 0)
/// draws as it did, and a style this host does not know draws in the default style, not a fault.
#[test]
fn a_draw_kind_s_upper_bits_choose_its_line_style_and_an_unknown_one_draws_as_before() {
    use crate::drawing::LineStyle;
    let json = r#"{\"draw\": true}"#;
    let len = json.replace("\\\"", "\"").len();
    let line = |kind: i32| {
        format!(
            "(drop (call $draw (i32.const {kind}) (f32.const 0) (f32.const 0) (f32.const 0) (f32.const 1) (f32.const 0) (f32.const 0) (f32.const 0) (f32.const 1) (f32.const 1) (f32.const 1) (f32.const 1)))"
        )
    };
    let calls: String = [0, 0x100, 0x200, 0x900 | 6].map(line).concat();
    let text = format!(
        r#"(module
            (import "bayleaf" "draw" (func $draw (param i32 f32 f32 f32 f32 f32 f32 f32 f32 f32 f32 f32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 400) "{json}")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func (export "bayleaf_describe") (result i64) (i64.or (i64.shl (i64.const 400) (i64.const 32)) (i64.const {len})))
            (func (export "bayleaf_draw") {calls}))"#
    );
    let (mut scene, id, script) = setup(&[]);
    let mut host = super::test_host();
    host.set_drawing(true);
    load(&mut host, &mut scene, id, &script, &wat::parse_str(text).unwrap()).unwrap();
    let drawn = host.draw(&scene, &[], 0.0, &Arc::new(Input::default()));
    assert!(host.take_faults().is_empty());
    let styles: Vec<LineStyle> = drawn.iter().map(|d| d.style).collect();
    assert_eq!(styles, [LineStyle::DashedWhenHidden, LineStyle::Solid, LineStyle::Dashed, LineStyle::DashedWhenHidden]);
    assert_eq!(kinds(&drawn), ["line", "line", "line", "point"], "the low bits still pick the shape");
}

#[test]
fn a_script_that_draws_past_the_limit_keeps_the_first_shapes_and_is_told_once() {
    let (mut scene, id, script) = setup(&[]);
    let mut host = super::test_host();
    host.set_drawing(true);
    let limit = crate::drawing::MAX_SHAPES as usize;
    load(&mut host, &mut scene, id, &script, &drawer(crate::drawing::MAX_SHAPES + 10)).unwrap();
    let input = Arc::new(Input::default());
    assert_eq!(host.draw(&scene, &[], 0.0, &input).len(), limit, "kept up to the limit");
    assert_eq!(host.take_draw_notices().len(), 1);
    assert_eq!(host.draw(&scene, &[], 0.0, &input).len(), limit, "counted again for each drawing");
    assert!(host.take_draw_notices().is_empty(), "told once");
    assert!(host.take_faults().is_empty());
}

#[test]
fn a_game_keeps_no_drawings_and_runs_no_drawing_events() {
    let (mut scene, id, script) = setup(&[]);
    let mut host = super::test_host();
    load(&mut host, &mut scene, id, &script, &drawer(0)).unwrap();
    let input = Arc::new(Input::default());
    host.update(&mut scene, 0.1, 0.0, &input);
    assert!(host.draw(&scene, &[id], 0.0, &input).is_empty());
    assert!(host.take_faults().is_empty());
}

/// A module whose `bayleaf_describe` gives `json`.
fn describing(json: &str) -> Vec<u8> {
    let quoted = json.replace('"', "\\\"");
    let len = json.len();
    module(
        1,
        &format!(
            r#"(data (i32.const 400) "{quoted}") (func (export "bayleaf_describe") (result i64) (i64.or (i64.shl (i64.const 400) (i64.const 32)) (i64.const {len})))"#
        ),
    )
}

#[test]
fn a_script_lists_the_functions_others_call_and_a_malformed_list_is_refused() {
    let host = super::test_host();
    let listed = r#"{"properties": [], "functions": [{"name": "hurt", "inputs": ["amount:number", "by:object"]}, {"name": "dig", "outputs": ["found:bool"], "invoke": false, "tree": true}]}"#;
    let described = host.describe_all("health.wasm", &describing(listed)).unwrap();
    let hurt = &described.functions[0];
    assert_eq!((hurt.name.as_str(), hurt.inputs.len(), hurt.invoke, hurt.tree), ("hurt", 2, true, false), "invoke unless it says, tree only if it says");
    assert!(!described.functions[1].invoke && described.functions[1].tree && described.functions[1].outputs == ["found:bool"]);
    for bad in [
        r#"{"properties": [], "functions": [{"name": "two words"}]}"#,
        r#"{"properties": [], "functions": [{"name": "hurt", "inputs": ["amount:money"]}]}"#,
        r#"{"properties": [], "functions": [{"name": "hurt"}, {"name": "hurt"}]}"#,
        r#"{"properties": [], "functions": [{"name": "hurt", "tree": "yes"}]}"#,
        r#"{"properties": [], "functions": {"name": "hurt"}}"#,
    ] {
        assert!(host.describe_all("bad.wasm", &describing(bad)).is_err(), "refused: {bad}");
    }
}

/// A module whose one function, `pass(n)`, others call through its component (`bayleaf_call`):
/// `answer` is its body, given `$n` (the input) and `$next` (which calls `pass` on another object's
/// first script, see below), leaving the output on the stack. On the first object, its update calls
/// `start` and logs "reached" when it gives `expect`.
fn caller_module(answer: &str, start: &str, expect: i32) -> Vec<u8> {
    let json = r#"{"properties": [], "functions": [{"name": "pass", "inputs": ["n:whole"], "outputs": ["n:whole"]}]}"#;
    let (quoted, len) = (json.replace('"', "\\\""), json.len());
    let text = format!(
        r#"(module
  (import "bayleaf" "log" (func $log (param i32 i32)))
  (import "bayleaf" "self_handle" (func $self (result i32)))
  (import "bayleaf" "event_whole" (func $whole (param i32) (result i32)))
  (import "bayleaf" "call_function" (func $call (param i32 i32 i32 i32 i32 i32 i32 i32) (result i32)))
  (import "bayleaf" "call_return" (func $give (param i32 i32) (result i32)))
  (memory (export "memory") 1)
  (data (i32.const 100) "pass")
  (data (i32.const 120) "reached")
  (data (i32.const 400) "{quoted}")
  (func (export "bayleaf_abi") (result i32) i32.const 1)
  (func (export "bayleaf_describe") (result i64) (i64.or (i64.shl (i64.const 400) (i64.const 32)) (i64.const {len})))
  ;; pass(n) on the first script of the object with handle $h: what it gave back, or n when nothing ran.
  (func $next (param $h i32) (param $n i32) (result i32)
    (i32.store (i32.const 200) (i32.const 1))
    (i32.store (i32.const 204) (local.get $n))
    (i32.store (i32.const 240) (i32.const 1))
    (if (result i32) (i32.eq (call $call (local.get $h) (i32.const 1) (i32.const 100) (i32.const 4) (i32.const 200) (i32.const 1) (i32.const 240) (i32.const 1)) (i32.const 1))
      (then (i32.load (i32.const 244)))
      (else (local.get $n))))
  (func (export "bayleaf_call") (param $f i32) (result i32) (local $n i32)
    (local.set $n (call $whole (i32.const 0)))
    (i32.store (i32.const 300) (i32.const 1))
    (i32.store (i32.const 304) {answer})
    (drop (call $give (i32.const 300) (i32.const 1)))
    (i32.const 1))
  (func (export "bayleaf_update") (param f32) (local $n i32)
    (if (i32.eq (call $self) (i32.const 1))
      (then (if (i32.eq {start} (i32.const {expect})) (then (call $log (i32.const 120) (i32.const 7))))))))"#
    );
    wat::parse_str(text).unwrap()
}

/// `objects` objects in a row, each running `bytes`; the host after one step, and the ids.
fn row_of(objects: usize, bytes: &[u8]) -> (ScriptHost, Vec<StableId>) {
    let mut scene = Scene::new();
    let ids: Vec<StableId> = (1..=objects).map(|i| scene.create_object(None, &format!("R{i}")).unwrap()).collect();
    let script = ScriptRef { module: "relay.wasm".into(), properties: BTreeMap::new() };
    for id in &ids {
        scene.set(*id, Scripts(vec![script.clone()])).unwrap();
    }
    let mut host = super::test_host();
    for id in &ids {
        load(&mut host, &mut scene, *id, &script, bytes).unwrap();
    }
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    (host, ids)
}

/// Each object's `pass` adds one and passes it on to the next object's, at once: the first gets
/// back how many ran.
const RELAY: (&str, &str) =
    ("(call $next (i32.add (call $self) (i32.const 1)) (i32.add (local.get $n) (i32.const 1)))", "(call $next (i32.const 2) (i32.const 1))");

#[test]
fn a_script_calls_another_s_function_at_once_and_calls_nest_up_to_the_limit() {
    let deepest = crate::MAX_CALL_DEPTH + 1;
    let (mut host, _) = row_of(deepest, &caller_module(RELAY.0, RELAY.1, deepest as i32));
    assert!(host.take_faults().is_empty());
    let logs: Vec<String> = host.take_logs().into_iter().map(|l| l.text).collect();
    assert_eq!(logs, ["reached"], "every object's pass ran within the first's update, as deep as the limit");

    let (mut host, ids) = row_of(deepest + 1, &caller_module(RELAY.0, RELAY.1, deepest as i32 + 1));
    let faults = host.take_faults();
    assert_eq!(faults.len(), 1, "{faults:?}");
    assert_eq!(faults[0].object, ids[0], "the script whose call the host made stops");
    let message = faults[0].error.to_string();
    assert!(message.contains("deeper than") && message.contains("R1/Relay") && message.contains("R18/Relay.pass"), "the chain is named: {message}");
    assert!(host.take_logs().is_empty());
}

#[test]
fn a_call_into_a_script_already_running_up_the_chain_is_refused() {
    // The first object's pass calls the second's, whose pass calls the first's again.
    let bounce = caller_module("(call $next (i32.const 1) (local.get $n))", "(call $next (i32.const 2) (i32.const 1))", 1);
    let (mut host, ids) = row_of(2, &bounce);
    let faults = host.take_faults();
    assert_eq!(faults.len(), 1, "{faults:?}");
    assert_eq!(faults[0].object, ids[0]);
    let message = faults[0].error.to_string();
    assert!(message.contains("already running") && message.contains("R1/Relay -> R2/Relay -> R1/Relay.pass"), "{message}");
}

#[test]
fn a_loop_of_calls_stops_at_the_budget_of_one_call() {
    // The first object calls the second's pass over and over; the second gives back its input.
    let looping = "(block $out (loop $again (local.set $n (i32.add (local.get $n) (i32.const 1))) (drop (call $next (i32.const 2) (local.get $n))) (br_if $again (i32.lt_u (local.get $n) (i32.const 5000))))) (local.get $n)";
    let (mut host, _) = row_of(2, &caller_module("(local.get $n)", looping, 0));
    let faults = host.take_faults();
    assert_eq!(faults.len(), 1, "{faults:?}");
    assert!(faults[0].error.to_string().contains(&format!("more than {} calls", crate::MAX_CALLS_PER_CALL)), "{faults:?}");
}

#[test]
fn a_call_to_a_component_that_is_gone_or_lacks_the_function_answers_so() {
    // The first object's update asks the third (there is none) and the second (which declares no
    // pass: it answers no function) and logs "reached" when both gave back the input unchanged.
    let mut scene = Scene::new();
    let first = scene.create_object(None, "R1").unwrap();
    let second = scene.create_object(None, "R2").unwrap();
    let script = ScriptRef { module: "relay.wasm".into(), properties: BTreeMap::new() };
    let mut host = super::test_host();
    let asks = caller_module("(local.get $n)", "(i32.add (call $next (i32.const 3) (i32.const 1)) (call $next (i32.const 2) (i32.const 1)))", 2);
    load(&mut host, &mut scene, first, &script, &asks).unwrap();
    load(&mut host, &mut scene, second, &script, &describing(r#"{"properties": []}"#)).unwrap();
    host.update(&mut scene, 0.1, 0.0, &Arc::new(Input::default()));
    assert!(host.take_faults().is_empty());
    assert_eq!(host.take_logs().into_iter().map(|l| l.text).collect::<Vec<_>>(), ["reached"]);
}

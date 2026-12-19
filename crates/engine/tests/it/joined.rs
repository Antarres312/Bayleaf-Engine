//! Colliders a plugin makes for objects that join the scene while it plays (a scene added with
//! `play.scene.load`, as a streamed area's tiles are), through commands only, isolated and built
//! in: `plugins/ground`'s patches and markers collide as those there at the start do.

use std::path::{Path, PathBuf};

use bayleaf_engine::{CommandRegistry, Session};
use serde_json::{Value, json};

use super::{built_plugin, object, one_at_a_time, run};

fn ground_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("plugins").join("ground")
}

/// What a ray straight down onto `x`, `z` meets: its name, or null.
fn met(registry: &CommandRegistry, session: &mut Session, x: f64, z: f64) -> Value {
    let hit = run(registry, session, "physics.raycast", json!({"origin": [x, 10.0, z], "direction": [0.0, -1.0, 0.0]}));
    hit["name"].clone()
}

fn phase(registry: &CommandRegistry, session: &mut Session, main: &Path, mode: &str) -> Value {
    run(registry, session, "project.plugin.set", json!({"id": "example.ground", "mode": mode, "trust": true}));
    run(registry, session, "scene.open", json!({"path": main}));
    run(registry, session, "play.start", json!({}));
    assert_eq!(met(registry, session, 0.5, 0.5), Value::Null, "{mode}: nothing there before the area joins");
    let loaded = run(registry, session, "play.scene.load", json!({"path": "scenes/area.bscene", "additive": true}));
    run(registry, session, "play.step", json!({}));
    let ground = met(registry, session, 0.5, 0.5);
    let marker = met(registry, session, 0.0, 0.0);
    assert_eq!((&ground, &marker), (&json!("Joined"), &json!("Marker 2")), "{mode}: the patch and a marker collide once they joined: {loaded}");
    run(registry, session, "play.stop", json!({}));
    json!([ground, marker])
}

#[test]
fn a_plugins_colliders_reach_physics_for_objects_that_join_during_play_isolated_and_built_in() {
    let _turn = one_at_a_time();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-plugin-joined-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Joined");
    run(&registry, &mut session, "project.new", json!({"path": project, "start": "empty"}));
    let Some(()) = built_plugin(&project, &ground_folder(), "example.ground") else { return };
    run(&registry, &mut session, "project.plugin.add", json!({"path": ground_folder(), "on": true}));
    run(&registry, &mut session, "project.modules.set", json!({"modules": ["render3d", "physics"]}));
    let main = project.join("scenes").join("main.bscene");
    run(&registry, &mut session, "scene.saveAs", json!({"path": main}));
    // The area: a flat patch with markers planted on it, in a scene of its own.
    run(&registry, &mut session, "scene.new", json!({}));
    run(&registry, &mut session, "example.ground.make", json!({"name": "Joined", "size": 8, "samples": 17}));
    let joined = object(&session, "Joined");
    run(&registry, &mut session, "example.ground.plant", json!({"id": joined.to_hex(), "count": 3}));
    run(&registry, &mut session, "scene.saveAs", json!({"path": project.join("scenes").join("area.bscene")}));

    let isolated = phase(&registry, &mut session, &main, "isolated");
    bayleaf_engine::plugins::builtin::register(example_ground::bayleaf_plugin()).unwrap();
    let built_in = phase(&registry, &mut session, &main, "builtin");
    assert_eq!(isolated, built_in, "the same results isolated and built in");
    std::fs::remove_dir_all(&base).ok();
}

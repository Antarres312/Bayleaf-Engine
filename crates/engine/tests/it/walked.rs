//! Navigation walks the ground of a plugin's colliders, through commands only, isolated and built
//! in: `plugins/ground`'s patch is baked as walkable ground, as a Terrain's is, and a marker and a
//! post on it are walked round.

use std::path::{Path, PathBuf};

use bayleaf_engine::{CommandRegistry, Session};
use serde_json::{Value, json};

use super::{built_plugin, object, one_at_a_time, run};

fn ground_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("plugins").join("ground")
}

fn phase(registry: &CommandRegistry, session: &mut Session, main: &Path, mode: &str) -> Value {
    run(registry, session, "project.plugin.set", json!({"id": "example.ground", "mode": mode, "trust": true}));
    run(registry, session, "scene.open", json!({"path": main}));
    let way = run(registry, session, "navigation.path", json!({"from": [-3, 0, -3], "to": [3, 0, 3]}));
    assert_eq!(way["found"], true, "{mode}: the patch is walked on: {way}");
    let length = way["length"].as_f64().unwrap();
    assert!(length > 72f64.sqrt() + 0.1, "{mode}: round the marker in the middle, not through it: {way}");
    let by = run(registry, session, "navigation.path", json!({"from": [-3.2, 0, 2.5], "to": [-0.8, 0, 2.5]}));
    assert_eq!(by["found"], true, "{mode}: {by}");
    let by = by["length"].as_f64().unwrap();
    assert!(by > 2.5, "{mode}: round the post, not through it: {by}");
    json!([(length * 100.0).round() / 100.0, (by * 100.0).round() / 100.0])
}

#[test]
fn navigation_walks_a_plugins_ground_isolated_and_built_in() {
    let _turn = one_at_a_time();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-plugin-walked-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Walked");
    run(&registry, &mut session, "project.new", json!({"path": project, "start": "empty"}));
    let Some(()) = built_plugin(&project, &ground_folder(), "example.ground") else { return };
    run(&registry, &mut session, "project.plugin.add", json!({"path": ground_folder(), "on": true}));
    run(&registry, &mut session, "project.modules.set", json!({"modules": ["render3d", "navigation"]}));
    run(&registry, &mut session, "example.ground.make", json!({"name": "Floor", "size": 8, "samples": 17}));
    let floor = object(&session, "Floor");
    run(&registry, &mut session, "example.ground.plant", json!({"id": floor.to_hex(), "count": 1}));
    let marker = object(&session, "Marker 1");
    run(&registry, &mut session, "scene.component.set", json!({"id": marker.to_hex(), "component": "example.ground.marker", "value": {"size": 2}}));
    run(&registry, &mut session, "example.ground.post", json!({"id": floor.to_hex(), "points": [[-2, 2.5]], "radius": 0.6}));
    let area =
        json!({"navigationArea": {"size": [10, 4, 10], "cellSize": 0.25}, "transform": {"position": [0, 1, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}});
    run(&registry, &mut session, "scene.object.create", json!({"name": "Area", "components": area}));
    let main = project.join("scenes").join("main.bscene");
    run(&registry, &mut session, "scene.saveAs", json!({"path": main}));

    let isolated = phase(&registry, &mut session, &main, "isolated");
    bayleaf_engine::plugins::builtin::register(example_ground::bayleaf_plugin()).unwrap();
    let built_in = phase(&registry, &mut session, &main, "builtin");
    assert_eq!(isolated, built_in, "the same results isolated and built in");
    std::fs::remove_dir_all(&base).ok();
}

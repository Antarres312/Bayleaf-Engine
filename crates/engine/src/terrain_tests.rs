//! The Terrain module's commands: strokes as undo steps, saving, painting, scattering, and the
//! collider following the edits.

use serde_json::{Value, json};

use crate::{CommandRegistry, Session};

/// A session with a saved scene in a folder of its own and a terrain made in it.
fn terrain_session(name: &str) -> (CommandRegistry, Session, std::path::PathBuf, String) {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-terrain-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("level.bscene")})).unwrap();
    let made = registry.execute(&mut session, "terrain.create", &json!({"resolution": 65, "size": [64, 64], "height": 16})).unwrap();
    let id = made["id"].as_str().unwrap().to_owned();
    assert_eq!(made["heights"], "level-terrain.bterrain");
    (registry, session, dir, id)
}

fn height_at(registry: &CommandRegistry, session: &mut Session, id: &str, x: f64, z: f64) -> f64 {
    let read = registry.execute(session, "terrain.sample", &json!({"id": id, "points": [[x, z]]})).unwrap();
    read["samples"][0]["y"].as_f64().unwrap()
}

#[test]
fn a_stroke_is_one_undo_step_and_saving_the_scene_writes_its_height_map() {
    let (registry, mut session, dir, id) = terrain_session("undo");
    assert!(dir.join("level-terrain.bterrain").is_file(), "terrain.create writes the map next to the scene");
    let stroke = json!({"id": id, "tool": "raise", "points": [[0, 0], [1, 0], [2, 0]], "radius": 6, "strength": 1, "falloff": 0});
    registry.execute(&mut session, "terrain.sculpt", &stroke).unwrap();
    let raised = height_at(&registry, &mut session, &id, 1.0, 0.0);
    assert!(raised > 2.5, "three points each raise by 1: {raised}");
    assert_eq!(height_at(&registry, &mut session, &id, 25.0, 25.0), 0.0);
    assert!(session.is_dirty());

    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(height_at(&registry, &mut session, &id, 1.0, 0.0), 0.0, "undo puts the whole stroke back");
    registry.execute(&mut session, "edit.redo", &Value::Null).unwrap();
    assert_eq!(height_at(&registry, &mut session, &id, 1.0, 0.0), raised);

    // The file changes only when the scene is saved; reopening reads it.
    let on_disk = |dir: &std::path::Path| std::fs::read(dir.join("level-terrain.bterrain")).unwrap();
    let before = on_disk(&dir);
    registry.execute(&mut session, "scene.save", &Value::Null).unwrap();
    assert_ne!(on_disk(&dir), before);
    registry.execute(&mut session, "scene.open", &json!({"path": dir.join("level.bscene")})).unwrap();
    assert_eq!(height_at(&registry, &mut session, &id, 1.0, 0.0), raised);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn painted_weights_stay_normalised_through_the_commands() {
    let (registry, mut session, dir, id) = terrain_session("paint");
    for (layer, at) in [(json!("Rock"), [0, 0]), (json!(0), [3, 0]), (json!("Rock"), [1, 1])] {
        registry.execute(&mut session, "terrain.paint", &json!({"id": id, "layer": layer, "points": [at], "radius": 5, "strength": 0.6})).unwrap();
    }
    let read = registry.execute(&mut session, "terrain.sample", &json!({"id": id, "points": [[0, 0], [2, 1], [30, 30]]})).unwrap();
    for sample in read["samples"].as_array().unwrap() {
        let sum: f64 = sample["weights"].as_object().unwrap().values().map(|v| v.as_f64().unwrap()).sum();
        assert!((sum - 1.0).abs() < 1e-5, "{sample}");
    }
    assert!(read["samples"][0]["weights"]["Rock"].as_f64().unwrap() > 0.5);
    assert!(registry.execute(&mut session, "terrain.paint", &json!({"id": id, "layer": "Sand", "points": [[0, 0]], "radius": 5, "strength": 1})).is_err());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn scatter_painting_is_a_scene_change_and_erasing_takes_away() {
    let (registry, mut session, dir, id) = terrain_session("scatter");
    registry.execute(&mut session, "scene.component.add", &json!({"id": id, "component": "scatter"})).unwrap();
    registry.execute(&mut session, "terrain.sculpt", &json!({"id": id, "tool": "raise", "points": [[5, 5]], "radius": 8, "strength": 4})).unwrap();
    let placed =
        registry.execute(&mut session, "scatter.paint", &json!({"id": id, "layer": "Rocks", "points": [[5, 0, 5]], "radius": 3, "count": 12})).unwrap();
    assert_eq!(placed["placed"], 12);
    let object = bayleaf_core::StableId::parse_hex(&id).unwrap();
    let scatter = session.scene().get::<bayleaf_scene::terrain::Scatter>(object).unwrap().clone();
    // On the raised ground, not at the point's height.
    assert!(scatter.painted.iter().all(|p| p[2] > 1.0), "{:?}", scatter.painted);
    let counted = registry.execute(&mut session, "scatter.get", &json!({"id": id})).unwrap();
    assert_eq!(counted["layers"][0]["painted"], 12);
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert!(session.scene().get::<bayleaf_scene::terrain::Scatter>(object).unwrap().painted.is_empty());
    registry.execute(&mut session, "edit.redo", &Value::Null).unwrap();
    let erased =
        registry.execute(&mut session, "scatter.paint", &json!({"id": id, "layer": null, "erase": true, "points": [[5, 0, 5]], "radius": 10})).unwrap();
    assert_eq!(erased["erased"], 12);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn sculpting_needs_a_height_map_and_a_terrain_needs_a_saved_scene() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    assert!(registry.execute(&mut session, "terrain.create", &json!({})).is_err(), "no scene file yet");
    let made = registry.execute(&mut session, "scene.object.create", &json!({"name": "Ground", "components": {"terrain": {}}})).unwrap();
    let id = made["id"].as_str().unwrap();
    let sculpt = registry.execute(&mut session, "terrain.sculpt", &json!({"id": id, "tool": "raise", "points": [[0, 0]], "radius": 2, "strength": 1}));
    assert!(sculpt.is_err());
    // A Terrain without a map reads flat.
    assert_eq!(height_at(&registry, &mut session, id, 0.0, 0.0), 0.0);
}

#[cfg(feature = "physics")]
#[test]
fn the_terrains_collider_follows_the_edits() {
    let (registry, mut session, dir, id) = terrain_session("collider");
    let ray = |session: &mut Session| {
        let hit = registry.execute(session, "physics.raycast", &json!({"origin": [0, 40, 0], "direction": [0, -1, 0]})).unwrap();
        40.0 - hit["distance"].as_f64().unwrap()
    };
    assert!(ray(&mut session).abs() < 1e-3, "flat ground at 0");
    registry
        .execute(&mut session, "terrain.sculpt", &json!({"id": id, "tool": "raise", "points": [[0, 0]], "radius": 6, "strength": 5, "falloff": 0}))
        .unwrap();
    assert!((ray(&mut session) - 5.0).abs() < 1e-2, "the ray meets the raised ground");
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    assert!((ray(&mut session) - 5.0).abs() < 1e-2, "and so does play's world");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert!(ray(&mut session).abs() < 1e-3, "undone, flat again");
    std::fs::remove_dir_all(&dir).ok();
}

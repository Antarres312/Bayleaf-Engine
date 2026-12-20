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

/// Another program writes a height map the session holds: read again while it has no unsaved
/// sculpting, asked about while it has (Keep Mine, Reload from Disk), and never written over by a
/// save unless forced.
#[test]
fn a_height_map_changed_on_disk_is_read_again_when_clean_and_not_written_over_when_sculpted() {
    let (registry, mut session, dir, id) = terrain_session("disk");
    let file = dir.join("level-terrain.bterrain");
    let run = |session: &mut Session, command: &str, params: Value| registry.execute(session, command, &params);
    let raise = |session: &mut Session, at: [f64; 2]| {
        run(session, "terrain.sculpt", json!({"id": id, "tool": "raise", "points": [at], "radius": 4, "strength": 1, "falloff": 0})).unwrap();
    };
    let terrain_listed = |session: &mut Session| {
        let changed = run(session, "edit.changedOnDisk", Value::Null).unwrap()["changed"].clone();
        changed.as_array().unwrap().iter().find(|c| c["kind"] == "terrain").cloned()
    };
    let flat = std::fs::read(&file).unwrap();
    // Theirs: the map raised far from the middle, written by a session of its own.
    raise(&mut session, [20.0, 20.0]);
    run(&mut session, "scene.save", Value::Null).unwrap();
    let theirs = std::fs::read(&file).unwrap();
    std::fs::write(&file, &flat).unwrap();
    run(&mut session, "scene.open", json!({"path": dir.join("level.bscene")})).unwrap();
    assert_eq!(height_at(&registry, &mut session, &id, 20.0, 20.0), 0.0, "held as the flat file");

    // Clean: listed without unsaved changes, and read again.
    std::fs::write(&file, &theirs).unwrap();
    let listed = terrain_listed(&mut session).expect("the changed map is listed");
    assert_eq!(listed["dirty"], false);
    let (read, waiting) = crate::disk_changes::follow(&mut session);
    assert_eq!((read.len(), waiting.len()), (1, 0));
    assert!(height_at(&registry, &mut session, &id, 20.0, 20.0) > 0.5, "their heights");
    assert!(terrain_listed(&mut session).is_none());

    // Sculpted here: it waits, and saving does not write over theirs.
    raise(&mut session, [0.0, 0.0]);
    std::fs::write(&file, &flat).unwrap();
    let (read, waiting) = crate::disk_changes::follow(&mut session);
    assert!(read.is_empty() && waiting.iter().any(|c| c.dirty), "{waiting:?}");
    assert!(matches!(run(&mut session, "scene.save", Value::Null), Err(crate::CommandError::ChangedOnDisk(_))));
    assert_eq!(std::fs::read(&file).unwrap(), flat, "their file stays");
    let named = json!({"kind": "terrain", "path": file});
    assert!(run(&mut session, "edit.reloadFromDisk", named.clone()).is_err(), "unsaved sculpting needs discard");
    // Keep Mine: the next save writes ours.
    run(&mut session, "edit.keepMine", named.clone()).unwrap();
    run(&mut session, "scene.save", Value::Null).unwrap();
    assert_ne!(std::fs::read(&file).unwrap(), flat, "ours is written");

    // Reload from Disk with discard: theirs, and the sculpting's undo steps go.
    raise(&mut session, [0.0, 0.0]);
    std::fs::write(&file, &flat).unwrap();
    let mut discard = named.clone();
    discard["discard"] = json!(true);
    run(&mut session, "edit.reloadFromDisk", discard).unwrap();
    assert_eq!(height_at(&registry, &mut session, &id, 0.0, 0.0), 0.0, "their flat map");
    let history = run(&mut session, "edit.history", Value::Null).unwrap();
    assert!(!history["undo"].as_array().unwrap().iter().any(|s| s["kind"] == "terrain"), "{history}");

    // Forced, a save writes over theirs.
    raise(&mut session, [0.0, 0.0]);
    std::fs::write(&file, &theirs).unwrap();
    run(&mut session, "scene.save", json!({"force": true})).unwrap();
    assert_ne!(std::fs::read(&file).unwrap(), theirs);
    assert!(terrain_listed(&mut session).is_none());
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

/// The lowest and highest ground of the object's Terrain, in world Y.
fn extent(registry: &CommandRegistry, session: &mut Session, id: &str) -> (f64, f64) {
    let read = registry.execute(session, "terrain.get", &json!({"id": id})).unwrap();
    (read["lowest"].as_f64().unwrap(), read["highest"].as_f64().unwrap())
}

#[test]
fn a_brush_on_an_object_scaled_to_nothing_is_refused_and_leaves_the_map_alone() {
    let (registry, mut session, dir, id) = terrain_session("flattened");
    let squashed = json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [0, 1, 1]});
    registry.execute(&mut session, "scene.component.set", &json!({"id": id, "component": "transform", "value": squashed})).unwrap();
    let smooth = registry.execute(&mut session, "terrain.sculpt", &json!({"id": id, "tool": "smooth", "points": [[0, 0]], "radius": 4, "strength": 0.5}));
    assert!(smooth.is_err(), "{smooth:?}");
    let paint = registry.execute(&mut session, "terrain.paint", &json!({"id": id, "layer": 1, "points": [[0, 0]], "radius": 4, "strength": 1}));
    assert!(paint.is_err(), "{paint:?}");
    let whole = json!({"position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]});
    registry.execute(&mut session, "scene.component.set", &json!({"id": id, "component": "transform", "value": whole})).unwrap();
    assert_eq!(extent(&registry, &mut session, &id), (0.0, 0.0), "every height still a number, still flat");
    let read = registry.execute(&mut session, "terrain.sample", &json!({"id": id, "points": [[20, 20]]})).unwrap();
    assert!(read["samples"][0]["weights"]["Grass"].as_f64().unwrap() > 0.999, "the painting kept: {read}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_brush_request_over_too_much_of_the_map_is_refused() {
    let (registry, mut session, dir, _) = terrain_session("too-much");
    let big = registry.execute(&mut session, "terrain.create", &json!({"resolution": 257, "path": "big.bterrain"})).unwrap();
    let id = big["id"].as_str().unwrap().to_owned();
    let everywhere = vec![[0, 0]; bayleaf_terrain::brush::MAX_WORK.div_ceil(257 * 257) as usize + 1];
    assert!(everywhere.len() <= crate::terrain_cmds::MAX_POINTS, "a request the point limit lets through");
    let refused = registry.execute(&mut session, "terrain.sculpt", &json!({"id": id, "tool": "raise", "points": everywhere, "radius": 100_000, "strength": 1}));
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(extent(&registry, &mut session, &id), (0.0, 0.0));
    // The same brush once is fine.
    registry.execute(&mut session, "terrain.sculpt", &json!({"id": id, "tool": "raise", "points": [[0, 0]], "radius": 100_000, "strength": 1})).unwrap();
    assert!(extent(&registry, &mut session, &id).0 > 0.0);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_strokes_calls_under_one_key_undo_together() {
    let (registry, mut session, dir, id) = terrain_session("merged");
    let steps = session.undo.len();
    for x in [0, 2, 4] {
        let dab = json!({"id": id, "tool": "raise", "points": [[x, 0]], "radius": 3, "strength": 1});
        registry.execute_merging(&mut session, "terrain.sculpt", &dab, Some("stroke-1")).unwrap();
    }
    assert_eq!(session.undo.len(), steps + 1, "one undo step for the stroke");
    let dab = json!({"id": id, "tool": "raise", "points": [[20, 20]], "radius": 3, "strength": 1});
    registry.execute_merging(&mut session, "terrain.sculpt", &dab, Some("stroke-2")).unwrap();
    assert!(height_at(&registry, &mut session, &id, 20.0, 20.0) > 0.0);

    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(height_at(&registry, &mut session, &id, 20.0, 20.0), 0.0);
    assert!(height_at(&registry, &mut session, &id, 4.0, 0.0) > 0.0, "the first stroke is its own step");
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    for x in [0.0, 2.0, 4.0] {
        assert_eq!(height_at(&registry, &mut session, &id, x, 0.0), 0.0, "undo takes back the whole stroke");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn sculpting_in_a_prefab_is_saved_with_it_and_discarding_puts_the_map_back() {
    let (registry, mut session, dir, id) = terrain_session("prefab");
    let map_file = dir.join("level-terrain.bterrain");
    registry.execute(&mut session, "scene.prefab.create", &json!({"id": id, "path": "hill.bprefab"})).unwrap();
    registry.execute(&mut session, "scene.save", &Value::Null).unwrap();
    // An unsaved stroke in the scene, which discarding the prefab's keeps.
    registry.execute(&mut session, "terrain.sculpt", &json!({"id": id, "tool": "raise", "points": [[20, 20]], "radius": 3, "strength": 2})).unwrap();
    let scene_stroke = height_at(&registry, &mut session, &id, 20.0, 20.0);
    assert!(scene_stroke > 0.0);
    let saved = std::fs::read(&map_file).unwrap();

    let open = |session: &mut Session| {
        registry.execute(session, "prefab.open", &json!({"path": "hill.bprefab"})).unwrap();
        let root = session.scene().children(None)[0];
        json!(root).as_str().unwrap().to_owned()
    };
    let root = open(&mut session);
    registry.execute(&mut session, "terrain.sculpt", &json!({"id": root, "tool": "raise", "points": [[0, 0]], "radius": 3, "strength": 2})).unwrap();
    assert!(height_at(&registry, &mut session, &root, 0.0, 0.0) > 0.0);
    registry.execute(&mut session, "prefab.close", &json!({"discard": true})).unwrap();
    assert_eq!(height_at(&registry, &mut session, &id, 0.0, 0.0), 0.0, "discarded with the prefab");
    assert_eq!(height_at(&registry, &mut session, &id, 20.0, 20.0), scene_stroke, "the scene's own stroke stays");
    assert_eq!(std::fs::read(&map_file).unwrap(), saved);

    let root = open(&mut session);
    registry.execute(&mut session, "terrain.sculpt", &json!({"id": root, "tool": "raise", "points": [[-20, -20]], "radius": 3, "strength": 2})).unwrap();
    registry.execute(&mut session, "prefab.save", &Value::Null).unwrap();
    assert_ne!(std::fs::read(&map_file).unwrap(), saved, "saving the prefab writes its height map");
    registry.execute(&mut session, "prefab.close", &json!({})).unwrap();
    let sculpted = height_at(&registry, &mut session, &id, -20.0, -20.0);
    assert!(sculpted > 0.0);
    registry.execute(&mut session, "scene.open", &json!({"path": dir.join("level.bscene")})).unwrap();
    assert_eq!(height_at(&registry, &mut session, &id, -20.0, -20.0), sculpted, "and the file holds it");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn undo_and_redo_go_back_and_forth_after_a_prefab_edit_was_discarded() {
    let (registry, mut session, dir, id) = terrain_session("prefab-redo");
    registry.execute(&mut session, "scene.prefab.create", &json!({"id": id, "path": "hill.bprefab"})).unwrap();
    registry.execute(&mut session, "terrain.sculpt", &json!({"id": id, "tool": "raise", "points": [[20, 20]], "radius": 3, "strength": 2})).unwrap();
    let raised = height_at(&registry, &mut session, &id, 20.0, 20.0);
    assert!(raised > 0.0);
    // Saved, so the session's map is as its file is, and discarding the prefab lets go of it.
    registry.execute(&mut session, "scene.save", &Value::Null).unwrap();
    registry.execute(&mut session, "prefab.open", &json!({"path": "hill.bprefab"})).unwrap();
    let root = json!(session.scene().children(None)[0]).as_str().unwrap().to_owned();
    registry.execute(&mut session, "terrain.sculpt", &json!({"id": root, "tool": "raise", "points": [[0, 0]], "radius": 3, "strength": 2})).unwrap();
    // Straight to undo: nothing reads the map again in between.
    registry.execute(&mut session, "prefab.close", &json!({"discard": true})).unwrap();
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(height_at(&registry, &mut session, &id, 20.0, 20.0), 0.0, "undo takes back the scene's stroke");
    let redone = registry.execute(&mut session, "edit.redo", &Value::Null);
    assert!(redone.is_ok(), "{redone:?}");
    assert_eq!(height_at(&registry, &mut session, &id, 20.0, 20.0), raised, "redo brings it back");
    assert_eq!(height_at(&registry, &mut session, &id, 0.0, 0.0), 0.0, "and not the prefab's discarded one");
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(height_at(&registry, &mut session, &id, 20.0, 20.0), 0.0);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_terrain_command_that_fails_leaves_the_map_without_unsaved_changes() {
    let (registry, mut session, dir, id) = terrain_session("failed");
    let modified = |session: &mut Session| registry.execute(session, "terrain.get", &json!({"id": id})).unwrap()["modified"].clone();
    assert_eq!(modified(&mut session), json!(false));
    for (command, params) in [
        ("terrain.sculpt", json!({"id": id, "tool": "dig", "points": [[0, 0]], "radius": 3, "strength": 1})),
        ("terrain.paint", json!({"id": id, "layer": "Sand", "points": [[0, 0]], "radius": 3, "strength": 1})),
    ] {
        let refused = registry.execute(&mut session, command, &params);
        assert!(refused.is_err(), "{refused:?}");
        assert_eq!(modified(&mut session), json!(false), "{command} failed, so there is nothing to save");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_scene_uses_its_terrains_height_map() {
    let (registry, mut session, dir, _) = terrain_session("uses");
    registry.execute(&mut session, "scene.save", &Value::Null).unwrap();
    let uses = registry.execute(&mut session, "asset.uses", &json!({"path": "level.bscene"})).unwrap();
    assert!(uses["uses"].as_array().unwrap().contains(&json!("level-terrain.bterrain")), "{uses}");
    std::fs::remove_dir_all(&dir).ok();
}

/// A grey PNG of `width` by `height` 8-bit pixels, each `value(x, y)`.
fn grey_png(width: u32, height: u32, value: impl Fn(u32, u32) -> u8) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    let data: Vec<u8> = (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).map(|(x, y)| value(x, y)).collect();
    writer.write_image_data(&data).unwrap();
    writer.finish().unwrap();
    bytes
}

#[test]
fn importing_a_picture_sets_the_heights_in_one_undo_step_and_a_picture_outside_the_roots_is_refused() {
    let (registry, mut session, dir, id) = terrain_session("import");
    // Brighter toward more X.
    std::fs::write(dir.join("hill.png"), grey_png(16, 4, |x, _| (x * 17) as u8)).unwrap();
    let done = registry.execute(&mut session, "terrain.import", &json!({"id": id, "path": "hill.png"})).unwrap();
    assert_eq!(done["resolution"], 65, "the map keeps its samples");
    assert_eq!(done["picture"], json!([16, 4]));
    let (low, high) = (height_at(&registry, &mut session, &id, -31.0, 0.0), height_at(&registry, &mut session, &id, 31.0, 0.0));
    assert!(low < 1.0 && high > 15.0, "from {low} to {high}");
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(height_at(&registry, &mut session, &id, 31.0, 0.0), 0.0, "one undo step puts the heights back");
    assert!(registry.execute(&mut session, "terrain.import", &json!({"id": id, "path": "hill.jpg"})).is_err(), "only PNG pictures");

    let outside = std::env::temp_dir().join(format!("bayleaf-terrain-import-outside-{}", std::process::id()));
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("hill.png"), grey_png(4, 4, |_, _| 255)).unwrap();
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&dir)).unwrap()));
    let refused = registry.execute(&mut session, "terrain.import", &json!({"id": id, "path": outside.join("hill.png")})).unwrap_err();
    assert!(refused.to_string().contains("outside the allowed folders"), "{refused}");
    assert!(registry.execute(&mut session, "terrain.import", &json!({"id": id, "path": "../hill.png"})).is_err());
    assert_eq!(height_at(&registry, &mut session, &id, 0.0, 0.0), 0.0, "a refused picture changes nothing");
    std::fs::remove_dir_all(&outside).ok();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_hole_is_cut_and_filled_by_commands_and_kept_in_the_saved_map() {
    let (registry, mut session, dir, id) = terrain_session("holes");
    let cut = registry.execute(&mut session, "terrain.sculpt", &json!({"id": id, "tool": "cutHole", "points": [[0, 0]], "radius": 4, "strength": 1})).unwrap();
    assert!(cut["changed"].as_u64().unwrap() > 0);
    let sample =
        |session: &mut Session, x: f64| registry.execute(session, "terrain.sample", &json!({"id": id, "points": [[x, 0]]})).unwrap()["samples"][0].clone();
    assert_eq!(sample(&mut session, 0.0)["hole"], json!(true));
    assert!(sample(&mut session, 0.0)["y"].is_null(), "no ground in the hole");
    assert_eq!(sample(&mut session, 20.0)["hole"], json!(false));
    registry.execute(&mut session, "scene.save", &Value::Null).unwrap();
    registry.execute(&mut session, "scene.open", &json!({"path": dir.join("level.bscene")})).unwrap();
    assert!(registry.execute(&mut session, "terrain.get", &json!({"id": id})).unwrap()["holes"].as_u64().unwrap() > 0, "the saved map keeps it");
    registry.execute(&mut session, "terrain.sculpt", &json!({"id": id, "tool": "fillHole", "points": [[0, 0]], "radius": 6, "strength": 1})).unwrap();
    assert_eq!(registry.execute(&mut session, "terrain.get", &json!({"id": id})).unwrap()["holes"], 0);
    std::fs::remove_dir_all(&dir).ok();
}

#[cfg(feature = "physics")]
#[test]
fn physics_falls_through_a_terrains_hole_and_stops_at_scattered_things_that_collide() {
    let (registry, mut session, dir, id) = terrain_session("hole-physics");
    let ray = |session: &mut Session, origin: [f64; 3], direction: [f64; 3]| {
        registry.execute(session, "physics.raycast", &json!({"origin": origin, "direction": direction, "distance": 100})).unwrap()
    };
    registry.execute(&mut session, "terrain.sculpt", &json!({"id": id, "tool": "cutHole", "points": [[0, 0]], "radius": 4, "strength": 1})).unwrap();
    assert_eq!(ray(&mut session, [0.0, 20.0, 0.0], [0.0, -1.0, 0.0])["hit"], json!(false), "the ray goes through the hole");
    assert_eq!(ray(&mut session, [20.0, 20.0, 0.0], [0.0, -1.0, 0.0])["hit"], json!(true), "and meets the ground beside it");

    // A Scatter whose painted tree stands at x = 10; its layer collides once it has a radius.
    let layer = json!({"name": "Trees", "color": [1, 1, 1, 1], "density": 0, "scale": [1, 1], "fade": [100, 200], "maxSlope": 30});
    let mut scatter = json!({"layers": [layer], "area": [4, 4], "seed": 1, "painted": [[0, 10, 0, 0, 0, 2]]});
    let made = registry.execute(&mut session, "scene.object.create", &json!({"name": "Trees", "components": {"scatter": scatter}})).unwrap();
    let trees = made["id"].as_str().unwrap().to_owned();
    let across = |session: &mut Session| ray(session, [-20.0, 0.5, 0.0], [1.0, 0.0, 0.0]);
    assert_eq!(across(&mut session)["hit"], json!(false), "a layer without a collision radius does not collide");
    scatter["layers"][0]["collisionRadius"] = json!(0.5);
    registry.execute(&mut session, "scene.component.set", &json!({"id": trees, "component": "scatter", "value": scatter})).unwrap();
    let hit = across(&mut session);
    assert_eq!(hit["object"], json!(trees));
    // Its radius times its size of 2, in front of where it stands.
    assert!((hit["point"][0].as_f64().unwrap() - 9.0).abs() < 0.05, "{hit}");
    assert_eq!(ray(&mut session, [-20.0, 2.5, 0.0], [1.0, 0.0, 0.0])["hit"], json!(false), "as tall as the shape at its size, no taller");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn painting_scatter_onto_surfaces_puts_things_on_whatever_is_under_them() {
    let (registry, mut session, dir, _) = terrain_session("onto");
    // A slab whose top is at y = 5, and a Scatter elsewhere.
    let slab = json!({"position": [0, 4.5, 0], "rotation": [0, 0, 0], "scale": [10, 1, 10]});
    registry
        .execute(&mut session, "scene.object.create", &json!({"name": "Slab", "components": {"mesh": {"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5}, "transform": slab}}))
        .unwrap();
    let made = registry.execute(&mut session, "scene.object.create", &json!({"name": "Rocks", "components": {"scatter": {}}})).unwrap();
    let id = made["id"].as_str().unwrap().to_owned();
    let stroke = json!({"id": id, "layer": 0, "points": [[1, 5, 1]], "radius": 2, "count": 10, "onto": "surfaces"});
    assert_eq!(registry.execute(&mut session, "scatter.paint", &stroke).unwrap()["placed"], 10);
    let object = bayleaf_core::StableId::parse_hex(&id).unwrap();
    let painted = session.scene().get::<bayleaf_scene::terrain::Scatter>(object).unwrap().painted.clone();
    assert!(painted.iter().all(|p| (p[2] - 5.0).abs() < 1e-3), "on the slab's top: {painted:?}");
    // Where nothing is under the brush nothing is placed; onto the ground they stay at the point.
    let nowhere = json!({"id": id, "layer": 0, "points": [[40, 5, 40]], "radius": 2, "count": 10, "onto": "surfaces"});
    assert_eq!(registry.execute(&mut session, "scatter.paint", &nowhere).unwrap()["placed"], 0);
    let ground = json!({"id": id, "layer": 0, "points": [[40, 3, 40]], "radius": 2, "count": 4});
    assert_eq!(registry.execute(&mut session, "scatter.paint", &ground).unwrap()["placed"], 4);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn things_painted_onto_a_tilted_surface_keep_the_way_it_faces() {
    let (registry, mut session, dir, _) = terrain_session("lean");
    // A slab turned 30 degrees about Z, its top facing up and towards -X, high above the terrain.
    let slab = json!({"position": [0, 20, 0], "rotation": [0, 0, 30], "scale": [10, 1, 10]});
    let mesh = json!({"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5});
    registry.execute(&mut session, "scene.object.create", &json!({"name": "Slab", "components": {"mesh": mesh, "transform": slab}})).unwrap();
    let made = registry.execute(&mut session, "scene.object.create", &json!({"name": "Moss", "components": {"scatter": {}}})).unwrap();
    let id = made["id"].as_str().unwrap().to_owned();
    let stroke = json!({"id": id, "layer": 0, "points": [[0, 21, 0]], "radius": 1, "count": 6, "onto": "surfaces"});
    assert_eq!(registry.execute(&mut session, "scatter.paint", &stroke).unwrap()["placed"], 6);
    let object = bayleaf_core::StableId::parse_hex(&id).unwrap();
    let scatter = session.scene().get::<bayleaf_scene::terrain::Scatter>(object).unwrap().clone();
    let (s, c) = 30f32.to_radians().sin_cos();
    assert_eq!(scatter.painted_up.len(), 6);
    assert!(scatter.painted_up.iter().all(|u| (u[0] + s).abs() < 1e-3 && (u[1] - c).abs() < 1e-3 && u[2].abs() < 1e-3), "{:?}", scatter.painted_up);
    std::fs::remove_dir_all(&dir).ok();
}

#[cfg(feature = "navigation")]
#[test]
fn navigation_walks_a_terrains_ground_round_its_hole() {
    let (registry, mut session, dir, id) = terrain_session("navigation");
    let area =
        json!({"navigationArea": {"size": [24, 10, 24], "cellSize": 0.4}, "transform": {"position": [0, 2, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}});
    registry.execute(&mut session, "scene.object.create", &json!({"name": "Area", "components": area})).unwrap();
    let way = |session: &mut Session| registry.execute(session, "navigation.path", &json!({"from": [0, 0, -9], "to": [0, 0, 9]})).unwrap();
    let straight = way(&mut session);
    assert_eq!(straight["found"], true, "the Terrain's ground is walked on: {straight}");
    assert!(straight["length"].as_f64().unwrap() < 18.5, "{straight}");
    registry.execute(&mut session, "terrain.sculpt", &json!({"id": id, "tool": "cutHole", "points": [[0, 0]], "radius": 4, "strength": 1})).unwrap();
    let round = way(&mut session);
    assert_eq!(round["found"], true);
    assert!(round["length"].as_f64().unwrap() > 19.0, "round the hole, not across it: {round}");
    std::fs::remove_dir_all(&dir).ok();
}

/// The id of the object named `name`.
fn named(session: &Session, name: &str) -> Option<String> {
    let scene = session.scene();
    scene.world_matrices().into_iter().map(|(id, _)| id).find(|id| scene.name(*id) == Some(name)).map(|id| id.to_string())
}

/// Splits the session's Terrain (64 by 64, centred on the world's middle) into 2 by 2 tiles of 32.
fn split_in_four(registry: &CommandRegistry, session: &mut Session, id: &str) -> Value {
    let split = registry.execute(session, "terrain.split", &json!({"id": id, "tiles": 2})).unwrap();
    assert_eq!(split["tiles"].as_array().unwrap().len(), 4, "{split}");
    split
}

#[test]
fn a_terrain_split_into_tiles_keeps_its_ground_and_a_stroke_across_a_seam_leaves_no_gap() {
    let (registry, mut session, dir, id) = terrain_session("tiles");
    registry.execute(&mut session, "terrain.sculpt", &json!({"id": id, "tool": "raise", "points": [[-6, -8]], "radius": 10, "strength": 4})).unwrap();
    let before = height_at(&registry, &mut session, &id, -6.0, -8.0);
    assert!(registry.execute(&mut session, "terrain.split", &json!({"id": id, "tiles": 3})).is_err(), "64 cells do not split in 3");
    split_in_four(&registry, &mut session, &id);
    assert!(dir.join("level-terrain-tile-1-0.bterrain").is_file());
    assert!(registry.execute(&mut session, "terrain.get", &json!({"id": id})).is_err(), "the object keeps everything but its Terrain");
    let (left, right) = (named(&session, "Terrain Tile 0, 0").unwrap(), named(&session, "Terrain Tile 1, 0").unwrap());
    assert!((height_at(&registry, &mut session, &left, -6.0, -8.0) - before).abs() < 1e-4, "the ground stays where it was");

    // A stroke along the seam between two tiles, smoothing and raising, under one key; it reaches
    // the right tile only from its second dab.
    let seam = |registry: &CommandRegistry, session: &mut Session| {
        (-14..=-2)
            .map(|z| (height_at(registry, session, &left, 0.0, f64::from(z)), height_at(registry, session, &right, 0.0, f64::from(z))))
            .collect::<Vec<_>>()
    };
    let untouched = seam(&registry, &mut session);
    for (tool, x, strength) in [("raise", -20, 3.0), ("raise", -1, 3.0), ("smooth", 0, 1.0)] {
        let dab = json!({"id": left, "tool": tool, "points": [[x, -8]], "radius": 5, "strength": strength});
        registry.execute_merging(&mut session, "terrain.sculpt", &dab, Some("seam")).unwrap();
    }
    let stroked = seam(&registry, &mut session);
    assert!(stroked.iter().all(|(l, r)| (l - r).abs() < 1e-5), "no gap along the seam: {stroked:?}");
    assert!(stroked.iter().zip(&untouched).any(|(now, was)| now.1 > was.1 + 0.5), "the tile beside was raised too");
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(seam(&registry, &mut session), untouched, "one undo step puts both tiles back");

    // The tiles are written with the scene; undoing the split brings back the one Terrain.
    registry.execute(&mut session, "scene.save", &Value::Null).unwrap();
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert!(named(&session, "Terrain Tile 0, 0").is_none());
    assert!((height_at(&registry, &mut session, &id, -6.0, -8.0) - before).abs() < 1e-4);
    std::fs::remove_dir_all(&dir).ok();
}

#[cfg(all(feature = "streaming", feature = "physics"))]
#[test]
fn terrain_tiles_stream_in_with_their_areas_and_are_ground_for_physics() {
    let (registry, mut session, dir, id) = terrain_session("streamed-tiles");
    split_in_four(&registry, &mut session, &id);
    let camera = json!({"transform": {"position": [-16, 5, -16], "rotation": [0, 0, 0], "scale": [1, 1, 1]}, "camera": serde_json::to_value(bayleaf_scene::components::Camera::default()).unwrap()});
    registry.execute(&mut session, "scene.object.create", &json!({"name": "Camera", "components": camera})).unwrap();
    // A tree that collides, painted on the near tile's middle (-16, 0, -16), 2 tall and 1 across.
    let layer = json!({"name": "Trees", "color": [1, 1, 1, 1], "density": 0, "scale": [1, 1], "fade": [100, 200], "maxSlope": 30, "collisionRadius": 0.5});
    let scatter = json!({"layers": [layer], "area": [4, 4], "seed": 1, "painted": [[0, 0, 0, 0, 0, 2]]});
    let near = named(&session, "Terrain Tile 0, 0").unwrap();
    registry.execute(&mut session, "scene.component.add", &json!({"id": near, "component": "scatter"})).unwrap();
    registry.execute(&mut session, "scene.component.set", &json!({"id": near, "component": "scatter", "value": scatter})).unwrap();
    // The object that held the Terrain stays; each tile goes to a cell of its own.
    let split = registry.execute(&mut session, "stream.split", &json!({"cellSize": 32, "folder": "cells", "loadDistance": 20, "keepMargin": 2})).unwrap();
    assert_eq!(split["areas"].as_array().unwrap().len(), 4, "{split}");
    registry.execute(&mut session, "scene.save", &Value::Null).unwrap();

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "stream.wait", &json!({})).unwrap();
    assert!(named(&session, "Terrain Tile 0, 0").is_some() && named(&session, "Terrain Tile 1, 1").is_none(), "only the tile near the camera came");
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.02})).unwrap();
    let down =
        |session: &mut Session, x: f64, z: f64| registry.execute(session, "physics.raycast", &json!({"origin": [x, 40, z], "direction": [0, -1, 0]})).unwrap();
    let hit = down(&mut session, -16.0, -16.0);
    assert_eq!(hit["name"], "Terrain Tile 0, 0", "the streamed tile is ground: {hit}");
    assert_eq!(down(&mut session, 16.0, 16.0)["hit"], false, "a tile still away is not");
    // Low over the ground, a ray across meets the streamed tile's tree.
    let across = registry.execute(&mut session, "physics.raycast", &json!({"origin": [-30, 0.5, -16], "direction": [1, 0, 0], "distance": 30})).unwrap();
    assert_eq!(across["name"], "Terrain Tile 0, 0", "its scattered tree collides: {across}");
    assert!((across["point"][0].as_f64().unwrap() + 17.0).abs() < 0.05, "in front of where it stands: {across}");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

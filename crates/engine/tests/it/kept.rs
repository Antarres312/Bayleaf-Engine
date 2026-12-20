//! Files a plugin keeps until the scene is saved (`Ctx::keep_file`, docs/plugins.md), through
//! commands only, isolated and built in: `plugins/ground`'s Sculpt Ground keeps the height maps of
//! the patches its brush reaches in memory, as Terrain keeps its tiles'. A stroke's calls are one
//! undo step that gains the patches its later calls reach; saving the scene (or the prefab open on
//! its own) writes the maps, and opening the scene again, or going back from the prefab without
//! saving, drops them.

use std::path::{Path, PathBuf};

use bayleaf_engine::{CommandRegistry, Session};
use serde_json::{Value, json};

use super::{built_plugin, object, one_at_a_time, run};

const PATCH: &str = "example.ground.patch";

fn ground_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("plugins").join("ground")
}

/// The patch's height map, by its full path, and the patch's height at `x` along it from its middle
/// (from the map as the plugin reads it, kept or saved).
fn patch(registry: &CommandRegistry, session: &mut Session, project: &Path, name: &str, x: f64) -> (Option<PathBuf>, f64) {
    let id = object(session, name);
    let map = session.scene().component(id, PATCH).unwrap()["map"].as_str().unwrap().to_owned();
    let height = run(registry, session, "example.ground.sample", json!({"id": id.to_hex(), "at": [x, 0.0]}))["height"].as_f64().unwrap();
    ((!map.is_empty()).then(|| project.join(map)), height)
}

fn on_disk(path: &Option<PathBuf>) -> Option<Vec<u8>> {
    path.as_ref().and_then(|p| std::fs::read(p).ok())
}

fn unsaved(session: &Session) -> usize {
    bayleaf_engine::plugins::held::unsaved(session).len()
}

fn steps(registry: &CommandRegistry, session: &mut Session) -> usize {
    run(registry, session, "edit.history", Value::Null)["undo"].as_array().map_or(0, Vec::len)
}

fn phase(registry: &CommandRegistry, session: &mut Session, project: &Path, mode: &str) -> Value {
    run(registry, session, "project.plugin.set", json!({"id": "example.ground", "mode": mode, "trust": true}));
    run(registry, session, "scene.new", json!({}));
    let logged = session.console().len();
    let scene = project.join("scenes").join(format!("kept-{mode}.bscene"));
    run(registry, session, "scene.saveAs", json!({"path": scene}));
    std::fs::remove_dir_all(project.join("ground")).ok();
    run(registry, session, "example.ground.make", json!({"name": "West", "size": 8, "samples": 17}));
    run(registry, session, "example.ground.make", json!({"name": "East", "size": 8, "samples": 17, "at": [8, 0, 0]}));
    // Its height map is a .heights file: one of another kind is refused.
    let west = object(session, "West").to_hex();
    let other = registry.execute(session, "scene.component.set", &json!({"id": west, "component": PATCH, "value": {"map": "maps/west.png"}}));
    assert!(other.is_err_and(|e| e.to_string().contains(".heights")), "{mode}");
    run(registry, session, "scene.save", Value::Null);
    let before = steps(registry, session);

    // A stroke: its first call reaches only the west patch, its second both.
    let sculpt = |registry: &CommandRegistry, session: &mut Session, points: Value| {
        registry.execute_merging(session, "example.ground.sculpt", &json!({"points": points, "radius": 2, "amount": 0.2}), Some("stroke")).unwrap()
    };
    let first = sculpt(registry, session, json!([[-2, 0]]));
    assert_eq!(first["patches"].as_array().map(Vec::len), Some(1), "{mode}: {first}");
    let second = sculpt(registry, session, json!([[0, 0], [3.5, 0]]));
    assert_eq!(second["patches"].as_array().map(Vec::len), Some(2), "{mode}: {second}");
    assert_eq!(steps(registry, session), before + 1, "{mode}: the stroke is one undo step");
    let (west, west_high) = patch(registry, session, project, "West", 0.0);
    let (east, east_high) = patch(registry, session, project, "East", -4.0);
    assert!(west_high > 0.0 && east_high > 0.0, "{mode}: the plugin reads the kept maps ({west_high}, {east_high})");
    assert_eq!((on_disk(&west), on_disk(&east)), (None, None), "{mode}: nothing is written before saving");
    assert_eq!(unsaved(session), 2);

    // Undo takes the whole stroke back, the patch it reached later too; redo does it again.
    run(registry, session, "edit.undo", Value::Null);
    assert_eq!((patch(registry, session, project, "West", 0.0).1, patch(registry, session, project, "East", -4.0).1), (0.0, 0.0), "{mode}: both flat again");
    run(registry, session, "edit.redo", Value::Null);
    assert_eq!(patch(registry, session, project, "East", -4.0).1, east_high, "{mode}: redo keeps the east map again");

    // A map kept unsaved is not also written at once (the Raise Ground tool writes).
    let raise = json!({
        "plugin": "example.ground", "tool": "raise", "phase": "press", "options": {"radius": 2.0, "amount": 0.1},
        "ray": {"origin": [0.0, 10.0, 0.0], "direction": [0.0, -1.0, 0.0]},
    });
    let refused = registry.execute(session, "plugin.tool.apply", &raise).map_err(|e| e.to_string()).unwrap_err();
    assert!(refused.contains("kept until the scene is saved"), "{mode}: {refused}");

    // Saving writes them; reopening drops what was kept since.
    let saved = run(registry, session, "scene.save", Value::Null);
    let west_saved = on_disk(&west).expect("saving writes the kept map");
    assert_eq!(west_saved.len(), 17 * 17 * 2, "{mode}: {saved}");
    assert!(on_disk(&east).is_some() && unsaved(session) == 0, "{mode}: every kept map is written and let go of");
    sculpt(registry, session, json!([[0, 0]]));
    assert!(patch(registry, session, project, "West", 0.0).1 > west_high, "{mode}: sculpted further");
    assert_eq!(on_disk(&west).as_ref(), Some(&west_saved), "{mode}: the file is as saved");
    run(registry, session, "scene.open", json!({"path": scene}));
    assert_eq!(unsaved(session), 0, "{mode}: reopening drops the unsaved map");
    assert_eq!(patch(registry, session, project, "West", 0.0).1, west_high, "{mode}: and the plugin reads the saved one");

    assert!(!session.console().iter().skip(logged).any(|l| l.level == bayleaf_engine::Level::Error), "{mode}: {:?}", session.console());

    // A command that fails keeps nothing: one reaching a patch whose map does not fit, after the
    // west one, puts the west map back as it was.
    let bad = registry.execute(session, "example.ground.sculpt", &json!({"points": [[0, 0], [1]]}));
    assert!(bad.is_err() && unsaved(session) == 0, "{mode}: {bad:?}");
    let misfit = json!({"name": "Misfit", "components": {
        "transform": {"position": [0, 0, 16], "rotation": [0, 0, 0], "scale": [1, 1, 1]}, PATCH: {"map": "bad.heights"},
    }});
    run(registry, session, "scene.object.create", misfit);
    let bad = registry.execute(session, "example.ground.sculpt", &json!({"points": [[0, 0], [0, 16]]})).map_err(|e| e.to_string());
    assert!(bad.as_ref().is_err_and(|e| e.contains("bytes")), "{mode}: {bad:?}");
    assert_eq!((unsaved(session), patch(registry, session, project, "West", 0.0).1), (0, west_high), "{mode}: the west map as it was");
    run(registry, session, "edit.undo", Value::Null);

    // In a prefab open on its own: going back without saving drops what it kept; saving writes it.
    let west_id = object(session, "West");
    let prefab = format!("west-{mode}.bprefab");
    run(registry, session, "scene.prefab.create", json!({"id": west_id.to_hex(), "path": prefab}));
    run(registry, session, "scene.save", Value::Null);
    run(registry, session, "prefab.open", json!({"path": prefab}));
    sculpt(registry, session, json!([[0, 0]]));
    assert_eq!(unsaved(session), 1, "{mode}");
    run(registry, session, "prefab.close", json!({"discard": true}));
    assert_eq!((unsaved(session), on_disk(&west).as_ref()), (0, Some(&west_saved)), "{mode}: going back without saving drops it");
    run(registry, session, "prefab.open", json!({"path": prefab}));
    sculpt(registry, session, json!([[0, 0]]));
    run(registry, session, "prefab.save", Value::Null);
    run(registry, session, "prefab.close", Value::Null);
    assert!(unsaved(session) == 0 && on_disk(&west).is_some_and(|b| b != west_saved), "{mode}: saving the prefab writes it");

    changed_on_disk(registry, session, &west, mode);

    // Ids differ between the two runs; what was reached and how high do not.
    json!({"reached": [first["patches"].as_array().map(Vec::len), second["patches"].as_array().map(Vec::len)], "heights": [west_high, east_high]})
}

/// Another program writes a map a plugin keeps (`west`, saved before): listed with unsaved changes,
/// saving refuses to write over it, Keep Mine lets it, and Reload from Disk takes theirs.
fn changed_on_disk(registry: &CommandRegistry, session: &mut Session, west: &Option<PathBuf>, mode: &str) {
    let sculpt = |registry: &CommandRegistry, session: &mut Session| {
        registry.execute(session, "example.ground.sculpt", &json!({"points": [[0, 0]], "radius": 2, "amount": 0.2})).unwrap();
    };
    sculpt(registry, session);
    let west_path = west.clone().expect("the west map has a file");
    let theirs = vec![0_u8; 17 * 17 * 2];
    std::fs::write(&west_path, &theirs).unwrap();
    let changed = run(registry, session, "edit.changedOnDisk", Value::Null)["changed"].clone();
    let listed = changed.as_array().unwrap().iter().find(|c| c["kind"] == "pluginFile").cloned();
    let listed = listed.unwrap_or_else(|| panic!("{mode}: the kept map is listed: {changed}"));
    assert_eq!(listed["dirty"], true, "{mode}");
    let refused = registry.execute(session, "scene.save", &Value::Null);
    assert!(matches!(refused, Err(bayleaf_engine::CommandError::ChangedOnDisk(_))), "{mode}: {refused:?}");
    assert_eq!(on_disk(west), Some(theirs.clone()), "{mode}: their file stays");
    run(registry, session, "edit.keepMine", json!({"kind": "pluginFile", "path": listed["path"]}));
    run(registry, session, "scene.save", Value::Null);
    let ours = on_disk(west);
    assert!(ours.as_ref().is_some_and(|b| *b != theirs), "{mode}: Keep Mine, and the save writes ours");
    sculpt(registry, session);
    std::fs::write(&west_path, &theirs).unwrap();
    let named = json!({"kind": "pluginFile", "path": west_path});
    assert!(registry.execute(session, "edit.reloadFromDisk", &named).is_err(), "{mode}: a kept file needs discard");
    let mut discard = named.clone();
    discard["discard"] = json!(true);
    run(registry, session, "edit.reloadFromDisk", discard);
    assert_eq!(unsaved(session), 0, "{mode}: let go of");
    run(registry, session, "scene.save", Value::Null);
    assert_eq!(on_disk(west), Some(theirs), "{mode}: theirs stays, the plugin reading it");
}

#[test]
fn a_plugin_keeps_files_until_the_scene_is_saved_and_a_stroke_is_one_undo_step_isolated_and_built_in() {
    let _turn = one_at_a_time();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-plugin-kept-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Kept");
    run(&registry, &mut session, "project.new", json!({"path": project, "start": "empty"}));
    let Some(()) = built_plugin(&project, &ground_folder(), "example.ground") else { return };
    run(&registry, &mut session, "project.plugin.add", json!({"path": ground_folder(), "on": true}));
    run(&registry, &mut session, "project.plugin.set", json!({"id": "example.ground", "grant": {"projectFiles": true, "writeProjectFiles": true}}));
    std::fs::write(project.join("bad.heights"), [0_u8; 10]).unwrap();

    let isolated = phase(&registry, &mut session, &project, "isolated");
    bayleaf_engine::plugins::builtin::register(example_ground::bayleaf_plugin()).unwrap();
    let built_in = phase(&registry, &mut session, &project, "builtin");
    assert_eq!(isolated, built_in, "the same results isolated and built in");

    // Keeping a file checks the confinement roots as writing does, before anything is kept.
    let elsewhere = base.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    session.set_confinement(Some(bayleaf_engine::confine::Confinement::new(std::slice::from_ref(&base), &[elsewhere]).unwrap()));
    let refused = registry.execute(&mut session, "example.ground.sculpt", &json!({"points": [[0, 0]]}));
    assert!(refused.is_err() && unsaved(&session) == 0, "a file outside the roots is refused: {refused:?}");
    session.set_confinement(None);
    std::fs::remove_dir_all(&base).ok();
}

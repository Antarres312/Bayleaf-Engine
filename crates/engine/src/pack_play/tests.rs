//! Content packs while the game plays, through commands as an agent drives them: Play with packs
//! as exported in the editor, and an exported game whose packs load on worker threads.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::pack::SHELF_TURN;
use crate::{CommandRegistry, Session};

fn run(registry: &CommandRegistry, session: &mut Session, id: &str, params: Value) -> Value {
    registry.execute(session, id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e:?}"))
}

fn write(dir: &Path, path: &str, text: &str) {
    let file = dir.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

/// A visual script: `start` runs Load Pack `pack` when given; On Pack Loaded logs `said` with the
/// pack's progress, and On Start logs `started`.
fn script(file: &Path, pack: Option<&str>, said: &str, started: &str) {
    use bayleaf_graph::{Graph, Link, PinRef};
    let catalog = &bayleaf_script::visual::CATALOG;
    let mut graph = Graph::empty(catalog);
    let start = graph.add_node(catalog, "start", [0.0, 0.0]).unwrap();
    let log_start = graph.add_node(catalog, "log", [0.0, 0.0]).unwrap();
    graph.set_value(catalog, log_start, "message", json!(started)).unwrap();
    graph.connect(catalog, Link { from: PinRef::new(start, "then"), to: PinRef::new(log_start, "run") }).unwrap();
    if let Some(pack) = pack {
        let load = graph.add_node(catalog, "loadPack", [0.0, 0.0]).unwrap();
        graph.set_value(catalog, load, "pack", json!(pack)).unwrap();
        graph.connect(catalog, Link { from: PinRef::new(log_start, "then"), to: PinRef::new(load, "run") }).unwrap();
        let arrived = graph.add_node(catalog, "packLoaded", [0.0, 0.0]).unwrap();
        let progress = graph.add_node(catalog, "packProgress", [0.0, 0.0]).unwrap();
        graph.set_value(catalog, progress, "pack", json!(pack)).unwrap();
        let log = graph.add_node(catalog, "log", [0.0, 0.0]).unwrap();
        graph.set_value(catalog, log, "message", json!(said)).unwrap();
        graph.connect(catalog, Link { from: PinRef::new(arrived, "then"), to: PinRef::new(log, "run") }).unwrap();
        graph.connect(catalog, Link { from: PinRef::new(progress, "progress"), to: PinRef::new(log, "value") }).unwrap();
    }
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, graph.to_json()).unwrap();
}

/// A project with two packs: Characters (a prefab, its material and picture) and Forest (a visual
/// script); `levels/two.bscene` shows the material and lists Characters, `levels/woods.bscene`
/// runs the Forest script and lists none. The project's first scene is open.
fn project(name: &str) -> (CommandRegistry, Session, PathBuf) {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-pack-play-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    run(&registry, &mut session, "project.new", json!({"path": dir}));
    let main = session.scene_path().unwrap().to_path_buf();
    write(&dir, "chars/b.bprefab", r#"{"objects": [{"components": {"mesh": {"material": "chars/b.bmaterial"}}}]}"#);
    write(&dir, "chars/b.bmaterial", r#"{"nodes": [{"values": {"image": "chars/b.png"}}]}"#);
    write(&dir, "chars/b.png", &"a picture of a character ".repeat(4000));
    script(&dir.join("forest/mover.bscript"), None, "", "forest ran");
    std::fs::create_dir_all(dir.join("levels")).unwrap();
    run(&registry, &mut session, "scene.new", json!({}));
    run(
        &registry,
        &mut session,
        "scene.object.create",
        json!({"name": "Hero", "components": {"mesh": {"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5, "material": "chars/b.bmaterial"}}}),
    );
    run(&registry, &mut session, "scene.saveAs", json!({"path": dir.join("levels/two.bscene")}));
    run(&registry, &mut session, "scene.new", json!({}));
    run(&registry, &mut session, "scene.object.create", json!({"name": "Tree", "components": {"scripts": [{"module": "forest/mover.bscript"}]}}));
    run(&registry, &mut session, "scene.saveAs", json!({"path": dir.join("levels/woods.bscene")}));
    run(&registry, &mut session, "scene.open", json!({"path": main}));
    run(&registry, &mut session, "pack.create", json!({"name": "Characters"}));
    run(&registry, &mut session, "pack.create", json!({"name": "Forest"}));
    run(&registry, &mut session, "pack.tag", json!({"files": ["chars/b.bprefab", "chars/b.bmaterial"], "pack": "Characters"}));
    // Level two lists Characters (scene.settings.set on the open scene, then saved).
    run(&registry, &mut session, "scene.open", json!({"path": dir.join("levels/two.bscene")}));
    run(&registry, &mut session, "scene.settings.set", json!({"packs": ["Characters"]}));
    run(&registry, &mut session, "scene.save", json!({}));
    run(&registry, &mut session, "scene.open", json!({"path": main}));
    run(&registry, &mut session, "pack.tag", json!({"files": ["forest/mover.bscript"], "pack": "Forest"}));
    (registry, session, dir)
}

fn pack<'a>(status: &'a Value, name: &str) -> &'a Value {
    status["packs"].as_array().and_then(|packs| packs.iter().find(|p| p["name"] == name)).unwrap_or_else(|| panic!("no {name}: {status}"))
}

fn said(session: &Session, part: &str) -> usize {
    session.console().iter().filter(|l| l.text.contains(part)).count()
}

#[test]
fn play_with_packs_as_exported_reads_only_what_the_loaded_packs_hold_and_a_scene_keeps_its_packs() {
    let _turn = SHELF_TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (registry, mut session, dir) = project("as-exported");
    let r = &registry;
    assert_eq!(run(r, &mut session, "play.packsAsExported", json!({"on": true}))["on"], true);
    run(r, &mut session, "play.start", json!({}));
    let status = run(r, &mut session, "pack.status", json!({}));
    assert!(status["offered"] == true && status["asExported"] == true, "{status}");
    assert_eq!(pack(&status, "Forest")["state"], "unloaded");

    // A scene the base holds runs a script only Forest holds: the console names the file and the pack.
    run(r, &mut session, "play.scene.load", json!({"path": "levels/woods.bscene", "additive": true}));
    run(r, &mut session, "play.step", json!({"seconds": 0.1}));
    assert!(said(&session, "forest/mover.bscript is in the pack Forest") > 0, "{:?}", session.console());
    assert_eq!(said(&session, "forest ran"), 0, "the script was not there to run");
    run(r, &mut session, "play.scene.unload", json!({"path": "levels/woods.bscene"}));

    // Loaded by hand, its script is there.
    let loaded = run(r, &mut session, "pack.load", json!({"name": "Forest"}));
    assert_eq!(loaded["state"], "loaded", "{loaded}");
    run(r, &mut session, "play.scene.load", json!({"path": "levels/woods.bscene", "additive": true}));
    run(r, &mut session, "play.step", json!({"seconds": 0.1}));
    assert_eq!(said(&session, "forest ran"), 1, "{:?}", session.console());

    // A scene that lists Characters holds it; unloading it by hand is refused, naming the scene.
    let added = run(r, &mut session, "play.scene.load", json!({"path": "levels/two.bscene", "additive": true}));
    assert_eq!(added["waiting"], false, "in the editor the packs are there at once: {added}");
    let status = run(r, &mut session, "pack.status", json!({"name": "Characters"}));
    assert_eq!(pack(&status, "Characters")["holders"], json!(["scene levels/two.bscene"]));
    run(r, &mut session, "pack.load", json!({"name": "Characters"}));
    let refused = registry.execute(&mut session, "pack.unload", &json!({"name": "Characters"})).unwrap_err().to_string();
    assert!(refused.contains("levels/two.bscene"), "{refused}");
    run(r, &mut session, "play.scene.unload", json!({"path": "levels/two.bscene"}));
    assert_eq!(run(r, &mut session, "pack.unload", json!({"name": "Characters"}))["unloaded"], json!(["Characters"]));
    assert!(registry.execute(&mut session, "pack.load", &json!({"name": "Nowhere"})).is_err(), "a pack the game does not have");

    // What a view keeps is counted by the pack holding each file, for the profiler.
    let kept = |path: &str, bytes| crate::pack_play::Kept { path: dir.join(path), kind: "image", bytes };
    session.report_kept(vec![kept("chars/b.bmaterial", 100), kept("forest/mover.bscript", 30), kept("forest/other.png", 7)]);
    let memory = run(r, &mut session, "pack.status", json!({}))["memory"].clone();
    let of = |name: Value| memory.as_array().unwrap().iter().find(|m| m["pack"] == name).cloned().unwrap_or_default();
    assert_eq!((of(json!("Characters"))["bytes"].as_u64(), of(json!("Forest"))["images"].as_u64()), (Some(100), Some(1)), "{memory}");
    assert_eq!(of(Value::Null)["bytes"], 7, "a file in no named pack counts in the base: {memory}");

    // Stopping gives every file back.
    run(r, &mut session, "play.stop", json!({}));
    assert!(bayleaf_core::files::read(dir.join("forest").join("mover.bscript")).is_ok());
    assert!(!crate::pack::offered(&dir));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn play_with_packs_as_exported_puts_files_two_packs_hold_into_their_shared_pack_when_the_project_chooses() {
    let _turn = SHELF_TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (registry, mut session, dir) = project("as-exported-shared");
    let r = &registry;
    // Forest's own material shows the character's picture too: Characters and Forest both hold it.
    write(&dir, "forest/bark.bmaterial", r#"{"nodes": [{"values": {"image": "chars/b.png"}}]}"#);
    run(r, &mut session, "pack.tag", json!({"files": ["forest/bark.bmaterial"], "pack": "Forest"}));
    run(r, &mut session, "pack.sharedFiles", json!({"mode": "sharedPack"}));
    run(r, &mut session, "play.packsAsExported", json!({"on": true}));
    run(r, &mut session, "play.start", json!({}));
    let shared = "Shared by Characters and Forest";
    let status = run(r, &mut session, "pack.status", json!({}));
    assert_eq!(pack(&status, shared)["state"], "unloaded", "{status}");
    assert!(pack(&status, "Forest")["buildsOn"].as_array().unwrap().contains(&json!(shared)), "{status}");
    let picture = dir.join("chars").join("b.png");
    let shut = bayleaf_core::files::read(&picture).unwrap_err().to_string();
    assert!(shut.contains(shared), "the gate names the shared pack: {shut}");

    // Loading either pack brings the shared one: the picture is there, and stays while the other holds it.
    run(r, &mut session, "pack.load", json!({"name": "Forest"}));
    assert_eq!(pack(&run(r, &mut session, "pack.status", json!({})), shared)["state"], "loaded");
    assert!(bayleaf_core::files::read(&picture).is_ok());
    run(r, &mut session, "pack.load", json!({"name": "Characters"}));
    run(r, &mut session, "pack.unload", json!({"name": "Forest"}));
    assert!(bayleaf_core::files::read(&picture).is_ok(), "Characters still holds the shared pack");
    run(r, &mut session, "play.stop", json!({}));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn without_packs_as_exported_every_file_is_there_and_packs_read_as_loaded() {
    let _turn = SHELF_TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (registry, mut session, dir) = project("all-there");
    let r = &registry;
    run(r, &mut session, "play.start", json!({}));
    let loaded = run(r, &mut session, "pack.load", json!({"name": "Forest"}));
    assert!(loaded["offered"] == false && loaded["note"].is_string(), "it says why nothing loads: {loaded}");
    run(r, &mut session, "play.scene.load", json!({"path": "levels/woods.bscene", "additive": true}));
    run(r, &mut session, "play.step", json!({"seconds": 0.1}));
    assert_eq!(said(&session, "forest ran"), 1, "{:?}", session.console());
    run(r, &mut session, "play.stop", json!({}));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_exported_game_loads_packs_in_the_background_and_a_scene_starts_when_its_packs_are_there() {
    let _turn = SHELF_TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (registry, mut session, dir) = project("exported");
    let r = &registry;
    // The start scene's script loads Forest ahead and says how far it is once it arrived.
    script(&dir.join("hub.bscript"), Some("Forest"), "forest progress", "hub started");
    run(r, &mut session, "scene.object.create", json!({"name": "Hub", "components": {"scripts": [{"module": "hub.bscript"}]}}));
    run(r, &mut session, "scene.save", json!({}));
    let out = dir.with_extension("out");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    let player = out.join("player-program");
    std::fs::write(&player, [b"the player".as_slice(), &crate::export::FORMATS].concat()).unwrap();
    run(r, &mut session, "project.export", json!({"folder": out, "player": player}));

    // As the player starts the game: its packs offered, the project opened, play started.
    let name = dir.file_name().unwrap().to_string_lossy().into_owned();
    let program = out.join(&name).join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    let project = crate::export::packaged_game(&program, None).unwrap();
    let mut game = Session::default();
    run(r, &mut game, "project.open", json!({"path": project}));
    run(r, &mut game, "play.start", json!({}));
    run(r, &mut game, "play.step", json!({"seconds": 0.1}));
    let waited = run(r, &mut game, "pack.wait", json!({"name": "Forest"}));
    assert_eq!(waited["done"], true, "{waited}");
    let forest = pack(&waited, "Forest");
    assert!(forest["state"] == "loaded" && forest["progress"] == 1.0 && forest["holders"] == json!([crate::pack::BY_HAND]), "{forest}");
    assert!(game.console().iter().any(|l| l.text.contains("forest progress") && l.text.contains('1')), "the script heard it arrive: {:?}", game.console());

    // Level two takes the playing scene's place once Characters is there; meanwhile the hub plays on.
    let asked = run(r, &mut game, "play.scene.load", json!({"path": "levels/two.bscene"}));
    if asked["waiting"] == true {
        assert_eq!(asked["packs"], json!(["Characters"]), "{asked}");
        let status = run(r, &mut game, "pack.status", json!({}));
        assert_eq!(status["waiting"][0]["scene"], "levels/two.bscene", "{status}");
        let progress = status["waiting"][0]["progress"].as_f64().unwrap();
        assert!((0.0..=1.0).contains(&progress), "{status}");
        assert!(game.scene().world_matrices().iter().any(|(id, _)| game.scene().name(*id) == Some("Hub")), "the hub plays on");
        run(r, &mut game, "pack.wait", json!({}));
    }
    assert!(game.scene().world_matrices().iter().any(|(id, _)| game.scene().name(*id) == Some("Hero")), "level two started");
    let status = run(r, &mut game, "pack.status", json!({}));
    assert!(status["waiting"].as_array().is_some_and(Vec::is_empty), "{status}");
    assert_eq!(pack(&status, "Characters")["holders"], json!(["scene levels/two.bscene"]));
    let refused = registry.execute(&mut game, "pack.unload", &json!({"name": "Characters"})).unwrap_err().to_string();
    assert!(refused.contains("levels/two.bscene"), "{refused}");
    let picture = crate::uses::inside(project.parent().unwrap(), "chars/b.png");
    assert!(bayleaf_core::files::is_file(&picture), "its files are there");
    assert_eq!(run(r, &mut game, "pack.unload", json!({"name": "Forest"}))["unloaded"], json!(["Forest"]));

    run(r, &mut game, "play.stop", json!({}));
    crate::pack::withdraw();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&out);
}

/// Budgets above the most a project may set are refused, and a project's budgets reach play.
#[test]
fn memory_budgets_are_project_settings_play_reads() {
    let _turn = SHELF_TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (registry, mut session, dir) = project("budgets");
    let r = &registry;
    let mut settings = run(r, &mut session, "project.settings", json!({}))["settings"].clone();
    settings["game"]["memory"] = json!({"images": crate::project_cmds::MAX_BUDGET_MB + 1});
    assert!(registry.execute(&mut session, "project.settings.set", &json!({"settings": settings})).is_err(), "too large");
    settings["game"]["memory"] = json!({"images": 64, "sounds": 16});
    run(r, &mut session, "project.settings.set", json!({"settings": settings}));
    run(r, &mut session, "play.start", json!({}));
    let budgets = session.memory_budgets().unwrap();
    assert!(budgets.images > budgets.sounds && budgets.models == 0, "{budgets:?}");
    run(r, &mut session, "play.stop", json!({}));
    assert!(session.memory_budgets().is_none(), "only while playing");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A pack loaded by hand itself and also below another pack loaded by hand stays while either
/// holds it; one held only through another cannot be unloaded on its own.
#[test]
fn a_pack_stays_while_it_is_held_directly_or_through_a_pack_that_builds_on_it() {
    let _turn = SHELF_TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (registry, mut session, dir) = project("holds");
    let r = &registry;
    run(r, &mut session, "pack.buildsOn", json!({"name": "Forest", "packs": ["Characters"]}));
    run(r, &mut session, "play.packsAsExported", json!({"on": true}));
    run(r, &mut session, "play.start", json!({}));
    let picture = dir.join("chars").join("b.png");
    let state = |session: &mut Session, name: &str| pack(&run(r, session, "pack.status", json!({})), name).clone();

    // Loaded by hand itself, then below Forest loaded by hand: unloading Forest leaves it.
    run(r, &mut session, "pack.load", json!({"name": "Characters"}));
    run(r, &mut session, "pack.load", json!({"name": "Forest"}));
    assert_eq!(state(&mut session, "Characters")["heldThrough"], json!(["Forest"]));
    assert_eq!(run(r, &mut session, "pack.unload", json!({"name": "Forest"}))["unloaded"], json!(["Forest"]));
    let characters = state(&mut session, "Characters");
    assert!(characters["state"] == "loaded" && characters["holders"] == json!([crate::pack::BY_HAND]), "{characters}");
    assert!(characters["heldThrough"].as_array().is_some_and(Vec::is_empty), "{characters}");
    assert!(bayleaf_core::files::read(&picture).is_ok(), "its files are still there");

    // The other way round: let go of itself first, it stays while Forest builds on it.
    run(r, &mut session, "pack.load", json!({"name": "Forest"}));
    let first = run(r, &mut session, "pack.unload", json!({"name": "Characters"}));
    assert!(first["unloaded"].as_array().is_some_and(Vec::is_empty) && first["stays"].as_str().is_some_and(|s| s.contains("Forest")), "{first}");
    assert_eq!(state(&mut session, "Characters")["state"], "loaded");
    // Held only through Forest now, it is not unloaded on its own.
    let refused = registry.execute(&mut session, "pack.unload", &json!({"name": "Characters"})).unwrap_err().to_string();
    assert!(refused.contains("Forest"), "{refused}");
    let both = run(r, &mut session, "pack.unload", json!({"name": "Forest"}));
    let mut gone: Vec<String> = serde_json::from_value(both["unloaded"].clone()).unwrap();
    gone.sort();
    assert_eq!(gone, ["Characters", "Forest"], "{both}");
    assert!(bayleaf_core::files::read(&picture).is_err(), "nothing holds Characters any more");
    run(r, &mut session, "play.stop", json!({}));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Exports the project in `dir` (its open scene saved). Returns the export's folder and the game's
/// program in it.
fn export(registry: &CommandRegistry, session: &mut Session, dir: &Path) -> (PathBuf, PathBuf) {
    let out = dir.with_extension("out");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    let player = out.join("player-program");
    std::fs::write(&player, [b"the player".as_slice(), &crate::export::FORMATS].concat()).unwrap();
    run(registry, session, "project.export", json!({"folder": out, "player": player}));
    let name = dir.file_name().unwrap().to_string_lossy().into_owned();
    let program = out.join(&name).join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    (out, program)
}

/// Opens the exported game as its player does: the packs offered, the project opened in a new
/// session. Returns the session and the game's folder.
fn open_game(registry: &CommandRegistry, program: &Path) -> (Session, PathBuf) {
    let project = crate::export::packaged_game(program, None).unwrap();
    let mut game = Session::default();
    run(registry, &mut game, "project.open", json!({"path": project}));
    (game, project.parent().unwrap().to_path_buf())
}

/// A Streamed Area whose scene lists a pack, in an exported game: the pack loads before the area's
/// scene is read, and is let go when the area goes.
#[cfg(feature = "streaming")]
#[test]
fn a_streamed_area_loads_its_scenes_packs_before_reading_it_and_lets_them_go_when_it_goes() {
    let _turn = SHELF_TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (registry, mut session, dir) = project("streamed");
    let r = &registry;
    let main = session.scene_path().unwrap().to_path_buf();
    // The area's scene shows the character's material and lists Characters.
    run(r, &mut session, "scene.new", json!({}));
    run(
        r,
        &mut session,
        "scene.object.create",
        json!({"name": "Visitor", "components": {"mesh": {"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5, "material": "chars/b.bmaterial"}}}),
    );
    std::fs::create_dir_all(dir.join("cells")).unwrap();
    run(r, &mut session, "scene.saveAs", json!({"path": dir.join("cells/near.bscene")}));
    run(r, &mut session, "scene.settings.set", json!({"packs": ["Characters"]}));
    run(r, &mut session, "scene.save", json!({}));
    run(r, &mut session, "scene.open", json!({"path": main}));
    let place = |x: f64| json!({"position": [x, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]});
    let camera = serde_json::to_value(bayleaf_scene::components::Camera::default()).unwrap();
    run(r, &mut session, "scene.object.create", json!({"name": "Eye", "components": {"transform": place(0.0), "camera": camera}}));
    let area = json!({"streamedArea": {"scene": "cells/near.bscene", "loadDistance": 10, "keepMargin": 1}, "transform": place(0.0)});
    let cell = run(r, &mut session, "scene.object.create", json!({"name": "Cell", "components": area}))["id"].clone();
    run(r, &mut session, "scene.save", json!({}));
    let (out, program) = export(r, &mut session, &dir);
    let (mut game, folder) = open_game(r, &program);
    let picture = crate::uses::inside(&folder, "chars/b.png");

    run(r, &mut game, "play.start", json!({}));
    run(r, &mut game, "stream.wait", json!({}));
    let areas = run(r, &mut game, "stream.areas", json!({}));
    assert_eq!(areas["areas"][0]["state"], "here", "the area came once its pack was there: {areas}");
    let status = run(r, &mut game, "pack.status", json!({"name": "Characters"}));
    assert_eq!(pack(&status, "Characters")["holders"], json!(["scene cells/near.bscene"]), "{status}");
    assert_eq!(said(&game, "is in the pack"), 0, "nothing was read before its pack came: {:?}", game.console());
    assert!(bayleaf_core::files::is_file(&picture), "the pack's files are there");
    assert!(game.scene().world_matrices().iter().any(|(id, _)| game.scene().name(*id) == Some("Visitor")));

    // The area moves far from every camera: it goes, and Characters with it.
    run(r, &mut game, "scene.component.set", json!({"id": cell, "component": "transform", "value": place(5000.0)}));
    run(r, &mut game, "play.step", json!({"seconds": 0.02}));
    let areas = run(r, &mut game, "stream.areas", json!({}));
    assert_eq!(areas["areas"][0]["state"], "away", "{areas}");
    let status = run(r, &mut game, "pack.status", json!({"name": "Characters"}));
    assert_eq!(pack(&status, "Characters")["state"], "unloaded", "{status}");
    assert!(!bayleaf_core::files::is_file(&picture), "its files are freed");

    run(r, &mut game, "play.stop", json!({}));
    crate::pack::withdraw();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&out);
}

/// A visual script that, as it starts, logs how many scenes the packs added later hold, the first
/// one and its pack (Added Scenes).
fn added_scenes_script(file: &Path) {
    use bayleaf_graph::{Graph, Link, PinRef};
    let catalog = &bayleaf_script::visual::CATALOG;
    let mut graph = Graph::empty(catalog);
    let start = graph.add_node(catalog, "start", [0.0, 0.0]).unwrap();
    let added = graph.add_node(catalog, "addedScenes", [0.0, 0.0]).unwrap();
    let mut after = PinRef::new(start, "then");
    for (message, pin, into) in [("first added", "scene", "text"), ("added count", "count", "value"), ("added pack", "pack", "text")] {
        let log = graph.add_node(catalog, "log", [0.0, 0.0]).unwrap();
        graph.set_value(catalog, log, "message", json!(message)).unwrap();
        graph.connect(catalog, Link { from: after, to: PinRef::new(log, "run") }).unwrap();
        graph.connect(catalog, Link { from: PinRef::new(added, pin), to: PinRef::new(log, into) }).unwrap();
        after = PinRef::new(log, "then");
    }
    std::fs::write(file, graph.to_json()).unwrap();
}

/// A game exported without named packs whose scenes list packs (which the export ignores) still
/// starts and loads them once a packs folder of packs added later is beside it; a scene of an added
/// pack that needs a pack the game does not have says which.
#[test]
fn a_game_without_named_packs_that_gains_added_packs_ignores_its_own_scenes_lists() {
    let _turn = SHELF_TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (registry, mut session, dir) = project("gains-packs");
    let r = &registry;
    run(r, &mut session, "pack.delete", json!({"name": "Characters"}));
    run(r, &mut session, "pack.delete", json!({"name": "Forest"}));
    // The start scene and level two list a pack the project does not name (their files written so
    // elsewhere: the editor names only the project's packs).
    let main = session.scene_path().unwrap().to_path_buf();
    for scene in [main.clone(), dir.join("levels/two.bscene")] {
        let mut doc: Value = serde_json::from_slice(&std::fs::read(&scene).unwrap()).unwrap();
        doc["settings"]["packs"] = json!(["Ghost"]);
        std::fs::write(&scene, serde_json::to_vec(&doc).unwrap()).unwrap();
    }
    run(r, &mut session, "scene.open", json!({"path": main}));
    // The start scene lists the scenes of packs added later, as a menu of extra levels would.
    added_scenes_script(&dir.join("menu.bscript"));
    run(r, &mut session, "scene.object.create", json!({"name": "Menu", "components": {"scripts": [{"module": "menu.bscript"}]}}));
    run(r, &mut session, "scene.save", json!({}));
    let (out, program) = export(r, &mut session, &dir);
    let game_dir = program.parent().unwrap().to_path_buf();
    // The project then stops listing it, as its export check asks once it names packs.
    for scene in [main.clone(), dir.join("levels/two.bscene")] {
        let mut doc: Value = serde_json::from_slice(&std::fs::read(&scene).unwrap()).unwrap();
        doc["settings"]["packs"] = json!([]);
        std::fs::write(&scene, serde_json::to_vec(&doc).unwrap()).unwrap();
    }
    run(r, &mut session, "scene.open", json!({"path": main}));
    assert!(!game_dir.join(crate::pack::PACKS_FOLDER).exists(), "a game without named packs has no packs folder");

    // Made after the game shipped: a bonus level in a pack of its own, and one that needs a pack
    // that was not installed.
    run(r, &mut session, "pack.create", json!({"name": "Bonus"}));
    run(r, &mut session, "pack.create", json!({"name": "Extra"}));
    for (level, packs) in [("bonus", json!([])), ("lost", json!(["Extra"]))] {
        run(r, &mut session, "scene.new", json!({}));
        run(r, &mut session, "scene.object.create", json!({"name": level}));
        run(r, &mut session, "scene.saveAs", json!({"path": dir.join(format!("levels/{level}.bscene"))}));
        run(r, &mut session, "scene.settings.set", json!({"packs": packs}));
        run(r, &mut session, "scene.save", json!({}));
    }
    run(r, &mut session, "pack.tag", json!({"files": ["levels/bonus.bscene", "levels/lost.bscene"], "pack": "Bonus"}));
    run(r, &mut session, "project.export.pack", json!({"pack": "Bonus", "folder": game_dir.join(crate::pack::PACKS_FOLDER)}));

    // The game starts: its own scenes' lists are ignored, as they were before the packs came.
    let (mut game, _) = open_game(r, &program);
    run(r, &mut game, "play.start", json!({}));
    let listed = |part: &str| game.console().iter().any(|l| l.text.contains(part));
    assert!(listed("first added levels/bonus.bscene") && listed("added count 2") && listed("added pack Bonus"), "{:?}", game.console());
    let two = run(r, &mut game, "play.scene.load", json!({"path": "levels/two.bscene", "additive": true}));
    assert_eq!(two["waiting"], false, "{two}");
    let bonus = run(r, &mut game, "play.scene.load", json!({"path": "levels/bonus.bscene", "additive": true}));
    if bonus["waiting"] == true {
        run(r, &mut game, "pack.wait", json!({}));
    }
    assert!(game.scene().world_matrices().iter().any(|(id, _)| game.scene().name(*id) == Some("bonus")), "the added level came with its pack");
    let lost = registry.execute(&mut game, "play.scene.load", &json!({"path": "levels/lost.bscene", "additive": true}));
    let lost = match lost {
        Err(e) => e.to_string(),
        Ok(asked) => {
            assert_eq!(asked["waiting"], true, "{asked}");
            run(r, &mut game, "pack.wait", json!({}));
            game.console().iter().map(|l| l.text.clone()).collect::<Vec<_>>().join("\n")
        }
    };
    assert!(lost.contains("Extra") && lost.contains("does not have"), "it names the pack: {lost}");
    run(r, &mut game, "play.stop", json!({}));
    crate::pack::withdraw();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&out);
}

/// While the game plays, a memory budget lets go of the images nothing draws any more, those drawn
/// longest ago first, but never one the frame drawing now shows: pictures drawn with `scene.render`
/// while playing keep what they read as a game's view does.
#[test]
fn a_memory_budget_lets_go_of_images_no_longer_drawn_while_playing() {
    let _turn = SHELF_TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (registry, mut session, dir) = project("budget-play");
    let r = &registry;
    // Two pictures of about 1.4 MB each in memory, and a budget of 2 MB: one fits, not both.
    let side = 600;
    for (name, shade) in [("a", 40u8), ("b", 200u8)] {
        let image = bayleaf_render::Image { width: side, height: side, pixels: [shade, 90, 160, 255].repeat((side * side) as usize) };
        std::fs::create_dir_all(dir.join("big")).unwrap();
        image.write_png(&dir.join(format!("big/{name}.png"))).unwrap();
    }
    let mut settings = run(r, &mut session, "project.settings", json!({}))["settings"].clone();
    settings["game"]["memory"] = json!({"images": 2});
    run(r, &mut session, "project.settings.set", json!({"settings": settings}));
    let sprite = |image: &str| {
        let mut sprite = serde_json::to_value(bayleaf_scene::components::Sprite::default()).unwrap();
        sprite["image"] = json!(image);
        sprite
    };
    let id = run(r, &mut session, "scene.object.create", json!({"name": "Picture", "components": {"sprite": sprite("big/a.png")}}))["id"].clone();
    run(r, &mut session, "play.start", json!({}));
    let kept = |session: &mut Session| {
        let memory = run(r, session, "pack.status", json!({}))["memory"].clone();
        memory
            .as_array()
            .unwrap()
            .iter()
            .map(|m| (m["images"].as_u64().unwrap_or(0), m["bytes"].as_u64().unwrap_or(0)))
            .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
    };
    let draw = |session: &mut Session| registry.execute(session, "scene.render", &json!({"width": 16, "height": 16}));
    match draw(&mut session) {
        Err(e) if std::env::var_os("BAYLEAF_GPU_REQUIRED").is_none() && e.to_string().contains("no usable graphics adapter") => {
            return eprintln!("no GPU, skipped: {e}");
        }
        drawn => drawn.map(|_| ()).unwrap(),
    }
    let (images, one) = kept(&mut session);
    assert!(images == 1 && one > 1 << 20, "the picture drawn is kept: {images} images, {one} bytes");

    // Another picture in its place: both are more than the budget, so the one no longer drawn goes.
    run(r, &mut session, "scene.component.set", json!({"id": id, "component": "sprite", "value": sprite("big/b.png")}));
    draw(&mut session).unwrap();
    let (images, bytes) = kept(&mut session);
    assert!(images == 1 && bytes <= 2 << 20, "only the picture drawn now stays: {images} images, {bytes} bytes");
    run(r, &mut session, "play.stop", json!({}));
    let _ = std::fs::remove_dir_all(&dir);
}

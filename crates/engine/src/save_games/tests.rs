use bayleaf_core::StableId;
use bayleaf_scene::Scene;
use bayleaf_scene::components::Transform;
use serde_json::{Value, json};

use crate::{CommandRegistry, Session};

/// A hero's script: each step takes 1 from its properties `health` and `mana` and keeps both in
/// the game's values; counts the loads it hears of (`loads`); saves to, loads and deletes the
/// slot "Quick" when told to (quickSave, quickLoad, quickDelete).
fn hero_wasm() -> Vec<u8> {
    wat::parse_str(
        r#"(module
            (import "bayleaf" "property" (func $prop (param i32 i32) (result f32)))
            (import "bayleaf" "property_set" (func $pset (param i32 i32 f32 f32 f32) (result i32)))
            (import "bayleaf" "state_get" (func $sget (param i32 i32 i32 i32 i32) (result i32)))
            (import "bayleaf" "state_set" (func $sset (param i32 i32 i32 i32 f64) (result i32)))
            (import "bayleaf" "message_is" (func $is (param i32 i32) (result i32)))
            (import "bayleaf" "save_slot" (func $save (param i32 i32 i32 i32 i32) (result i32)))
            (import "bayleaf" "load_slot" (func $load (param i32 i32) (result i32)))
            (import "bayleaf" "delete_slot" (func $delete (param i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 100) "health")
            (data (i32.const 120) "mana")
            (data (i32.const 140) "gameLoaded")
            (data (i32.const 160) "loads")
            (data (i32.const 180) "quickSave")
            (data (i32.const 200) "quickLoad")
            (data (i32.const 220) "Quick")
            (data (i32.const 240) "by a script")
            (data (i32.const 260) "quickDelete")
            (func (export "bayleaf_abi") (result i32) i32.const 1)
            (func $down (param $at i32) (param $len i32) (local $v f32)
              (local.set $v (f32.sub (call $prop (local.get $at) (local.get $len)) (f32.const 1)))
              (drop (call $pset (local.get $at) (local.get $len) (local.get $v) (f32.const 0) (f32.const 0)))
              (drop (call $sset (i32.const 0) (i32.const 0) (local.get $at) (local.get $len) (f64.promote_f32 (local.get $v)))))
            (func (export "bayleaf_update") (param $dt f32)
              (call $down (i32.const 100) (i32.const 6))
              (call $down (i32.const 120) (i32.const 4)))
            (func (export "bayleaf_message") (param $value f32)
              (if (call $is (i32.const 140) (i32.const 10))
                (then
                  (f64.store (i32.const 300) (f64.const 0))
                  (drop (call $sget (i32.const 0) (i32.const 0) (i32.const 160) (i32.const 5) (i32.const 300)))
                  (drop (call $sset (i32.const 0) (i32.const 0) (i32.const 160) (i32.const 5) (f64.add (f64.load (i32.const 300)) (f64.const 1))))))
              (if (call $is (i32.const 180) (i32.const 9))
                (then (drop (call $save (i32.const 220) (i32.const 5) (i32.const 240) (i32.const 11) (i32.const 0)))))
              (if (call $is (i32.const 200) (i32.const 9))
                (then (drop (call $load (i32.const 220) (i32.const 5)))))
              (if (call $is (i32.const 260) (i32.const 11))
                (then (drop (call $delete (i32.const 220) (i32.const 5)))))))"#,
    )
    .unwrap()
}

struct Game {
    registry: CommandRegistry,
    session: Session,
    dir: std::path::PathBuf,
    hero: StableId,
    lamp: StableId,
    chest: StableId,
}

fn id_of(result: &Value) -> StableId {
    StableId::parse_hex(result["id"].as_str().unwrap()).unwrap()
}

/// A project whose saved scene has a Hero (a Saved Object keeping its transform and the script
/// property health), a Lamp no save keeps, and a Chest that stays removed once it is; and a prefab
/// Coin whose copies are kept.
fn game(name: &str, modules: &[&str]) -> Game {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-save-games-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    registry.execute(&mut session, "project.new", &json!({"path": dir, "start": "empty", "modules": modules})).unwrap();
    std::fs::write(dir.join("hero.wasm"), hero_wasm()).unwrap();
    let create = |session: &mut Session, params: Value| id_of(&registry.execute(session, "scene.object.create", &params).unwrap());
    let hero = create(
        &mut session,
        json!({"name": "Hero", "components": {
            "savedObject": {"allProperties": false, "properties": ["health"]},
            "scripts": [{"module": "hero.wasm", "properties": {"health": 100, "mana": 50}}]
        }}),
    );
    let lamp = create(&mut session, json!({"name": "Lamp"}));
    let chest = create(&mut session, json!({"name": "Chest", "components": {"savedObject": {"staysRemoved": true}}}));
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("scenes/level.bscene")})).unwrap();
    let mut coin = Scene::new();
    let root = coin.create_object(None, "Coin").unwrap();
    coin.add_component(root, "savedObject").unwrap();
    coin.create_object(Some(root), "Shine").unwrap();
    let file = json!({"format": crate::prefab_cmds::PREFAB_FORMAT, "version": bayleaf_scene::doc::VERSION, "objects": coin.export(&[root]).unwrap()});
    std::fs::write(dir.join("coin.bprefab"), file.to_string()).unwrap();
    Game { registry, session, dir, hero, lamp, chest }
}

impl Game {
    fn run(&mut self, id: &str, params: Value) -> Result<Value, crate::CommandError> {
        self.registry.execute(&mut self.session, id, &params)
    }

    fn step(&mut self, steps: u32) {
        self.run("play.step", json!({"seconds": 0.1, "steps": steps})).unwrap();
    }

    fn value(&mut self, name: &str) -> Value {
        self.run("game.state", Value::Null).unwrap()["game"][name].clone()
    }

    fn x(&self, id: StableId) -> f64 {
        self.session.scene.get::<Transform>(id).unwrap().position[0]
    }

    fn move_to(&mut self, id: StableId, x: f64) {
        let mut transform = self.session.scene.get::<Transform>(id).cloned().unwrap();
        transform.position = [x, 2.0, 3.0];
        self.session.scene.set(id, transform).unwrap();
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

#[test]
fn a_slot_brings_back_the_objects_it_keeps_their_script_properties_and_the_copies_placed() {
    let mut g = game("round-trip", &[]);
    g.run("play.start", Value::Null).unwrap();
    g.step(5);
    g.move_to(g.hero, 3.0);
    let coin = crate::play::spawn(&mut g.session, "coin.bprefab", [1.0, 2.0, 3.0]).unwrap();
    let shine = g.session.scene.children(Some(coin))[0];
    let gone = crate::play::spawn(&mut g.session, "coin.bprefab", [5.0, 0.0, 0.0]).unwrap();
    g.session.scene.delete_object(gone).unwrap();
    g.session.scene.delete_object(g.chest).unwrap();
    let saved = g.run("save.slot.save", json!({"name": "Slot 1", "label": "The harbour"})).unwrap();
    assert_eq!((saved["objects"].clone(), saved["spawned"].clone(), saved["removed"].clone()), (json!(2), json!(1), json!(1)), "{saved}");
    assert!(g.dir.join("saves/slots/Slot 1.bsave").is_file());
    let listed = g.run("save.slot.list", Value::Null).unwrap();
    assert_eq!(listed["slots"][0]["label"], "The harbour");
    assert_eq!(listed["slots"][0]["scene"], "scenes/level.bscene");
    // A picture is drawn where there is a GPU; without one the slot is saved anyway and says why.
    let pictured = g.run("save.slot.save", json!({"name": "Pictured", "picture": true})).unwrap();
    assert!(pictured["picture"] == true || pictured["pictureProblem"].is_string(), "{pictured}");

    // Everything changes after the save; the load undoes what the slot keeps.
    g.step(3);
    g.move_to(g.hero, 9.0);
    g.move_to(g.lamp, 7.0);
    g.session.scene.delete_object(coin).unwrap();
    let extra = crate::play::spawn(&mut g.session, "coin.bprefab", [0.0, 0.0, 0.0]).unwrap();
    g.run("game.state.set", json!({"name": "score", "value": 10})).unwrap();
    let loaded = g.run("save.slot.load", json!({"name": "Slot 1", "keepScene": true})).unwrap();
    assert_eq!(loaded["problems"], json!([]), "{loaded}");
    assert_eq!(g.x(g.hero), 3.0, "the Hero's transform as saved");
    assert_eq!(g.x(g.lamp), 7.0, "the scene kept: the Lamp, which no save keeps, stays where it went");
    assert!(g.session.scene.contains(coin) && g.session.scene.contains(shine), "the saved copy is placed again with its ids");
    assert_eq!(g.x(coin), 1.0);
    assert!(!g.session.scene.contains(extra), "a copy placed after the save goes");
    assert!(!g.session.scene.contains(g.chest), "the Chest stays removed");
    assert!(g.value("score").is_null(), "the game's values as saved");
    assert_eq!(g.value("health"), 95.0);
    assert_eq!(g.value("loads"), 1.0, "scripts heard of the load");
    g.step(1);
    assert_eq!(g.value("health"), 94.0, "the saved property goes on from where it was");

    // The scene again: the Lamp is back where the scene had it; the kept property is the saved one,
    // the other starts over.
    g.run("save.slot.load", json!({"name": "Slot 1"})).unwrap();
    assert_eq!(g.x(g.lamp), 0.0);
    assert_eq!(g.x(g.hero), 3.0);
    assert!(g.session.scene.contains(coin) && g.session.scene.contains(shine) && !g.session.scene.contains(g.chest));
    g.step(1);
    assert_eq!((g.value("health"), g.value("mana")), (json!(94.0), json!(49.0)), "health as saved, mana as the scene has it");
    g.run("play.stop", Value::Null).unwrap();
    assert!(g.session.scene.contains(g.chest) && !g.session.scene.contains(coin), "stopping restores the scene");
    assert!(!g.session.is_dirty(), "play mode never dirties the scene");
}

#[test]
fn scripts_save_load_and_delete_slots_after_their_step() {
    let mut g = game("scripts", &[]);
    g.run("play.start", Value::Null).unwrap();
    g.step(2);
    g.run("play.message", json!({"name": "quickSave"})).unwrap();
    assert!(g.dir.join("saves/slots/Quick.bsave").is_file());
    let listed = g.session.play.as_ref().unwrap().host.save_slots().list();
    assert_eq!(listed.iter().map(|s| (s.name.as_str(), s.label.as_str())).collect::<Vec<_>>(), [("Quick", "by a script")], "scripts see the new slot");
    g.step(4);
    g.run("play.message", json!({"name": "quickLoad"})).unwrap();
    assert_eq!(g.value("health"), 98.0);
    g.run("play.message", json!({"name": "quickDelete"})).unwrap();
    assert!(!g.dir.join("saves/slots/Quick.bsave").exists());
    assert!(g.session.play.as_ref().unwrap().host.save_slots().list().is_empty());
}

#[test]
fn slot_names_that_leave_the_folder_and_paths_outside_the_confinement_are_refused() {
    let mut g = game("refused", &[]);
    g.run("play.start", Value::Null).unwrap();
    for name in ["../outside", "a/b", "a\\b", "CON", "", ".hidden", "trailing.", &"x".repeat(65), "C:x"] {
        assert!(g.run("save.slot.save", json!({"name": name})).is_err(), "saved to {name:?}");
        assert!(g.run("save.slot.load", json!({"name": name})).is_err(), "loaded {name:?}");
        assert!(g.run("save.slot.delete", json!({"name": name})).is_err(), "deleted {name:?}");
    }
    assert!(!g.dir.join("outside.bsave").exists() && !g.dir.join("saves").exists());
    assert!(g.run("save.slot.save", json!({"name": "ok", "label": "line\nbreak"})).is_err(), "a label with a control character");

    // An agent that may write only the scenes folder may read slots but not save or delete them.
    g.run("save.slot.save", json!({"name": "kept"})).unwrap();
    let scenes = g.dir.join("scenes");
    let confinement = crate::confine::Confinement::new(std::slice::from_ref(&g.dir), std::slice::from_ref(&scenes)).unwrap();
    g.session.set_confinement(Some(confinement));
    assert!(g.run("save.slot.save", json!({"name": "new"})).is_err());
    assert!(!g.dir.join("saves/slots/new.bsave").exists());
    assert!(g.run("save.slot.delete", json!({"name": "kept"})).is_err());
    assert!(g.dir.join("saves/slots/kept.bsave").exists());
    assert_eq!(g.run("save.slot.list", Value::Null).unwrap()["slots"][0]["name"], "kept");
    g.run("save.slot.load", json!({"name": "kept"})).unwrap();
    // Nor may it read slots outside its read folders.
    let confinement = crate::confine::Confinement::new(std::slice::from_ref(&scenes), std::slice::from_ref(&scenes)).unwrap();
    g.session.set_confinement(Some(confinement));
    assert!(g.run("save.slot.list", Value::Null).is_err());
    assert!(g.run("save.slot.load", json!({"name": "kept"})).is_err());
    g.session.set_confinement(None);
}

#[test]
fn slots_from_newer_engines_and_broken_files_say_why_and_load_nothing() {
    let mut g = game("broken", &[]);
    let folder = g.dir.join("saves/slots");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("Newer.bsave"), r#"{"format": "bayleaf.save", "version": 2, "savedAt": "2026-12-15T10:30:00Z"}"#).unwrap();
    std::fs::write(folder.join("Broken.bsave"), "not json").unwrap();
    let elsewhere = format!(
        r#"{{"format": "bayleaf.save", "version": 1, "savedAt": "2026-12-15T10:30:00Z", "objects": [{{"id": "{}", "components": {{}}}}]}}"#,
        StableId::random().unwrap()
    );
    std::fs::write(folder.join("Elsewhere.bsave"), elsewhere).unwrap();
    let listed = g.run("save.slot.list", Value::Null).unwrap();
    let problem =
        |name: &str| listed["slots"].as_array().unwrap().iter().find(|s| s["name"] == name).unwrap()["problem"].as_str().unwrap_or_default().to_owned();
    assert!(problem("Newer").contains("newer version"), "{listed}");
    assert!(!problem("Broken").is_empty());
    assert!(problem("Elsewhere").is_empty());
    assert!(g.run("save.slot.load", json!({"name": "Newer"})).is_err(), "loading waits for play mode");
    g.run("play.start", Value::Null).unwrap();
    g.step(1);
    let error = g.run("save.slot.load", json!({"name": "Newer"})).unwrap_err().to_string();
    assert!(error.contains("newer version"), "{error}");
    assert_eq!(g.value("health"), 99.0, "nothing loaded");
    let loaded = g.run("save.slot.load", json!({"name": "Elsewhere"})).unwrap();
    assert!(loaded["problems"][0].as_str().unwrap().contains("not in the scene"), "{loaded}");
    let slots = g.session.play.as_ref().unwrap().host.save_slots().list();
    assert_eq!(slots.len(), 1, "scripts see only the slot that reads");
}

#[cfg(feature = "physics")]
#[test]
fn a_slot_keeps_how_fast_its_bodies_were_moving() {
    let mut g = game("physics", &["physics"]);
    let collider = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
    let body = json!({"kind": "dynamic", "mass": 1, "gravityScale": 1, "lockRotation": false});
    let falling = id_of(
        &g.run(
            "scene.object.create",
            json!({"name": "Box", "components": {"rigidBody": body, "collider": collider, "savedObject": {},
                "transform": {"position": [0, 50, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}}),
        )
        .unwrap(),
    );
    g.run("scene.save", Value::Null).unwrap();
    g.run("play.start", Value::Null).unwrap();
    g.step(5);
    let speed = |g: &Game| g.session.play.as_ref().unwrap().physics.as_ref().unwrap().velocity(falling).unwrap()[1];
    let height = |g: &Game| g.session.scene.get::<Transform>(falling).unwrap().position[1];
    let (saved_speed, saved_height) = (speed(&g), height(&g));
    assert!(saved_speed < -1.0, "it falls: {saved_speed}");
    g.run("save.slot.save", json!({"name": "falling"})).unwrap();
    g.step(5);
    assert!(speed(&g) < saved_speed - 1.0 && height(&g) < saved_height);
    g.run("save.slot.load", json!({"name": "falling"})).unwrap();
    assert!((speed(&g) - saved_speed).abs() < 1e-3, "{} then {saved_speed}", speed(&g));
    assert!((height(&g) - saved_height).abs() < 1e-6);
}

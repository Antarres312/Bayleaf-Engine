//! A plugin the engine ships as one of its modules (docs/plugins.md, "Terrain on the API"): it keeps
//! the component keys and command ids it had as a module, and the project's modules turn it on.
//! `plugins/ground` stands in for such a module here, its manifest claiming `patch`, `marker`, `posts` and
//! the `ground` command prefix for the Terrain module; isolated, or from a project's folder, the
//! same claims are refused.

use std::path::Path;

use bayleaf_engine::plugins::builtin::{self, Shipped};
use bayleaf_engine::{CommandRegistry, Session};
use bayleaf_plugin_api::manifest::Claims;
use serde_json::{Value, json};

use super::{object, one_at_a_time, run};

/// The ground example's manifest, claiming its module's names as `claims` says.
fn claiming(claims: Value) -> Value {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/ground");
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(folder.join("plugin.json")).unwrap()).unwrap();
    manifest["manifest"] = json!(5);
    manifest["claims"] = claims;
    // Its tool's command, as named in its code, keeps working under the claimed prefix.
    manifest
}

fn register(manifest: &Value) -> Result<(), String> {
    let text: &'static str = Box::leak(manifest.to_string().into_boxed_str());
    builtin::register((example_ground::plugin(), text))
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn message(result: Result<Value, bayleaf_engine::CommandError>) -> String {
    result.map(|v| v.to_string()).unwrap_or_else(|e| e.to_string())
}

#[test]
fn a_shipped_plugin_keeps_its_module_keys_and_command_ids_and_the_projects_modules_turn_it_on() {
    let _turn = one_at_a_time();
    let manifest = claiming(json!({"module": "terrain", "components": ["patch", "marker", "posts"], "commands": ["ground"]}));

    // Built in but not named by the engine, or claiming more than it names: refused, saying why.
    let refused = register(&manifest).unwrap_err();
    assert!(refused.contains("only a plugin the engine ships"), "{refused}");
    let narrow = Claims { module: "terrain".to_owned(), components: names(&["patch"]), commands: names(&["ground"]) };
    builtin::name_shipped(Shipped { id: "example.ground".to_owned(), claims: narrow }).unwrap();
    assert!(register(&manifest).unwrap_err().contains("more than the engine allows"));
    assert!(builtin::name_shipped(Shipped { id: "example.ground".to_owned(), claims: Claims { module: "nothing".to_owned(), ..Claims::default() } }).is_err());
    let full = Claims { module: "terrain".to_owned(), components: names(&["patch", "marker", "posts"]), commands: names(&["ground", "scene"]) };
    builtin::name_shipped(Shipped { id: "example.ground".to_owned(), claims: full }).unwrap();
    // Never a key or command prefix the engine has already.
    let taken = claiming(json!({"module": "terrain", "commands": ["scene"]}));
    assert!(register(&taken).unwrap_err().contains("prefix scene"));
    register(&manifest).unwrap();

    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-plugin-shipped-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Module");
    run(&registry, &mut session, "project.new", json!({"path": project, "start": "empty"}));

    // Its module off (an empty project has none on): kept off, its commands refused saying so.
    let listed = run(&registry, &mut session, "project.plugins", json!({}));
    let ground = listed["plugins"].as_array().unwrap().iter().find(|p| p["id"] == "example.ground").cloned().unwrap();
    assert_eq!((&ground["module"], &ground["on"], &ground["running"]), (&json!("terrain"), &json!(false), &json!(false)), "{ground}");
    let off = message(registry.execute(&mut session, "ground.make", &json!({})));
    assert!(off.contains("Terrain module"), "{off}");

    // The module on turns it on: its keys and command ids are those it claims.
    run(&registry, &mut session, "project.modules.set", json!({"modules": ["render3d", "terrain"]}));
    let listed = run(&registry, &mut session, "project.plugins", json!({}));
    let ground = listed["plugins"].as_array().unwrap().iter().find(|p| p["id"] == "example.ground").cloned().unwrap();
    assert_eq!(ground["running"], true, "{ground}");
    let keys: Vec<&str> = ground["components"].as_array().unwrap().iter().filter_map(|c| c["key"].as_str()).collect();
    assert_eq!(keys, ["patch", "marker", "posts"]);
    let ids: Vec<&str> = ground["commands"].as_array().unwrap().iter().filter_map(|c| c["id"].as_str()).collect();
    assert!(ids.contains(&"ground.make") && ids.contains(&"ground.plant"), "{ids:?}");
    assert!(registry.list(&session).iter().any(|c| c.id == "ground.sample"), "listed as the engine's commands are");
    assert!(registry.execute(&mut session, "example.ground.make", &json!({})).is_err(), "not under its id as well");
    let parts = run(&registry, &mut session, "plugin.parts", json!({"plugin": "example.ground"}));
    assert_eq!(parts["tools"][0]["command"], "ground.raise", "{parts}");

    // Its components, checked by their fields, made by its commands, kept by these keys in the scene file.
    let made = run(&registry, &mut session, "ground.make", json!({"name": "Ground", "size": 4}));
    let patch = object(&session, "Ground");
    assert_eq!(made["id"], patch.to_hex());
    assert_eq!(session.scene().component(patch, "patch").unwrap()["size"], 4.0);
    let bad = registry.execute(&mut session, "scene.object.create", &json!({"name": "Bad", "components": {"patch": {"size": "big"}}}));
    assert!(bad.is_err(), "values are checked against the component's fields");
    run(&registry, &mut session, "scene.object.create", json!({"name": "Other", "components": {"patch": {"samples": 5}}}));
    assert_eq!(session.scene().component(object(&session, "Other"), "patch").unwrap()["samples"], 5);
    let planted = run(&registry, &mut session, "ground.plant", json!({"id": patch.to_hex(), "count": 2}));
    assert_eq!(planted["made"].as_array().map(Vec::len), Some(2));
    assert!(session.scene().component(object(&session, "Marker 1"), "marker").is_ok());
    run(&registry, &mut session, "edit.undo", Value::Null);
    assert!(session.scene().world_matrices().into_iter().all(|(id, _)| session.scene().name(id) != Some("Marker 1")), "one undo step");
    run(&registry, &mut session, "edit.redo", Value::Null);
    let scene = project.join("scenes").join("module.bscene");
    run(&registry, &mut session, "scene.saveAs", json!({"path": scene}));
    let saved = std::fs::read_to_string(&scene).unwrap();
    assert!(saved.contains("\"patch\"") && saved.contains("\"marker\"") && !saved.contains("example.ground"), "{saved}");

    // A shipped plugin is the project's module, not one of its plugins.
    assert!(message(registry.execute(&mut session, "project.plugin.set", &json!({"id": "example.ground", "on": false}))).contains("modules"));
    assert!(registry.execute(&mut session, "project.plugin.remove", &json!({"id": "example.ground"})).is_err());

    // The module off again: the plugin is off, its components kept as written and reported.
    run(&registry, &mut session, "project.modules.set", json!({"modules": ["render3d"]}));
    run(&registry, &mut session, "scene.open", json!({"path": scene}));
    assert!(message(registry.execute(&mut session, "ground.sample", &json!({"id": patch.to_hex(), "at": [0, 0]}))).contains("Terrain module"));
    assert!(session.scene().component(object(&session, "Ground"), "patch").is_ok(), "kept as written");
    let problems = run(&registry, &mut session, "project.plugins", json!({}))["problems"].to_string();
    assert!(problems.contains("patch") && problems.contains("Terrain module"), "{problems}");
    let other = object(&session, "Other").to_hex();
    let added = message(registry.execute(&mut session, "scene.component.add", &json!({"id": other, "component": "marker"})));
    assert!(added.contains("Terrain module"), "{added}");
    run(&registry, &mut session, "project.modules.set", json!({"modules": ["render3d", "terrain"]}));
    let height = run(&registry, &mut session, "ground.sample", json!({"id": patch.to_hex(), "at": [0, 0]}));
    assert_eq!(height["height"], 0.0, "on again, as it was");

    // From a project's folder, isolated or built in, the same claims are refused.
    let folder = project.join("plugins").join("ground");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("plugin.json"), manifest.to_string()).unwrap();
    std::fs::write(folder.join("Cargo.toml"), "[package]\nname = \"ground\"\nversion = \"0.1.0\"\nedition = \"2024\"\nlicense = \"MIT\"\n").unwrap();
    for mode in ["isolated", "builtin"] {
        let refused = message(registry.execute(&mut session, "project.plugin.add", &json!({"path": "plugins/ground", "mode": mode, "trust": true})));
        assert!(refused.contains("only a plugin the engine ships"), "{mode}: {refused}");
    }

    // The process's other tests see the example as it is.
    builtin::register(example_ground::bayleaf_plugin()).unwrap();
    std::fs::remove_dir_all(&base).ok();
}

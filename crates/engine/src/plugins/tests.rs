//! The plugin commands' checks. Running a plugin both ways is in `tests/it`, a process of its own.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::{CommandRegistry, Session};

/// A new project in a folder of its own, open.
fn project(name: &str) -> (CommandRegistry, Session, PathBuf) {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-plugins-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let dir = base.join("Game");
    registry.execute(&mut session, "project.new", &json!({"path": dir, "start": "empty"})).unwrap();
    (registry, session, dir)
}

/// A plugin's folder inside the project, its manifest the example's with `change` made.
fn plugin_folder(project: &Path, change: impl FnOnce(&mut Value)) -> PathBuf {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/spinner");
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(example.join("plugin.json")).unwrap()).unwrap();
    change(&mut manifest);
    let folder = project.join("plugins").join("spinner");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("plugin.json"), manifest.to_string()).unwrap();
    std::fs::write(folder.join("Cargo.toml"), "[package]\nname = \"spinner\"\nversion = \"0.1.0\"\nedition = \"2024\"\nlicense = \"MIT\"\n").unwrap();
    folder
}

#[test]
fn a_plugin_is_added_only_from_inside_the_folders_an_agent_may_read() {
    let (registry, mut session, dir) = project("confined");
    let outside = std::env::temp_dir().join(format!("bayleaf-plugins-outside-{}", std::process::id()));
    std::fs::create_dir_all(&outside).unwrap();
    let elsewhere = plugin_folder(&outside, |_| {});
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&dir)).unwrap()));
    assert!(registry.execute(&mut session, "project.plugin.add", &json!({"path": elsewhere})).is_err(), "outside the read roots");
    assert!(registry.execute(&mut session, "project.plugins", &json!({})).unwrap()["plugins"].as_array().unwrap().is_empty());
    plugin_folder(&dir, |_| {});
    let added = registry.execute(&mut session, "project.plugin.add", &json!({"path": "plugins/spinner"})).unwrap();
    assert_eq!(added["path"], "plugins/spinner", "a plugin inside the project is listed from its folder");
    assert_eq!(added["on"], false, "added off");
    std::fs::remove_dir_all(dir.parent().unwrap()).ok();
    std::fs::remove_dir_all(&outside).ok();
}

#[test]
fn a_plugin_for_another_api_or_unknown_modules_is_refused_with_the_reason() {
    let (registry, mut session, dir) = project("api");
    plugin_folder(&dir, |m| m["api"] = json!(["9.0"]));
    let error = registry.execute(&mut session, "project.plugin.add", &json!({"path": "plugins/spinner"})).unwrap_err().to_string();
    assert!(error.contains("9.0") && error.contains(bayleaf_plugin_api::API_VERSION), "{error}");
    plugin_folder(&dir, |m| m["needs"] = json!(["warpDrive"]));
    let error = registry.execute(&mut session, "project.plugin.add", &json!({"path": "plugins/spinner"})).unwrap_err().to_string();
    assert!(error.contains("warpDrive"), "{error}");
    std::fs::remove_dir_all(dir.parent().unwrap()).ok();
}

#[test]
fn built_in_needs_trust_and_a_plugin_is_granted_no_more_than_it_asks() {
    let (registry, mut session, dir) = project("trust");
    plugin_folder(&dir, |_| {});
    registry.execute(&mut session, "project.plugin.add", &json!({"path": "plugins/spinner"})).unwrap();
    let error = registry.execute(&mut session, "project.plugin.set", &json!({"id": "example.spinner", "on": true, "mode": "builtin"})).unwrap_err().to_string();
    assert!(error.contains("trust"), "{error}");
    let error = registry
        .execute(&mut session, "project.plugin.set", &json!({"id": "example.spinner", "grant": {"components": ["rigidBody"]}}))
        .unwrap_err()
        .to_string();
    assert!(error.contains("asks to reach only"), "{error}");
    let listed = registry.execute(&mut session, "project.plugins", &json!({})).unwrap();
    assert_eq!(listed["plugins"][0]["mode"], "isolated", "a refused change changes nothing: {listed}");
    assert_eq!(listed["plugins"][0]["on"], false);
    // On, isolated, but not built: it says why it does not run, and its commands are not there.
    let on = registry.execute(&mut session, "project.plugin.set", &json!({"id": "example.spinner", "on": true})).unwrap();
    assert_eq!(on["running"], false);
    assert!(on["failure"].as_str().is_some_and(|f| f.contains("not built")), "{on}");
    let error = registry.execute(&mut session, "example.spinner.count", &json!({})).unwrap_err().to_string();
    assert!(error.contains("does not run"), "{error}");
    std::fs::remove_dir_all(dir.parent().unwrap()).ok();
}

#[test]
fn a_component_of_a_plugin_that_is_off_or_gone_is_kept_and_reported() {
    let (registry, mut session, dir) = project("kept");
    plugin_folder(&dir, |_| {});
    registry.execute(&mut session, "project.plugin.add", &json!({"path": "plugins/spinner", "on": true})).unwrap();
    let id =
        registry.execute(&mut session, "scene.object.create", &json!({"name": "Top", "components": {"example.spinner.spin": {"speed": 10}}})).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
    let object = bayleaf_core::StableId::parse_hex(&id).unwrap();
    let value = session.scene().component(object, "example.spinner.spin").unwrap();
    assert_eq!(value, json!({"speed": 10.0, "axis": "y", "turned": 0.0}), "filled in from its fields' defaults");
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert!(session.scene().component(object, "example.spinner.spin").is_err(), "undo takes it away with its object");
    registry.execute(&mut session, "edit.redo", &Value::Null).unwrap();
    registry.execute(&mut session, "project.plugin.set", &json!({"id": "example.spinner", "on": false})).unwrap();
    assert!(registry.execute(&mut session, "scene.component.set", &json!({"id": id, "component": "example.spinner.spin", "value": {"speed": 1}})).is_err());
    assert!(session.scene().component(object, "example.spinner.spin").is_ok(), "kept while off");
    assert!(super::component_off(&session, "example.spinner.spin").is_some());
    assert_eq!(super::problems(&session).len(), 1);
    registry.execute(&mut session, "project.plugin.remove", &json!({"id": "example.spinner"})).unwrap();
    assert!(super::problems(&session)[0].to_string().contains("does not have"));
    std::fs::remove_dir_all(dir.parent().unwrap()).ok();
}

#[test]
fn an_exported_game_builds_its_plugins_into_its_native_player() {
    let (registry, mut session, dir) = project("export");
    plugin_folder(&dir, |_| {});
    registry.execute(&mut session, "project.plugin.add", &json!({"path": "plugins/spinner", "on": true})).unwrap();
    let check = registry.execute(&mut session, "project.export.check", &json!({"mode": "interpreted"})).unwrap();
    assert_eq!(check["ready"], false, "a prebuilt player has no plugins: {check}");
    assert!(check["findings"].as_array().unwrap().iter().any(|f| f["message"].as_str().is_some_and(|m| m.contains("native mode"))), "{check}");
    let out = dir.parent().unwrap().join("out");
    let result = registry.execute(&mut session, "project.export", &json!({"folder": out, "mode": "native", "wait": false})).unwrap();
    let build: crate::native_export::NativeBuild = serde_json::from_value(result["build"].clone()).unwrap();
    let read = |path: &str| std::fs::read_to_string(build.folder.join(path)).unwrap();
    let manifest = read("player/Cargo.toml");
    assert!(manifest.contains("plugin_0 = ") && manifest.contains("package = \"spinner\"") && manifest.contains("bayleaf-engine"), "{manifest}");
    let main = read("player/src/main.rs");
    assert!(main.contains("plugins::builtin::start") && main.contains("plugin_0::bayleaf_plugin()"), "registered before the game runs:\n{main}");
    // The game's project file runs them built in, trusted: the player asks no one.
    let pack = crate::pack::unpack(&std::fs::read(build.folder.join(crate::pack::PACK_FILE)).unwrap()).unwrap();
    let (_, project_file) = pack.iter().find(|(p, _)| p.ends_with(".bproject")).unwrap();
    let project_file: Value = serde_json::from_slice(project_file).unwrap();
    assert_eq!(project_file["plugins"][0]["mode"], "builtin");
    assert_eq!(project_file["plugins"][0]["trusted"], true);
    std::fs::remove_dir_all(dir.parent().unwrap()).ok();
}

/// A plugin that is on and not built still has its card and its panel described: their fields work,
/// and the buttons, values and lists, which need its code, each say why they cannot, as running the
/// button's command does.
#[test]
fn a_part_of_a_plugin_that_is_not_built_says_what_cannot_work_and_why() {
    let (registry, mut session, dir) = project("not-built");
    plugin_folder(&dir, |_| {});
    registry.execute(&mut session, "project.plugin.add", &json!({"path": "plugins/spinner", "on": true})).unwrap();
    let spin = "example.spinner.spin";
    let made = registry.execute(&mut session, "scene.object.create", &json!({"name": "Top", "components": {spin: {"speed": 45}}})).unwrap();
    let shown = json!({"id": made["id"], "component": spin});
    let card = registry.execute(&mut session, "plugin.card.show", &shown).unwrap();
    let failure = card["failure"].as_str().unwrap();
    let row = |card: &Value, kind: &str| card["rows"].as_array().unwrap().iter().find(|r| r["row"] == kind).cloned().unwrap();
    for kind in ["button", "value"] {
        assert_eq!(row(&card, kind)["unavailable"], failure, "a {kind} needs the plugin's code: {card}");
    }
    assert!(row(&card, "field").get("unavailable").is_none(), "a field is the component's: {card}");
    let button = row(&card, "button");
    let refused = registry.execute(&mut session, button["command"].as_str().unwrap(), &button["params"]).unwrap_err().to_string();
    assert!(refused.contains("Spinner does not run"), "{refused}");
    let panel = registry.execute(&mut session, "plugin.panel.show", &json!({"plugin": "example.spinner", "panel": "spinners"})).unwrap();
    assert_eq!(row(&panel, "list")["unavailable"], panel["failure"], "{panel}");
    std::fs::remove_dir_all(dir.parent().unwrap()).ok();
}

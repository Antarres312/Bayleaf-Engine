//! Prefab variants: made from a base, following its changes and keeping their own, made one from
//! another, reverted and applied field by field, and kept inside the confinement roots.

use bayleaf_core::StableId;
use serde_json::{Value, json};

use crate::{CommandRegistry, Session};

fn run(registry: &CommandRegistry, session: &mut Session, id: &str, params: Value) -> Value {
    registry.execute(session, id, &params).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn id_of(value: &Value) -> StableId {
    StableId::parse_hex(value["id"].as_str().unwrap()).unwrap()
}

/// A scene in a folder of its own with a Goblin prefab: a root with a point light, and a Sword.
fn goblin(name: &str) -> (CommandRegistry, Session, std::path::PathBuf) {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-variants-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    run(&registry, &mut session, "scene.saveAs", json!({"path": dir.join("level.bscene")}));
    let light = json!({"color": [1, 1, 1], "intensity": 1, "range": 10});
    let root = id_of(&run(&registry, &mut session, "scene.object.create", json!({"name": "Goblin", "components": {"pointLight": light}})));
    run(&registry, &mut session, "scene.object.create", json!({"name": "Sword", "parent": root}));
    run(&registry, &mut session, "scene.prefab.create", json!({"id": root, "path": "goblin.bprefab"}));
    run(&registry, &mut session, "scene.object.delete", json!({"id": root}));
    (registry, session, dir)
}

fn light(session: &Session, id: StableId) -> Value {
    session.scene().component(id, "pointLight").unwrap()
}

fn set_light(registry: &CommandRegistry, session: &mut Session, id: StableId, field: &str, value: Value) {
    let mut light = light(session, id);
    light[field] = value;
    run(registry, session, "scene.component.set", json!({"id": id, "component": "pointLight", "value": light}));
}

fn root(session: &Session) -> StableId {
    session.scene().children(None)[0]
}

fn child_names(session: &Session, id: StableId) -> Vec<String> {
    session.scene().children(Some(id)).iter().map(|c| session.scene().name(*c).unwrap_or_default().to_owned()).collect()
}

#[test]
fn a_variant_keeps_only_its_own_changes_and_follows_its_base() {
    let (registry, mut session, dir) = goblin("follow");
    let made = run(&registry, &mut session, "prefab.variant.create", json!({"base": "goblin.bprefab", "path": "archer.bprefab"}));
    assert_eq!(made["base"], "goblin.bprefab");
    let file: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("archer.bprefab")).unwrap()).unwrap();
    assert!(file.get("objects").is_none() && file["base"] == "goblin.bprefab", "a variant keeps no objects of its own: {file}");

    // The archer: a brighter light and a bow of its own.
    let opened = run(&registry, &mut session, "prefab.open", json!({"path": "archer.bprefab"}));
    assert_eq!(opened["base"], "goblin.bprefab", "it says what it is made from");
    let archer = root(&session);
    assert_eq!(session.scene().name(archer), Some("archer"), "named as its file");
    set_light(&registry, &mut session, archer, "intensity", json!(3));
    run(&registry, &mut session, "scene.object.create", json!({"name": "Bow", "parent": archer}));
    run(&registry, &mut session, "prefab.save", json!({}));
    run(&registry, &mut session, "prefab.close", json!({}));
    let file: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("archer.bprefab")).unwrap()).unwrap();
    let fields: Vec<&String> = file["changes"]["values"].as_array().unwrap().iter().filter_map(|v| v["fields"].as_object()).flat_map(|f| f.keys()).collect();
    assert_eq!(fields, ["intensity"], "only the changed field, not the whole light: {file}");
    assert_eq!(file["changes"]["added"].as_array().map(Vec::len), Some(1));

    let placed = id_of(&run(&registry, &mut session, "scene.prefab.place", json!({"path": "archer.bprefab"})));
    // The base changes: another colour and a shield. The archer gets both and keeps its own.
    run(&registry, &mut session, "prefab.open", json!({"path": "goblin.bprefab"}));
    let goblin = root(&session);
    set_light(&registry, &mut session, goblin, "color", json!([1, 0, 0]));
    run(&registry, &mut session, "scene.object.create", json!({"name": "Shield", "parent": goblin}));
    run(&registry, &mut session, "prefab.save", json!({}));
    run(&registry, &mut session, "prefab.close", json!({}));
    let shown = light(&session, placed);
    assert_eq!((shown["color"].clone(), shown["intensity"].as_f64()), (json!([1.0, 0.0, 0.0]), Some(3.0)), "the base's colour, its own intensity");
    let mut names = child_names(&session, placed);
    names.sort();
    assert_eq!(names, ["Bow", "Shield", "Sword"]);

    // A copy's Apply keeps the file a variant.
    let bow = session.scene().children(Some(placed)).iter().copied().find(|c| session.scene().name(*c) == Some("Bow")).unwrap();
    run(&registry, &mut session, "scene.component.set", json!({"id": bow, "component": "name", "value": "Longbow"}));
    run(&registry, &mut session, "scene.prefab.apply", json!({"id": placed}));
    let file: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("archer.bprefab")).unwrap()).unwrap();
    assert!(file.get("objects").is_none() && file["base"] == "goblin.bprefab", "still a variant: {file}");
    assert!(file["changes"].get("removedObjects").is_none(), "the base's objects are still the base's: {file}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_variant_of_a_variant_follows_both_and_a_variant_made_from_itself_is_refused() {
    let (registry, mut session, dir) = goblin("nested");
    run(&registry, &mut session, "prefab.variant.create", json!({"base": "goblin.bprefab", "path": "archer.bprefab"}));
    run(&registry, &mut session, "prefab.open", json!({"path": "archer.bprefab"}));
    let top = root(&session);
    set_light(&registry, &mut session, top, "intensity", json!(3));
    run(&registry, &mut session, "prefab.save", json!({}));
    run(&registry, &mut session, "prefab.close", json!({}));
    run(&registry, &mut session, "prefab.variant.create", json!({"base": "archer.bprefab", "path": "elite.bprefab"}));
    run(&registry, &mut session, "prefab.open", json!({"path": "elite.bprefab"}));
    let top = root(&session);
    set_light(&registry, &mut session, top, "range", json!(20));
    run(&registry, &mut session, "prefab.save", json!({}));
    run(&registry, &mut session, "prefab.close", json!({}));
    let bases = run(&registry, &mut session, "prefab.variant.changes", json!({"path": "elite.bprefab"}));
    assert_eq!(bases["bases"], json!(["archer.bprefab", "goblin.bprefab"]));

    run(&registry, &mut session, "prefab.open", json!({"path": "goblin.bprefab"}));
    let top = root(&session);
    set_light(&registry, &mut session, top, "color", json!([0, 1, 0]));
    run(&registry, &mut session, "prefab.save", json!({}));
    run(&registry, &mut session, "prefab.close", json!({}));
    let elite = id_of(&run(&registry, &mut session, "scene.prefab.place", json!({"path": "elite.bprefab"})));
    let shown = light(&session, elite);
    assert_eq!((shown["color"].clone(), shown["intensity"].as_f64(), shown["range"].as_f64()), (json!([0.0, 1.0, 0.0]), Some(3.0), Some(20.0)));
    assert_eq!(child_names(&session, elite), ["Sword"]);

    // The archer made from the elite, which is made from the archer: refused, not read forever.
    let path = dir.join("archer.bprefab");
    let mut archer: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    archer["base"] = json!("elite.bprefab");
    std::fs::write(&path, archer.to_string()).unwrap();
    let refused = registry.execute(&mut session, "scene.prefab.place", &json!({"path": "elite.bprefab"})).unwrap_err().to_string();
    assert!(refused.contains("made from itself"), "{refused}");
    assert!(registry.execute(&mut session, "prefab.variant.create", &json!({"base": "goblin.bprefab", "path": "goblin.bprefab"})).is_err(), "not its own base");
    assert!(
        registry.execute(&mut session, "prefab.variant.create", &json!({"base": "goblin.bprefab", "path": "elite.bprefab"})).is_err(),
        "not over another file"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_variants_value_reverts_to_its_base_and_applies_to_it_field_by_field() {
    let (registry, mut session, dir) = goblin("revert");
    run(&registry, &mut session, "prefab.variant.create", json!({"base": "goblin.bprefab", "path": "archer.bprefab"}));
    run(&registry, &mut session, "prefab.open", json!({"path": "archer.bprefab"}));
    let archer = root(&session);
    assert!(registry.execute(&mut session, "prefab.open", &json!({"path": "goblin.bprefab"})).is_err(), "its base waits until it is closed");
    set_light(&registry, &mut session, archer, "intensity", json!(3));
    set_light(&registry, &mut session, archer, "range", json!(20));
    let changes = crate::prefab_cmds::variant_changes(&session, archer).unwrap();
    assert_eq!(changes.components["pointLight"], crate::prefab_variants::ComponentChange::Changed(vec!["intensity".into(), "range".into()]));

    run(&registry, &mut session, "prefab.variant.revert", json!({"id": archer, "component": "pointLight", "field": "intensity"}));
    assert_eq!((light(&session, archer)["intensity"].as_f64(), light(&session, archer)["range"].as_f64()), (Some(1.0), Some(20.0)), "only that field");
    run(&registry, &mut session, "edit.undo", json!({}));
    assert_eq!(light(&session, archer)["intensity"].as_f64(), Some(3.0), "an undo step");

    run(&registry, &mut session, "prefab.variant.apply", json!({"id": archer, "component": "pointLight", "field": "range"}));
    let changes = crate::prefab_cmds::variant_changes(&session, archer).unwrap();
    assert_eq!(changes.components["pointLight"], crate::prefab_variants::ComponentChange::Changed(vec!["intensity".into()]), "the range is the base's now");
    let goblin = crate::prefab_cmds::read_prefab(&session, "goblin.bprefab").unwrap();
    assert_eq!(goblin[0].components["pointLight"]["range"].as_f64(), Some(20.0));
    assert_eq!(goblin[0].components["pointLight"]["intensity"].as_f64(), Some(1.0), "the other field stays the base's");

    // A removed component comes back; one the base lacks goes.
    run(&registry, &mut session, "scene.component.remove", json!({"id": archer, "component": "pointLight"}));
    assert_eq!(crate::prefab_cmds::variant_changes(&session, archer).unwrap().components["pointLight"], crate::prefab_variants::ComponentChange::Removed);
    run(&registry, &mut session, "prefab.variant.revert", json!({"id": archer, "component": "pointLight"}));
    assert_eq!(light(&session, archer)["range"].as_f64(), Some(20.0));
    let bow = id_of(&run(&registry, &mut session, "scene.object.create", json!({"name": "Bow", "parent": archer})));
    assert!(crate::prefab_cmds::variant_changes(&session, bow).unwrap().added);
    for command in ["prefab.variant.revert", "prefab.variant.apply"] {
        assert!(registry.execute(&mut session, command, &json!({"id": bow, "component": "name"})).is_err(), "{command}: the base has no bow");
    }
    let listed = run(&registry, &mut session, "prefab.variant.changes", json!({}));
    assert_eq!(listed["changes"]["added"].as_array().map(Vec::len), Some(1), "{listed}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn variant_files_outside_the_confinement_roots_are_refused() {
    let (registry, mut session, dir) = goblin("confined");
    let inside = dir.join("inside");
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::copy(dir.join("goblin.bprefab"), inside.join("goblin.bprefab")).unwrap();
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&inside), std::slice::from_ref(&inside)).unwrap()));
    let outside = dir.join("archer.bprefab");
    assert!(
        registry.execute(&mut session, "prefab.variant.create", &json!({"base": inside.join("goblin.bprefab"), "path": outside})).is_err(),
        "written outside"
    );
    assert!(!outside.exists());
    let refused = registry.execute(&mut session, "prefab.variant.create", &json!({"base": dir.join("goblin.bprefab"), "path": inside.join("archer.bprefab")}));
    assert!(refused.is_err(), "a base read from outside");
    assert!(!inside.join("archer.bprefab").exists());
    assert!(registry.execute(&mut session, "prefab.variant.changes", &json!({"path": dir.join("goblin.bprefab")})).is_err(), "read from outside");
    run(&registry, &mut session, "prefab.variant.create", json!({"base": inside.join("goblin.bprefab"), "path": inside.join("archer.bprefab")}));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn applying_a_copy_keeps_the_prefabs_ids() {
    let (registry, mut session, dir) = goblin("ids");
    let read_ids = || -> Vec<Value> {
        let file: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("goblin.bprefab")).unwrap()).unwrap();
        file["objects"].as_array().unwrap().iter().map(|o| o["id"].clone()).collect()
    };
    let before = read_ids();
    let placed = id_of(&run(&registry, &mut session, "scene.prefab.place", json!({"path": "goblin.bprefab"})));
    set_light(&registry, &mut session, placed, "intensity", json!(2));
    run(&registry, &mut session, "scene.prefab.apply", json!({"id": placed}));
    assert_eq!(read_ids(), before, "a variant names the base's objects by these");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_variant_reorders_its_bases_objects_and_keeps_that_order_as_the_base_changes() {
    let (registry, mut session, dir) = goblin("order");
    // The base: a Sword, then a Shield.
    run(&registry, &mut session, "prefab.open", json!({"path": "goblin.bprefab"}));
    let top = root(&session);
    run(&registry, &mut session, "scene.object.create", json!({"name": "Shield", "parent": top}));
    run(&registry, &mut session, "prefab.save", json!({}));
    run(&registry, &mut session, "prefab.close", json!({}));
    run(&registry, &mut session, "prefab.variant.create", json!({"base": "goblin.bprefab", "path": "archer.bprefab"}));

    // The archer carries its shield first.
    run(&registry, &mut session, "prefab.open", json!({"path": "archer.bprefab"}));
    let archer = root(&session);
    let shield = session.scene().children(Some(archer))[1];
    run(&registry, &mut session, "scene.object.moveUp", json!({"id": shield}));
    assert!(crate::prefab_cmds::variant_changes(&session, shield).is_some_and(|c| c.reordered), "marked as placed otherwise than in the base");
    run(&registry, &mut session, "prefab.save", json!({}));
    run(&registry, &mut session, "prefab.close", json!({}));
    let listed = run(&registry, &mut session, "prefab.variant.changes", json!({"path": "archer.bprefab"}));
    assert_eq!(listed["changes"]["order"].as_array().map(Vec::len), Some(1), "kept as the variant's own change: {listed}");

    // The base gets a helmet at its end: the archer keeps its order and gets the helmet too.
    run(&registry, &mut session, "prefab.open", json!({"path": "goblin.bprefab"}));
    let top = root(&session);
    assert_eq!(child_names(&session, top), ["Sword", "Shield"], "the base keeps its own order");
    run(&registry, &mut session, "scene.object.create", json!({"name": "Helmet", "parent": top}));
    run(&registry, &mut session, "prefab.save", json!({}));
    run(&registry, &mut session, "prefab.close", json!({}));
    let placed = id_of(&run(&registry, &mut session, "scene.prefab.place", json!({"path": "archer.bprefab"})));
    assert_eq!(child_names(&session, placed), ["Shield", "Sword", "Helmet"]);
    std::fs::remove_dir_all(&dir).ok();
}

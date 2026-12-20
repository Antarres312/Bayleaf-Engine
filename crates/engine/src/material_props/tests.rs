use serde_json::{Value, json};

use crate::{CommandRegistry, Session};

/// A new project with a material `materials/toon.bmaterial` whose base colour is its Tint
/// property (a colour, white unless set), and an object drawing a cube with it.
fn project(name: &str) -> (CommandRegistry, Session, std::path::PathBuf, String) {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-material-props-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    registry.execute(&mut session, "project.new", &json!({"path": dir})).unwrap();
    let made = registry.execute(&mut session, "asset.create", &json!({"kind": "material", "folder": "materials", "name": "toon"})).unwrap();
    registry.execute(&mut session, "graph.open", &json!({"path": made["path"]})).unwrap();
    registry.execute(&mut session, "graph.property.add", &json!({"name": "tint", "type": "color", "default": [1, 1, 1]})).unwrap();
    let node =
        registry.execute(&mut session, "graph.node.add", &json!({"kind": "property", "position": [0, 0], "values": {"name": "tint"}})).unwrap()["node"].clone();
    let output = output_node(&session);
    registry.execute(&mut session, "graph.link.add", &json!({"from": {"node": node, "pin": "value"}, "to": {"node": output, "pin": "baseColor"}})).unwrap();
    registry.execute(&mut session, "graph.save", &json!({})).unwrap();
    let id = registry
        .execute(&mut session, "scene.object.create", &json!({"name": "Box", "components": {"mesh": mesh_with("materials/toon.bmaterial", json!({}))}}))
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    (registry, session, dir, id)
}

/// A mesh drawing a cube with `material`, and `values` of its own.
fn mesh_with(material: &str, values: Value) -> Value {
    json!({"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5, "material": material, "materialValues": values})
}

fn output_node(session: &Session) -> u32 {
    session.graph().unwrap().graph.nodes.iter().find(|n| n.kind == "output").unwrap().id
}

fn properties(registry: &CommandRegistry, session: &mut Session, id: &str) -> Value {
    registry.execute(session, "scene.mesh.materialProperties", &json!({"id": id})).unwrap()
}

fn tint(listed: &Value) -> Value {
    listed["properties"].as_array().unwrap().iter().find(|p| p["name"] == "tint").unwrap().clone()
}

#[test]
fn material_properties_and_per_object_values_work_through_commands_alone() {
    let (registry, mut session, dir, id) = project("commands");
    // The Property node took the property's type: its Value is a colour.
    let graph = registry.execute(&mut session, "graph.get", &json!({})).unwrap();
    let node = graph["graph"]["nodes"].as_array().unwrap().iter().find(|n| n["kind"] == "property").unwrap().clone();
    assert_eq!(node["values"]["item"], json!(["color"]), "{node}");
    // Wrong types, shapes and options are refused.
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);
    assert!(run(&mut session, "graph.property.add", json!({"name": "flag", "type": "trueFalse"})).is_err(), "materials have no true/false");
    assert!(run(&mut session, "graph.property.add", json!({"name": "many", "type": "number", "shape": "list"})).is_err());
    assert!(run(&mut session, "graph.property.add", json!({"name": "bumps", "type": "number", "fromModel": "normal"})).is_err());
    assert!(run(&mut session, "graph.property.set", json!({"name": "tint", "inspector": {"range": [0, 1]}})).is_err(), "a colour has no range");
    assert!(run(&mut session, "graph.property.set", json!({"name": "tint", "inspector": {"group": "Looks"}})).is_err());
    run(&mut session, "graph.property.add", json!({"name": "base", "type": "image", "fromModel": "baseColor"})).unwrap();
    run(&mut session, "graph.property.add", json!({"name": "shine", "type": "number", "default": 0.25})).unwrap();
    run(&mut session, "graph.property.set", json!({"name": "shine", "inspector": {"range": [0, 1], "slider": true}})).unwrap();

    // The object's own value goes over the default; one of another type is kept but unused.
    assert_eq!(tint(&properties(&registry, &mut session, &id))["set"], false);
    let mesh = |values: Value| json!({"id": id, "component": "mesh", "value": mesh_with("materials/toon.bmaterial", values)});
    run(&mut session, "scene.component.set", mesh(json!({"tint": [1, 0, 0], "gone": 2}))).unwrap();
    let listed = properties(&registry, &mut session, &id);
    assert_eq!(tint(&listed)["value"], json!([1, 0, 0]));
    assert_eq!(tint(&listed)["set"], true);
    assert_eq!(listed["unused"], json!(["gone"]), "{listed}");
    let inspected = run(&mut session, "scene.object.inspect", json!({"id": id})).unwrap()["components"]["mesh"].clone();
    assert_eq!(inspected["materialValues"]["tint"], json!([1, 0, 0]), "{inspected}");
    assert!(run(&mut session, "scene.component.set", mesh(json!({"tint": "red"}))).is_err(), "text that names no image");
    assert!(run(&mut session, "scene.component.set", mesh(json!({"bad name": 1}))).is_err());

    // A rename follows on the nodes; the object keeps its value under the old name, unused.
    run(&mut session, "graph.property.set", json!({"name": "tint", "rename": "color"})).unwrap();
    let graph = registry.execute(&mut session, "graph.get", &json!({})).unwrap();
    assert!(graph["graph"]["nodes"].as_array().unwrap().iter().any(|n| n["values"]["name"] == "color"));
    run(&mut session, "graph.save", json!({})).unwrap();
    let listed = properties(&registry, &mut session, &id);
    assert!(listed["unused"].as_array().unwrap().contains(&json!("tint")), "{listed}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_material_variant_sets_its_own_values_over_its_base_and_refuses_being_its_own_base() {
    let (registry, mut session, dir, id) = project("variant");
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);
    assert!(run(&mut session, "asset.create", json!({"kind": "materialVariant", "folder": "materials", "name": "none"})).is_err(), "a variant names its base");
    let made = run(&mut session, "asset.create", json!({"kind": "materialVariant", "folder": "materials", "name": "red", "base": "materials/toon.bmaterial"}))
        .unwrap();
    let red = made["path"].as_str().unwrap().to_owned();
    assert!(red.ends_with("red.bmaterial"));
    assert!(run(&mut session, "graph.open", json!({"path": red})).unwrap_err().to_string().contains("variant"), "not opened as a graph");
    let got = run(&mut session, "material.variant.set", json!({"path": "materials/red.bmaterial", "name": "tint", "value": [1, 0, 0]})).unwrap();
    assert_eq!(tint(&got)["value"], json!([1, 0, 0]));
    assert_eq!(got["bases"], json!(["materials/toon.bmaterial"]));
    assert!(
        run(&mut session, "material.variant.set", json!({"path": "materials/red.bmaterial", "name": "tint", "value": 2})).is_err(),
        "a number for a colour"
    );
    assert!(run(&mut session, "material.variant.set", json!({"path": "materials/red.bmaterial", "name": "nothing", "value": 2})).is_err());

    // A variant of the variant follows it, and sets what it sets over it.
    run(&mut session, "asset.create", json!({"kind": "materialVariant", "folder": "materials", "name": "dark red", "base": "materials/red.bmaterial"}))
        .unwrap();
    let darker = run(&mut session, "material.variant.get", json!({"path": "materials/dark red.bmaterial"})).unwrap();
    assert_eq!(tint(&darker)["default"], json!([1, 0, 0]), "the base variant's value: {darker}");
    assert_eq!(darker["bases"], json!(["materials/red.bmaterial", "materials/toon.bmaterial"]));
    // Made from itself, through the other: refused, and the file stays as it was.
    let before = std::fs::read_to_string(dir.join("materials/red.bmaterial")).unwrap();
    assert!(run(&mut session, "material.variant.set", json!({"path": "materials/red.bmaterial", "base": "materials/dark red.bmaterial"})).is_err());
    assert_eq!(std::fs::read_to_string(dir.join("materials/red.bmaterial")).unwrap(), before);
    assert!(run(&mut session, "material.variant.set", json!({"path": "materials/red.bmaterial", "base": "../outside.bmaterial"})).is_err());

    // A mesh takes the variant where it takes a material; null gives the base's value again.
    run(&mut session, "scene.component.set", json!({"id": id, "component": "mesh", "value": mesh_with("materials/red.bmaterial", json!({}))})).unwrap();
    assert_eq!(tint(&properties(&registry, &mut session, &id))["value"], json!([1, 0, 0]));
    run(&mut session, "material.variant.set", json!({"path": "materials/red.bmaterial", "name": "tint", "value": null})).unwrap();
    assert_eq!(tint(&properties(&registry, &mut session, &id))["value"], json!([1, 1, 1]));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn material_variant_commands_refuse_paths_outside_the_roots() {
    let (registry, mut session, dir, _) = project("roots");
    registry
        .execute(&mut session, "asset.create", &json!({"kind": "materialVariant", "folder": "materials", "name": "red", "base": "materials/toon.bmaterial"}))
        .unwrap();
    let scenes = dir.join("scenes");
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&scenes), std::slice::from_ref(&scenes)).unwrap()));
    assert!(registry.execute(&mut session, "material.variant.get", &json!({"path": "materials/red.bmaterial"})).is_err());
    let set = json!({"path": "materials/red.bmaterial", "name": "tint", "value": [0, 0, 1]});
    assert!(registry.execute(&mut session, "material.variant.set", &set).is_err());
    session.set_confinement(None);
    let kept = registry.execute(&mut session, "material.variant.get", &json!({"path": "materials/red.bmaterial"})).unwrap();
    assert_eq!(kept["values"], json!({}), "nothing refused was written");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn per_object_values_are_a_prefab_copys_override_and_undo_as_one_step() {
    let (registry, mut session, dir, id) = project("prefab");
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);
    // Undo takes a value set back off.
    let before = session.scene().to_doc();
    let set = json!({"id": id, "component": "mesh", "value": mesh_with("materials/toon.bmaterial", json!({"tint": [0, 1, 0]}))});
    run(&mut session, "scene.component.set", set).unwrap();
    run(&mut session, "edit.undo", Value::Null).unwrap();
    assert_eq!(session.scene().to_doc(), before);
    run(&mut session, "edit.redo", Value::Null).unwrap();
    assert_eq!(tint(&properties(&registry, &mut session, &id))["value"], json!([0, 1, 0]));

    // A prefab of it: a copy with its own value keeps it when the prefab changes, and another
    // copy follows the prefab.
    run(&mut session, "scene.prefab.create", json!({"id": id, "path": "box.bprefab"})).unwrap();
    let place =
        |session: &mut Session| registry.execute(session, "scene.prefab.place", &json!({"path": "box.bprefab"})).unwrap()["id"].as_str().unwrap().to_owned();
    let (own, plain) = (place(&mut session), place(&mut session));
    let blue = json!({"id": own, "component": "mesh", "value": mesh_with("materials/toon.bmaterial", json!({"tint": [0, 0, 1]}))});
    run(&mut session, "scene.component.set", blue).unwrap();
    let link = run(&mut session, "scene.object.inspect", json!({"id": own})).unwrap()["components"]["prefab"].clone();
    assert!(link["overrides"].as_array().unwrap().iter().any(|o| o == "0/mesh"), "{link}");
    // The prefab, edited on its own, gets another value.
    run(&mut session, "prefab.open", json!({"path": "box.bprefab"})).unwrap();
    let root = run(&mut session, "scene.object.find", json!({"name": "Box"})).unwrap()["id"].as_str().unwrap().to_owned();
    let yellow = json!({"id": root, "component": "mesh", "value": mesh_with("materials/toon.bmaterial", json!({"tint": [1, 1, 0]}))});
    run(&mut session, "scene.component.set", yellow).unwrap();
    run(&mut session, "prefab.save", json!({})).unwrap();
    run(&mut session, "prefab.close", json!({})).unwrap();
    assert_eq!(tint(&properties(&registry, &mut session, &own))["value"], json!([0, 0, 1]), "the copy's own value stays");
    assert_eq!(tint(&properties(&registry, &mut session, &plain))["value"], json!([1, 1, 0]), "the other copy follows the prefab");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_change_to_a_material_variant_is_an_undo_step_that_puts_its_file_back() {
    let (registry, mut session, dir, _) = project("variant-undo");
    let run = |session: &mut Session, id: &str, params: Value| registry.execute(session, id, &params);
    run(&mut session, "asset.create", json!({"kind": "materialVariant", "folder": "materials", "name": "red", "base": "materials/toon.bmaterial"})).unwrap();
    let file = dir.join("materials/red.bmaterial");
    let made = std::fs::read(&file).unwrap();
    let values =
        |session: &mut Session| registry.execute(session, "material.variant.get", &json!({"path": "materials/red.bmaterial"})).unwrap()["values"].clone();
    let steps = session.history().len();
    run(&mut session, "material.variant.set", json!({"path": "materials/red.bmaterial", "name": "tint", "value": [1, 0, 0]})).unwrap();
    assert_eq!(session.history().len(), steps + 1, "one undo step");
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(values(&mut session), json!({}), "undo takes the value away again");
    assert_eq!(std::fs::read(&file).unwrap(), made, "and puts the file back as it was");
    run(&mut session, "edit.redo", json!({})).unwrap();
    assert_eq!(values(&mut session)["tint"], json!([1, 0, 0]), "redo sets it again");

    // A drag's changes with one key are one step, back to before the drag.
    let drag = |session: &mut Session, value: Value| {
        registry
            .execute_merging(session, "material.variant.set", &json!({"path": "materials/red.bmaterial", "name": "tint", "value": value}), Some("drag"))
            .unwrap();
    };
    let steps = session.history().len();
    drag(&mut session, json!([0, 1, 0]));
    drag(&mut session, json!([0, 0, 1]));
    assert_eq!(session.history().len(), steps + 1, "one step for the drag");
    run(&mut session, "edit.undo", json!({})).unwrap();
    assert_eq!(values(&mut session)["tint"], json!([1, 0, 0]), "back to before the drag");

    // Refused or changing nothing: no step. In play mode: none either.
    let steps = session.history().len();
    assert!(run(&mut session, "material.variant.set", json!({"path": "materials/red.bmaterial", "name": "tint", "value": 2})).is_err());
    run(&mut session, "material.variant.set", json!({"path": "materials/red.bmaterial", "name": "tint", "value": [1, 0, 0]})).unwrap();
    assert_eq!(session.history().len(), steps, "nothing changed, no step");
    run(&mut session, "play.start", Value::Null).unwrap();
    let playing = session.history().len();
    run(&mut session, "material.variant.set", json!({"path": "materials/red.bmaterial", "name": "tint", "value": [0, 0, 0]})).unwrap();
    assert_eq!(session.history().len(), playing, "play mode makes no undo step");
    run(&mut session, "play.stop", Value::Null).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

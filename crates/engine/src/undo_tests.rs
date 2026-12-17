//! Undo steps keep only what their commands changed: on very large scenes too, and for every kind
//! of edit, undo and redo give back the exact scene. Driven through commands only, as agents do.

use std::path::{Path, PathBuf};

use bayleaf_scene::Scene;
use serde_json::{Value, json};

use crate::{CommandRegistry, MAX_UNDO_STEPS, Session, UNDO_BUDGET_BYTES};

fn run(registry: &CommandRegistry, session: &mut Session, id: &str, params: Value) -> Value {
    registry.execute(session, id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn create(registry: &CommandRegistry, session: &mut Session, params: Value) -> String {
    run(registry, session, "scene.object.create", params)["id"].as_str().unwrap().to_owned()
}

fn fresh_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bayleaf-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The scene as its file holds it.
fn saved(session: &Session) -> String {
    serde_json::to_string_pretty(&session.scene().to_doc()).unwrap()
}

/// Writes a scene of 30 000 objects: 10 000 side by side at the top, and 200 groups of 99.
fn huge_scene(dir: &Path) -> PathBuf {
    let mut scene = Scene::new();
    for n in 0..10_000 {
        scene.create_object(None, &format!("Stone {n}")).unwrap();
    }
    for group in 0..200 {
        let parent = scene.create_object(None, &format!("Group {group}")).unwrap();
        for n in 0..99 {
            scene.create_object(Some(parent), &format!("Tree {group}.{n}")).unwrap();
        }
    }
    let path = dir.join("huge.bscene");
    scene.save(&path).unwrap();
    path
}

fn transform(x: f64) -> Value {
    json!({"position": [x, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]})
}

#[test]
fn a_small_edit_of_a_huge_scene_keeps_a_step_far_smaller_than_the_scene() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = fresh_dir("undo-huge");
    run(&registry, &mut session, "scene.open", json!({"path": huge_scene(&dir)}));
    let scene_bytes = serde_json::to_vec(&session.scene().to_doc()).unwrap().len();
    let stone = session.scene().children(None)[5_000].to_hex();
    let group = session.scene().children(None)[10_100].to_hex();

    run(&registry, &mut session, "scene.component.set", json!({"id": stone, "component": "transform", "value": transform(3.0)}));
    run(&registry, &mut session, "scene.object.create", json!({"name": "Added", "parent": group}));
    run(&registry, &mut session, "scene.object.reparent", json!({"id": stone, "parent": group, "index": 7}));
    run(&registry, &mut session, "scene.object.delete", json!({"id": group}));

    let history = run(&registry, &mut session, "edit.history", json!({}));
    let steps = history["undo"].as_array().unwrap();
    let commands: Vec<&str> = steps.iter().map(|s| s["command"].as_str().unwrap()).collect();
    assert_eq!(commands, ["scene.component.set", "scene.object.create", "scene.object.reparent", "scene.object.delete"]);
    for step in steps {
        let bytes = step["bytes"].as_u64().unwrap() as usize;
        eprintln!("{}: {bytes} bytes, {} objects, of a scene of {scene_bytes} bytes", step["command"], step["objects"]);
        assert_eq!(step["kind"], "scene");
        // The delete holds its group of 101 objects; the others one object each.
        assert!(bytes * 50 < scene_bytes, "{} keeps {bytes} bytes of a {scene_bytes}-byte scene", step["command"]);
    }
    assert!(steps[0]["bytes"].as_u64().unwrap() as usize * 1000 < scene_bytes, "one object's edit is a thousandth of the scene at most");
    assert!(history["bytes"].as_u64().unwrap() as usize * 10 < scene_bytes);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn many_edits_of_a_huge_scene_stay_within_the_budget_and_keep_the_newest_steps() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = fresh_dir("undo-budget");
    run(&registry, &mut session, "scene.open", json!({"path": huge_scene(&dir)}));
    let roots = session.scene().children(None).to_vec();
    let edits = MAX_UNDO_STEPS + 20;
    for n in 0..edits {
        let id = roots[n * 17 % roots.len()].to_hex();
        run(&registry, &mut session, "scene.component.set", json!({"id": id, "component": "transform", "value": transform(n as f64 + 1.0)}));
    }
    let history = run(&registry, &mut session, "edit.history", json!({}));
    assert!(history["bytes"].as_u64().unwrap() as usize <= UNDO_BUDGET_BYTES);
    assert_eq!(history["undo"].as_array().unwrap().len(), MAX_UNDO_STEPS, "only the step count drops steps, the budget none");
    // The newest step goes back to the value before it.
    let last = roots[(edits - 1) * 17 % roots.len()];
    run(&registry, &mut session, "edit.undo", json!({}));
    let x = session.scene().get::<bayleaf_scene::components::Transform>(last).unwrap().position[0];
    assert!(x < (edits - 1) as f64, "the newest edit was undone: x = {x}");
    std::fs::remove_dir_all(&dir).ok();
}

/// The scene after each undo step, the last being the scene as it is now.
struct States {
    saved: Vec<String>,
    steps: usize,
}

impl States {
    fn new(session: &Session) -> Self {
        Self { saved: vec![saved(session)], steps: session.history().len() }
    }

    /// After a command: a new step adds the scene as it now is; otherwise (an edit merged into the
    /// step before, or a change outside the history) the scene the newest step leads to changed.
    fn after(&mut self, session: &Session) {
        let steps = session.history().len();
        if steps > self.steps {
            self.saved.push(saved(session));
        } else if let Some(last) = self.saved.last_mut() {
            *last = saved(session);
        }
        self.steps = steps;
    }
}

#[test]
fn undo_and_redo_of_every_kind_of_edit_give_back_each_saved_scene_exactly() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = fresh_dir("undo-mix");
    run(&registry, &mut session, "scene.saveAs", json!({"path": dir.join("level.bscene")}));
    let mut states = States::new(&session);
    let r = &registry;
    let edit = |session: &mut Session, states: &mut States, id: &str, params: Value| {
        let result = run(r, session, id, params);
        states.after(session);
        result
    };
    let id = |result: Value| result["id"].as_str().unwrap().to_owned();

    // Objects, a prefab and a linked copy of it.
    let mesh = json!({"model": "shapes/Cube.glb", "color": [0.5, 0.3, 0.1, 1], "metallic": 0, "roughness": 0.5});
    let crate_id = id(edit(&mut session, &mut states, "scene.object.create", json!({"name": "Crate", "components": {"mesh": mesh}})));
    edit(&mut session, &mut states, "scene.object.create", json!({"name": "Lid", "parent": crate_id}));
    edit(&mut session, &mut states, "scene.prefab.create", json!({"id": crate_id, "path": "crate.bprefab"}));
    let copy = id(edit(&mut session, &mut states, "scene.prefab.place", json!({"path": "crate.bprefab"})));
    // A group deleted with everything under it.
    let group = id(edit(&mut session, &mut states, "scene.object.create", json!({"name": "Group"})));
    let inner = id(edit(&mut session, &mut states, "scene.object.create", json!({"name": "Inner", "parent": group})));
    edit(&mut session, &mut states, "scene.object.create", json!({"name": "Deep", "parent": inner}));
    edit(&mut session, &mut states, "scene.object.create", json!({"name": "Beside", "parent": group}));
    edit(&mut session, &mut states, "scene.object.delete", json!({"id": group}));
    // Moves in the hierarchy and a component set.
    let a = id(edit(&mut session, &mut states, "scene.object.create", json!({"name": "A"})));
    let b = id(edit(&mut session, &mut states, "scene.object.create", json!({"name": "B"})));
    edit(&mut session, &mut states, "scene.object.reparent", json!({"id": b, "parent": a, "index": 0}));
    edit(&mut session, &mut states, "scene.object.reparent", json!({"id": copy, "parent": null, "index": 0}));
    edit(&mut session, &mut states, "scene.component.set", json!({"id": a, "component": "transform", "value": transform(2.0)}));
    // The prefab applied to its other copy.
    let sphere = json!({"model": "shapes/Sphere.glb", "color": [1, 0, 0, 1], "metallic": 0, "roughness": 0.5});
    edit(&mut session, &mut states, "scene.component.set", json!({"id": crate_id, "component": "mesh", "value": sphere}));
    edit(&mut session, &mut states, "scene.object.create", json!({"name": "Handle", "parent": crate_id}));
    edit(&mut session, &mut states, "scene.prefab.apply", json!({"id": crate_id}));
    // A graph edit between scene edits: the history is shared.
    edit(&mut session, &mut states, "graph.new", json!({"domain": "material"}));
    edit(&mut session, &mut states, "graph.node.add", json!({"kind": "color", "position": [0, 0]}));
    // A drag: one step for many edits.
    let before_drag = session.history().len();
    for x in 1..=5 {
        let params = json!({"id": a, "component": "transform", "value": transform(f64::from(x))});
        registry.execute_merging(&mut session, "scene.component.set", &params, Some("drag")).unwrap();
        states.after(&session);
    }
    assert_eq!(session.history().len(), before_drag + 1, "a drag is one step");
    edit(&mut session, &mut states, "scene.component.set", json!({"id": b, "component": "transform", "value": transform(9.0)}));

    // The prefab on its own, with its own history; closing it updates the copies in the scene.
    let steps = session.history().len();
    run(&registry, &mut session, "prefab.open", json!({"path": "crate.bprefab"}));
    assert!(session.history().is_empty(), "the prefab has its own history");
    let root = session.scene().children(None)[0].to_hex();
    run(&registry, &mut session, "scene.object.create", json!({"name": "Hinge", "parent": root}));
    let with_hinge = saved(&session);
    run(&registry, &mut session, "edit.undo", json!({}));
    run(&registry, &mut session, "edit.redo", json!({}));
    assert_eq!(saved(&session), with_hinge);
    run(&registry, &mut session, "prefab.save", json!({}));
    run(&registry, &mut session, "prefab.close", json!({}));
    states.after(&session);
    assert_eq!(session.history().len(), steps, "the scene's history waited underneath");

    // Back step by step to the start, then forward to the end, twice over.
    let saved_states = states.saved;
    assert_eq!(saved_states.len(), steps + 1);
    for _ in 0..2 {
        for expected in saved_states.iter().rev().skip(1) {
            run(&registry, &mut session, "edit.undo", json!({}));
            assert_eq!(&saved(&session), expected, "undo");
        }
        assert!(!session.can_undo());
        for expected in saved_states.iter().skip(1) {
            run(&registry, &mut session, "edit.redo", json!({}));
            assert_eq!(&saved(&session), expected, "redo");
        }
        assert!(!session.can_redo());
    }
    assert!(session.is_dirty());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn edit_history_lists_both_ways_and_takes_no_params() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let id = create(&registry, &mut session, json!({"name": "One"}));
    run(&registry, &mut session, "scene.object.duplicate", json!({"id": id}));
    run(&registry, &mut session, "edit.undo", json!({}));
    let history = run(&registry, &mut session, "edit.history", json!({}));
    assert_eq!(history["undo"][0]["command"], "scene.object.create");
    assert_eq!(history["redo"][0]["command"], "scene.object.duplicate");
    assert_eq!(history["redo"][0]["objects"], 1);
    assert!(registry.execute(&mut session, "edit.history", &json!({"steps": 5})).is_err());
}

/// Undo or redo back to where a file was saved takes away its unsaved mark, and only there: also
/// after a merged drag went on past the save, after a new edit replaced what was redone, and for a
/// graph, whose steps share the history with the scene's.
#[test]
fn going_back_to_where_a_file_was_saved_leaves_nothing_unsaved() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = fresh_dir("undo-saved-point");
    let id = create(&registry, &mut session, json!({"name": "Box"}));
    run(&registry, &mut session, "scene.saveAs", json!({"path": dir.join("s.bscene")}));
    let undo = |session: &mut Session| run(&registry, session, "edit.undo", Value::Null);
    let redo = |session: &mut Session| run(&registry, session, "edit.redo", Value::Null);

    create(&registry, &mut session, json!({"name": "Ball"}));
    create(&registry, &mut session, json!({"name": "Cone"}));
    undo(&mut session);
    assert!(session.is_dirty(), "one step past the save is still unsaved");
    undo(&mut session);
    assert!(!session.is_dirty(), "back where it was saved");
    undo(&mut session);
    assert!(session.is_dirty(), "before the save is unsaved again");
    redo(&mut session);
    assert!(!session.is_dirty(), "and redo comes back to the save");
    redo(&mut session);
    assert!(session.is_dirty());

    // A drag merges its moves into one step; saved in the middle of it, the rest is unsaved.
    let moved = |x: f64| json!({"id": id, "component": "transform", "value": {"position": [x, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}});
    registry.execute_merging(&mut session, "scene.component.set", &moved(1.0), Some("drag")).unwrap();
    run(&registry, &mut session, "scene.save", Value::Null);
    registry.execute_merging(&mut session, "scene.component.set", &moved(2.0), Some("drag")).unwrap();
    undo(&mut session);
    redo(&mut session);
    assert!(session.is_dirty(), "the whole drag went past the save");

    // A new edit after going back replaces what was saved, which no undo reaches any more.
    undo(&mut session);
    create(&registry, &mut session, json!({"name": "Other"}));
    undo(&mut session);
    assert!(session.is_dirty(), "the saved state was redo, which the new edit dropped");

    // A graph's saved point holds however scene steps go between.
    run(&registry, &mut session, "graph.new", json!({"domain": "material"}));
    run(&registry, &mut session, "graph.node.add", json!({"kind": "number"}));
    run(&registry, &mut session, "graph.save", json!({"path": dir.join("m.bmaterial")}));
    create(&registry, &mut session, json!({"name": "Between"}));
    run(&registry, &mut session, "graph.node.add", json!({"kind": "number"}));
    undo(&mut session);
    assert!(!session.graph().unwrap().dirty, "the graph is back where it was saved");
    undo(&mut session);
    undo(&mut session);
    assert!(session.graph().unwrap().dirty, "and unsaved before it");
    std::fs::remove_dir_all(&dir).ok();
}

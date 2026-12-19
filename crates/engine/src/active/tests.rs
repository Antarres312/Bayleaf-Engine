//! The on/off switch, driven only by commands (as an agent drives it through MCP).

use bayleaf_core::StableId;
use bayleaf_graph::{Graph, Link, PinRef};
use bayleaf_script::visual::CATALOG;
use serde_json::{Value, json};

use crate::{CommandRegistry, Session};

fn run(registry: &CommandRegistry, session: &mut Session, id: &str, params: Value) -> Value {
    registry.execute(session, id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn create(registry: &CommandRegistry, session: &mut Session, params: Value) -> StableId {
    let id = run(registry, session, "scene.object.create", params)["id"].as_str().unwrap().to_owned();
    StableId::parse_hex(&id).unwrap()
}

/// An event node with its settings, and the actions it runs in order, each with its values.
type Chain<'a> = (&'a str, Value, &'a [(&'a str, Value)]);

/// A visual script: each `(event, settings)` chain runs its actions in order. Values given to an
/// action with an `"object named"` key take that object (Find Object Named) as their target.
fn script(file: &std::path::Path, chains: &[Chain]) {
    let mut graph = Graph::empty(&CATALOG);
    for (event, settings, actions) in chains {
        let start = graph.add_node(&CATALOG, event, [0.0, 0.0]).unwrap();
        for (name, value) in settings.as_object().cloned().unwrap_or_default() {
            graph.set_value(&CATALOG, start, &name, value).unwrap();
        }
        let mut previous = (start, "then");
        for (kind, values) in *actions {
            let node = graph.add_node(&CATALOG, kind, [0.0, 0.0]).unwrap();
            for (name, value) in values.as_object().cloned().unwrap_or_default() {
                if name == "object named" {
                    let find = graph.add_node(&CATALOG, "findNamed", [0.0, 0.0]).unwrap();
                    graph.set_value(&CATALOG, find, "name", value).unwrap();
                    graph.connect(&CATALOG, Link { from: PinRef::new(find, "object"), to: PinRef::new(node, "target") }).unwrap();
                } else {
                    graph.set_value(&CATALOG, node, &name, value).unwrap();
                }
            }
            graph.connect(&CATALOG, Link { from: PinRef::new(previous.0, previous.1), to: PinRef::new(node, "run") }).unwrap();
            previous = (node, "then");
        }
    }
    std::fs::write(file, graph.to_json()).unwrap();
}

/// The objects drawn in the scene now, as the renderer gathers them.
fn drawn(session: &Session) -> Vec<StableId> {
    let camera = bayleaf_render::CameraView::framing(bayleaf_core::math::DVec3::ZERO, 10.0, 1.0);
    let options = bayleaf_render::FrameOptions {
        show_grid: false,
        selected: None,
        time: 0.0,
        shadows: bayleaf_render::ShadowSettings::DEFAULT,
        effects: bayleaf_render::Effects::DEFAULT,
    };
    bayleaf_render::extract(session.scene(), camera, options).items.iter().map(|i| i.object).collect()
}

fn z(session: &Session, id: StableId) -> f64 {
    session.scene().get::<bayleaf_scene::components::Transform>(id).unwrap().position[2]
}

fn console(registry: &CommandRegistry, session: &mut Session) -> String {
    run(registry, session, "play.status", Value::Null)["console"].to_string()
}

struct Room {
    registry: CommandRegistry,
    session: Session,
    dir: std::path::PathBuf,
    room: StableId,
    shelf: StableId,
    crate_id: StableId,
}

/// A Room with a Shelf in it, and a Crate on the shelf that drifts along Z by its script each step:
/// a cube with a collider, so it is drawn and rays meet it.
fn room(name: &str) -> Room {
    let dir = std::env::temp_dir().join(format!("bayleaf-active-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    script(&dir.join("drift.bscript"), &[("update", json!({}), &[("moveBy", json!({ "offset": [0, 0, 0.01] }))])]);
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    run(&registry, &mut session, "scene.saveAs", json!({ "path": dir.join("room.bscene") }));
    let room = create(&registry, &mut session, json!({ "name": "Room" }));
    let shelf = create(&registry, &mut session, json!({ "name": "Shelf", "parent": room }));
    let cube = json!({ "model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5 });
    let collider = json!({ "shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false });
    let crate_id = create(
        &registry,
        &mut session,
        json!({ "name": "Crate", "parent": shelf, "components": { "mesh": cube, "collider": collider, "scripts": [{ "module": "drift.bscript" }] } }),
    );
    Room { registry, session, dir, room, shelf, crate_id }
}

#[test]
fn an_object_under_one_switched_off_is_off_in_the_world_but_keeps_its_own_switch() {
    let Room { registry, mut session, dir, room, shelf, crate_id } = room("inherit");
    assert!(drawn(&session).contains(&crate_id));
    let changed = run(&registry, &mut session, "scene.object.setActive", json!({ "ids": [room], "active": false }));
    assert_eq!(changed["changed"], 1);
    // Only the Room was switched off: what is under it is off in the world through it.
    let inspected = run(&registry, &mut session, "scene.object.inspect", json!({ "id": crate_id }));
    assert_eq!((inspected["active"].clone(), inspected["activeInWorld"].clone()), (json!(true), json!(false)));
    assert!(!drawn(&session).contains(&crate_id), "a child of an object switched off is not drawn");
    let listed = run(&registry, &mut session, "scene.objects", Value::Null);
    assert_eq!(listed[0]["active"], false, "the listing says the Room is off");
    assert!(listed[0]["children"][0].get("active").is_none(), "and nothing for the Shelf, whose own switch is on");
    // Switching the Shelf on does not bring the Crate back while the Room is off.
    run(&registry, &mut session, "scene.object.setActive", json!({ "ids": [shelf], "active": true }));
    assert!(!drawn(&session).contains(&crate_id));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn switching_several_objects_is_one_undo_step_and_is_kept_in_the_scene_file() {
    let Room { registry, mut session, dir, room, shelf, crate_id } = room("undo");
    run(&registry, &mut session, "scene.object.setActive", json!({ "ids": [room, crate_id], "active": false }));
    assert!(session.is_dirty());
    run(&registry, &mut session, "scene.save", Value::Null);
    let saved = std::fs::read_to_string(dir.join("room.bscene")).unwrap();
    assert_eq!(saved.matches("\"active\": false").count(), 2, "the file keeps both switches: {saved}");
    run(&registry, &mut session, "edit.undo", Value::Null);
    assert!(session.scene().is_active(crate_id) && session.scene().is_active(room), "one undo switches both back on");
    run(&registry, &mut session, "scene.open", json!({ "path": dir.join("room.bscene") }));
    assert!(!session.scene().is_active_self(room) && !session.scene().is_active_self(crate_id) && session.scene().is_active_self(shelf));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_scripts_of_an_object_switched_off_wait_and_a_script_can_switch_it_on() {
    let Room { registry, mut session, dir, room, crate_id, .. } = room("scripts");
    // A Reward in a drawer, off; a Switch whose script switches the Reward on when told "open".
    script(
        &dir.join("reward.bscript"),
        &[
            ("start", json!({}), &[("log", json!({ "message": "reward started" }))]),
            ("activated", json!({}), &[("log", json!({ "message": "reward came on" }))]),
            ("deactivated", json!({}), &[("log", json!({ "message": "reward went off" }))]),
        ],
    );
    script(&dir.join("opener.bscript"), &[("message", json!({ "message": "open" }), &[("setActive", json!({ "object named": "Reward", "active": true }))])]);
    let reward = create(&registry, &mut session, json!({ "name": "Reward", "components": { "scripts": [{ "module": "reward.bscript" }] } }));
    let switch = create(&registry, &mut session, json!({ "name": "Switch", "components": { "scripts": [{ "module": "opener.bscript" }] } }));
    run(&registry, &mut session, "scene.object.setActive", json!({ "ids": [room, reward], "active": false }));
    run(&registry, &mut session, "play.start", Value::Null);
    run(&registry, &mut session, "play.step", json!({ "seconds": 0.05, "steps": 5 }));
    assert_eq!(z(&session, crate_id), 0.0, "the Crate's script did not run under the Room switched off");
    assert!(!console(&registry, &mut session).contains("reward started"), "the Reward's script waits to start");

    // Switched on during play: the Crate's script runs again, and the change is play's alone.
    let dirty = session.is_dirty();
    run(&registry, &mut session, "scene.object.setActive", json!({ "ids": [room], "active": true }));
    assert_eq!(session.is_dirty(), dirty, "a change in play does not mark the scene changed");
    run(&registry, &mut session, "play.step", json!({ "seconds": 0.05, "steps": 5 }));
    assert!(z(&session, crate_id) > 0.0, "the Crate's script runs once the Room is on");

    // A script switches the Reward on: its script starts, then hears it came on.
    run(&registry, &mut session, "play.message", json!({ "name": "open", "id": switch }));
    run(&registry, &mut session, "play.step", json!({ "seconds": 0.05, "steps": 1 }));
    assert!(session.scene().is_active(reward), "the Switch's script switched the Reward on: {}", console(&registry, &mut session));
    let said = console(&registry, &mut session);
    let (started, came_on) = (said.find("reward started"), said.find("reward came on"));
    assert!(started.is_some() && came_on.is_some() && started < came_on, "it starts, then comes on: {said}");
    run(&registry, &mut session, "scene.object.setActive", json!({ "ids": [reward], "active": false }));
    run(&registry, &mut session, "play.step", json!({ "seconds": 0.05, "steps": 1 }));
    assert!(console(&registry, &mut session).contains("reward went off"));

    // Stopping play puts the switches back as they were before it.
    run(&registry, &mut session, "play.stop", Value::Null);
    assert!(!session.scene().is_active_self(room) && !session.scene().is_active_self(reward));
    assert_eq!(z(&session, crate_id), 0.0);
    std::fs::remove_dir_all(&dir).ok();
}

#[cfg(feature = "physics")]
#[test]
fn rays_pass_through_an_object_switched_off_and_meet_it_again_when_it_is_on() {
    let Room { registry, mut session, dir, room, crate_id, .. } = room("rays");
    let ray = json!({ "origin": [0, 10, 0], "direction": [0, -1, 0] });
    let hit = |session: &mut Session| registry.execute(session, "physics.raycast", &ray).unwrap();
    assert_eq!(hit(&mut session)["object"], json!(crate_id), "outside play, in the scene as it is");
    run(&registry, &mut session, "scene.object.setActive", json!({ "ids": [room], "active": false }));
    assert_eq!(hit(&mut session)["hit"], false, "nothing under the Room switched off is met");
    run(&registry, &mut session, "play.start", Value::Null);
    run(&registry, &mut session, "play.step", json!({ "seconds": 0.05, "steps": 2 }));
    assert_eq!(hit(&mut session)["hit"], false, "nor while the game plays");
    // Its body comes back at once, before the next step.
    run(&registry, &mut session, "scene.object.setActive", json!({ "ids": [room], "active": true }));
    assert_eq!(hit(&mut session)["object"], json!(crate_id), "and comes back with the Room");
    run(&registry, &mut session, "scene.object.setActive", json!({ "ids": [room], "active": false }));
    assert_eq!(hit(&mut session)["hit"], false, "and goes again");
    run(&registry, &mut session, "play.stop", Value::Null);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_prefab_copy_keeps_its_parts_switch_as_its_own_change() {
    let Room { registry, mut session, dir, room, shelf, .. } = room("prefab");
    run(&registry, &mut session, "scene.prefab.create", json!({ "id": room, "path": "room.bprefab" }));
    let second = run(&registry, &mut session, "scene.prefab.place", json!({ "path": "room.bprefab" }))["id"].as_str().unwrap().to_owned();
    let second = StableId::parse_hex(&second).unwrap();
    let second_shelf = session.scene().children(Some(second))[0];
    run(&registry, &mut session, "scene.object.setActive", json!({ "ids": [second_shelf], "active": false }));
    let link = session.scene().get::<bayleaf_scene::components::Prefab>(second).unwrap().clone();
    assert!(link.overrides.iter().any(|o| o.ends_with("/active")), "the switch is the copy's own change: {:?}", link.overrides);
    // Applying the first copy to the file leaves the second's switch as it set it.
    run(&registry, &mut session, "scene.prefab.apply", json!({ "id": room }));
    assert!(!session.scene().is_active_self(session.scene().children(Some(second))[0]) && session.scene().is_active_self(shelf));
    // Reverting the second copy switches its shelf back on, as the file has it.
    run(&registry, &mut session, "scene.prefab.revert", json!({ "id": second }));
    assert!(session.scene().is_active_self(session.scene().children(Some(second))[0]));
    std::fs::remove_dir_all(&dir).ok();
}

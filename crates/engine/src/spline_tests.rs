//! The Splines module: its commands as undo steps in the object's own and in world space, Follow
//! Spline in play mode, Spread Along Spline's copies in the views, and scripts reading splines.

use bayleaf_core::StableId;
use bayleaf_core::math::{DMat4, DVec3};
use serde_json::{Value, json};

use crate::{CommandRegistry, Session};

/// A straight spline along X from 0 to 10 in its object's space.
fn straight() -> Value {
    json!({"points": [
        {"position": [0, 0, 0], "in": [-1, 0, 0], "out": [2, 0, 0]},
        {"position": [10, 0, 0], "in": [-2, 0, 0], "out": [1, 0, 0]}
    ], "closed": false})
}

fn create(registry: &CommandRegistry, session: &mut Session, params: Value) -> String {
    registry.execute(session, "scene.object.create", &params).unwrap()["id"].as_str().unwrap().to_owned()
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("bayleaf-splines-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn close(a: &Value, b: [f64; 3]) -> bool {
    a.as_array().is_some_and(|a| a.len() == 3 && a.iter().zip(b).all(|(x, y)| (x.as_f64().unwrap_or(f64::NAN) - y).abs() < 1e-3))
}

fn world(session: &Session, id: &str) -> DMat4 {
    session.scene().world_matrix(StableId::parse_hex(id).unwrap()).unwrap()
}

/// "Path" placed at z 5 and scaled 2, so its straight spline runs from x 0 to x 20 in the world.
fn path_session() -> (CommandRegistry, Session, String) {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let transform = json!({"position": [0, 0, 5], "rotation": [0, 0, 0], "scale": [2, 2, 2]});
    let id = create(&registry, &mut session, json!({"name": "Path", "components": {"transform": transform, "spline": straight()}}));
    (registry, session, id)
}

#[test]
fn sampling_and_the_nearest_point_are_in_world_space() {
    let (registry, mut session, id) = path_session();
    let read = registry.execute(&mut session, "spline.get", &json!({"id": id})).unwrap();
    assert!((read["length"].as_f64().unwrap() - 20.0).abs() < 1e-3, "scaled 2, the 10 long spline is 20 long: {read}");
    assert!(close(&read["points"][1]["position"], [10.0, 0.0, 0.0]), "points stay in the object's space");
    let half = registry.execute(&mut session, "spline.sample", &json!({"id": id, "fraction": 0.5})).unwrap();
    assert!(close(&half["position"], [10.0, 0.0, 5.0]), "{half}");
    assert!(close(&half["direction"], [1.0, 0.0, 0.0]));
    let at = registry.execute(&mut session, "spline.sample", &json!({"id": id, "distance": 5})).unwrap();
    assert!(close(&at["position"], [5.0, 0.0, 5.0]), "distances are world units: {at}");
    let near = registry.execute(&mut session, "spline.nearest", &json!({"id": id, "point": [6, 3, 5]})).unwrap();
    assert!(close(&near["position"], [6.0, 0.0, 5.0]), "{near}");
    assert!((near["gap"].as_f64().unwrap() - 3.0).abs() < 1e-3);
    for bad in [json!({"id": id}), json!({"id": id, "distance": 1, "fraction": 0.5}), json!({"id": id, "fraction": f64::NAN})] {
        assert!(registry.execute(&mut session, "spline.sample", &bad).is_err(), "{bad}");
    }
}

#[test]
fn each_edit_is_one_undo_step_and_a_refused_one_changes_nothing() {
    let (registry, mut session, id) = path_session();
    let length = |session: &mut Session| registry.execute(session, "spline.get", &json!({"id": id})).unwrap()["length"].as_f64().unwrap();
    let before = session.scene().to_doc();

    // Adding between two points splits the segment where it is: the curve keeps its shape.
    let added = registry.execute(&mut session, "spline.point.add", &json!({"id": id, "after": 0})).unwrap();
    assert_eq!((added["index"].as_u64(), added["count"].as_u64()), (Some(1), Some(3)));
    assert!((length(&mut session) - 20.0).abs() < 1e-3, "a point added in the middle keeps the curve");
    // Moving by a world position lands in the object's own space.
    let moved = registry.execute(&mut session, "spline.point.move", &json!({"id": id, "index": 1, "position": [10, 4, 5], "world": true})).unwrap();
    assert!(close(&moved["position"], [5.0, 2.0, 0.0]), "{moved}");
    assert!(length(&mut session) > 20.0, "a bent spline is longer");
    // Setting one handle turns the other the opposite way, keeping its length.
    let read = registry.execute(&mut session, "spline.get", &json!({"id": id})).unwrap();
    let in_before = DVec3::from(serde_json::from_value::<[f64; 3]>(read["points"][1]["in"].clone()).unwrap());
    let set = registry.execute(&mut session, "spline.handle.set", &json!({"id": id, "index": 1, "handle": "out", "offset": [0, 0, 3]})).unwrap();
    let in_after = DVec3::from(serde_json::from_value::<[f64; 3]>(set["in"].clone()).unwrap());
    assert!((in_after.length() - in_before.length()).abs() < 1e-9 && in_after.dot(DVec3::Z) < 0.0, "{set}");
    registry.execute(&mut session, "spline.closed", &json!({"id": id, "closed": true})).unwrap();
    registry.execute(&mut session, "spline.point.remove", &json!({"id": id, "index": 1})).unwrap();

    // Five edits, five undo steps back to the start.
    for _ in 0..5 {
        registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    }
    assert_eq!(session.scene().to_doc(), before, "each edit was one undo step");

    // Two points are the fewest; out-of-reach numbers and indexes past the end are refused.
    for (command, bad) in [
        ("spline.point.remove", json!({"id": id, "index": 0})),
        ("spline.point.move", json!({"id": id, "index": 0, "position": [1e300, 0, 0]})),
        ("spline.point.move", json!({"id": id, "index": 7, "position": [0, 0, 0]})),
        ("spline.point.add", json!({"id": id, "after": 2})),
        ("spline.handle.set", json!({"id": id, "index": 0, "handle": "in"})),
        ("spline.handle.set", json!({"id": id, "index": 0, "handle": "in", "offset": [0, 0, 1], "end": [0, 0, 1]})),
    ] {
        assert!(registry.execute(&mut session, command, &bad).is_err(), "{command} accepted {bad}");
        assert_eq!(session.scene().to_doc(), before, "{command} changed the scene on a refusal");
    }
}

#[test]
fn a_drags_moves_under_one_key_undo_together() {
    let (registry, mut session, id) = path_session();
    let before = session.scene().to_doc();
    for x in [1.0, 2.0, 3.0] {
        let params = json!({"id": id, "index": 0, "position": [x, 0, 0]});
        registry.execute_merging(&mut session, "spline.point.move", &params, Some("spline drag 1")).unwrap();
    }
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(session.scene().to_doc(), before, "the whole drag undoes at once");
}

#[test]
fn a_point_added_past_the_end_goes_on_the_way_the_spline_runs() {
    let (registry, mut session, id) = path_session();
    registry.execute(&mut session, "spline.point.add", &json!({"id": id})).unwrap();
    let read = registry.execute(&mut session, "spline.get", &json!({"id": id})).unwrap();
    let last = &read["points"][2]["position"];
    assert!(last[0].as_f64().unwrap() > 10.0, "past the last point along +X: {read}");
    assert!((read["length"].as_f64().unwrap() - 40.0).abs() < 1.0, "about twice as long");
}

/// The world forward (-Z) of object `id`.
fn forward(session: &Session, id: &str) -> DVec3 {
    world(session, id).transform_vector3(DVec3::NEG_Z).normalize()
}

#[test]
fn followers_loop_stop_and_turn_back_along_their_spline_in_play() {
    let (registry, mut session, path) = path_session();
    let follower = |repeat: &str| json!({"spline": "Path", "speed": 4, "start": 0, "repeat": repeat, "facing": "forward"});
    let looping = create(&registry, &mut session, json!({"name": "Loop", "components": {"followSpline": follower("loop")}}));
    let once = create(&registry, &mut session, json!({"name": "Once", "components": {"followSpline": follower("once")}}));
    let bouncing = create(&registry, &mut session, json!({"name": "Bounce", "components": {"followSpline": follower("backAndForth")}}));
    // An empty spline name means the parent's; its place is in the parent's space.
    let child = create(&registry, &mut session, json!({"name": "Child", "parent": path, "components": {"followSpline": {"speed": 4, "facing": "none"}}}));
    let before = session.scene().to_doc();
    let at = |session: &Session, id: &str| world(session, id).transform_point3(DVec3::ZERO);

    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 1.0})).unwrap();
    assert!(at(&session, &looping).distance(DVec3::new(4.0, 0.0, 5.0)) < 0.05, "4 along: {}", at(&session, &looping));
    assert!(forward(&session, &looping).dot(DVec3::X) > 0.99, "facing the way it goes");
    assert!(at(&session, &child).distance(DVec3::new(4.0, 0.0, 5.0)) < 0.05, "the child follows its parent's spline in the world");

    for seconds in [1.0, 1.0, 1.0, 1.0, 1.0, 0.5] {
        registry.execute(&mut session, "play.step", &json!({"seconds": seconds})).unwrap();
    }
    // 26 along a 20 long spline.
    assert!(at(&session, &looping).distance(DVec3::new(6.0, 0.0, 5.0)) < 0.1, "round again: {}", at(&session, &looping));
    assert!(at(&session, &once).distance(DVec3::new(20.0, 0.0, 5.0)) < 0.05, "held at the end: {}", at(&session, &once));
    assert!(at(&session, &bouncing).distance(DVec3::new(14.0, 0.0, 5.0)) < 0.1, "on its way back: {}", at(&session, &bouncing));
    assert!(forward(&session, &bouncing).dot(DVec3::NEG_X) > 0.99, "and facing back");

    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    assert_eq!(session.scene().to_doc(), before, "stopping puts everything back");
}

#[test]
fn a_follower_of_a_spline_that_moves_with_it_stays_and_says_why() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let id = create(&registry, &mut session, json!({"name": "Self", "components": {"spline": straight(), "followSpline": {"spline": "Self"}}}));
    let before = session.scene().component(StableId::parse_hex(&id).unwrap(), "transform").unwrap();
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.5})).unwrap();
    assert_eq!(session.scene().component(StableId::parse_hex(&id).unwrap(), "transform").unwrap(), before);
    let told = session.console().iter().filter(|line| line.text.contains("Follow Spline does not move")).count();
    assert_eq!(told, 1, "said once, not every step");
}

/// The world places of the draw items of object `id` in a frame of the session's scene.
fn drawn(session: &Session, id: &str) -> Vec<DVec3> {
    let id = StableId::parse_hex(id).unwrap();
    let mut materials = session.material_library();
    let mut cache = bayleaf_render::assets::AssetCache::new();
    let allow = |path: &std::path::Path| Ok(path.to_path_buf());
    let mut files =
        bayleaf_render::FileAssets { base: session.script_dir(), materials: &mut materials, cache: &mut cache, allow: &allow, warnings: Vec::new() };
    let graphics = crate::project_cmds::settings_of(session).graphics;
    let effects = bayleaf_render::Effects { show: false, allowed: graphics.effects.render(), camera: None };
    let options = bayleaf_render::FrameOptions { show_grid: false, selected: None, time: 0.0, shadows: graphics.shadows(), effects };
    let camera = bayleaf_render::CameraView::framing(DVec3::new(10.0, 0.0, 5.0), 30.0, 1.0);
    let frame = bayleaf_render::extract_with(session.scene(), camera, options, &mut crate::animation::Posed::new(&mut files, session));
    // The frame's coordinates are about its origin.
    frame.items.iter().filter(|i| i.object == id).map(|i| i.model.w_axis.truncate().as_dvec3() + frame.camera.origin).collect()
}

#[test]
fn copies_spread_along_a_spline_follow_its_edits() {
    let dir = temp_dir("spread");
    std::fs::write(dir.join("post.obj"), "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    let (registry, mut session, path) = path_session();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("road.bscene")})).unwrap();
    let spread = json!({"spline": "Path", "model": "post.obj", "spacing": 5, "align": true, "scale": 1});
    let fence = create(&registry, &mut session, json!({"name": "Fence", "components": {"spreadAlongSpline": spread}}));
    let places = |session: &Session| drawn(session, &fence);
    let first = places(&session);
    assert_eq!(first.len(), 5, "0, 5, 10, 15 and 20 along a 20 long spline: {first:?}");
    assert!(first.iter().all(|p| (p.z - 5.0).abs() < 1e-3 && p.x > -1e-3 && p.x < 20.001), "on the spline: {first:?}");

    // Twice as long, twice as many: the copies follow the spline as it is edited.
    registry.execute(&mut session, "spline.point.move", &json!({"id": path, "index": 1, "position": [20, 0, 0]})).unwrap();
    assert_eq!(places(&session).len(), 9);
    // A model that cannot be read is not left out: a basic shape stands in for it, as for a Mesh.
    registry
        .execute(
            &mut session,
            "scene.component.set",
            &json!({"id": fence, "component": "spreadAlongSpline", "value": {"spline": "Path", "model": "gone.obj", "spacing": 5}}),
        )
        .unwrap();
    assert_eq!(places(&session).len(), 9, "the copies of a missing model still show");
    // Without its spline nothing is drawn.
    registry.execute(&mut session, "scene.component.remove", &json!({"id": path, "component": "spline"})).unwrap();
    assert!(places(&session).is_empty());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_script_reads_the_place_on_a_spline() {
    use bayleaf_graph::{Graph, Link, PinRef};
    use bayleaf_script::visual::CATALOG;
    let dir = temp_dir("script");
    let mut graph = Graph::empty(&CATALOG);
    let update = graph.add_node(&CATALOG, "update", [0.0, 0.0]).unwrap();
    let on = graph.add_node(&CATALOG, "splineAt", [0.0, 0.0]).unwrap();
    graph.set_value(&CATALOG, on, "object", json!("Path")).unwrap();
    graph.set_value(&CATALOG, on, "distance", json!(7.0)).unwrap();
    let place = graph.add_node(&CATALOG, "setPosition", [0.0, 0.0]).unwrap();
    graph.connect(&CATALOG, Link { from: PinRef::new(update, "then"), to: PinRef::new(place, "run") }).unwrap();
    graph.connect(&CATALOG, Link { from: PinRef::new(on, "point"), to: PinRef::new(place, "position") }).unwrap();
    std::fs::write(dir.join("ride.bscript"), graph.to_json()).unwrap();

    let (registry, mut session, _) = path_session();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("ride.bscene")})).unwrap();
    let rider = create(&registry, &mut session, json!({"name": "Rider", "components": {"scripts": [{"module": "ride.bscript"}]}}));
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.1})).unwrap();
    let at = world(&session, &rider).transform_point3(DVec3::ZERO);
    assert!(at.distance(DVec3::new(7.0, 0.0, 5.0)) < 1e-3, "7 along the spline, in the world: {at}");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn spline_commands_say_so_on_an_object_without_a_spline() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let id = create(&registry, &mut session, json!({"name": "Plain"}));
    let asks = [
        ("spline.get", json!({"id": id})),
        ("spline.point.add", json!({"id": id})),
        ("spline.point.remove", json!({"id": id, "index": 0})),
        ("spline.point.move", json!({"id": id, "index": 0, "position": [0, 0, 0]})),
        ("spline.handle.set", json!({"id": id, "index": 0, "handle": "in", "offset": [0, 0, 1]})),
        ("spline.closed", json!({"id": id, "closed": true})),
        ("spline.sample", json!({"id": id, "distance": 0})),
        ("spline.nearest", json!({"id": id, "point": [0, 0, 0]})),
    ];
    assert_eq!(asks.len(), crate::spline_cmds::IDS.len());
    for (command, params) in asks {
        match registry.execute(&mut session, command, &params) {
            Err(crate::CommandError::Said(said)) => assert!(said.to_string().contains("has no Spline"), "{command}: {said}"),
            other => panic!("{command} worked without a Spline or failed otherwise: {other:?}"),
        }
    }
}

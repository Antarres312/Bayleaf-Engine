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
    let camera = bayleaf_render::CameraView::framing(DVec3::new(10.0, 0.0, 5.0), 30.0, 1.0);
    let (items, origin) = drawn_items(session, id, camera);
    // The frame's coordinates are about its origin.
    items.iter().map(|i| i.model.w_axis.truncate().as_dvec3() + origin).collect()
}

/// The items object `id` adds to a frame `camera` sees, and the world point the frame's
/// coordinates start from.
fn drawn_items(session: &Session, id: &str, camera: bayleaf_render::CameraView) -> (Vec<bayleaf_render::DrawItem>, DVec3) {
    let id = StableId::parse_hex(id).unwrap();
    let mut materials = session.material_library();
    let mut cache = bayleaf_render::assets::AssetCache::new();
    let allow = |path: &std::path::Path| Ok(path.to_path_buf());
    let mut files =
        bayleaf_render::FileAssets { base: session.script_dir(), materials: &mut materials, cache: &mut cache, allow: &allow, warnings: Vec::new() };
    let graphics = crate::project_cmds::settings_of(session).graphics;
    let effects = bayleaf_render::Effects { show: false, allowed: graphics.effects.render(), camera: None };
    let options = bayleaf_render::FrameOptions { show_grid: false, selected: None, time: 0.0, shadows: graphics.shadows(), effects };
    let frame = bayleaf_render::extract_with(session.scene(), camera, options, &mut crate::animation::Posed::new(&mut files, session));
    (frame.items.into_iter().filter(|i| i.object == id).collect(), frame.camera.origin)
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

/// Point on Spline and Spline Length, the Splines module's node kinds (registered through the node
/// framework): where the object is along it, which way it runs there, and how long it is.
#[test]
fn a_script_reads_the_place_on_a_spline() {
    use bayleaf_graph::{Graph, Link, PinRef};
    let catalog = crate::catalog_for_domain("script").unwrap();
    let dir = temp_dir("script");
    let mut graph = Graph::empty(catalog);
    let mut node = |kind: &str| graph.add_node(catalog, kind, [0.0, 0.0]).unwrap();
    let (update, on, length, gate, place, said_length, said_way) =
        (node("update"), node("splineAt"), node("splineLength"), node("branch"), node("setPosition"), node("log"), node("log"));
    for (n, name, value) in [
        (on, "object", json!("Path")),
        (on, "distance", json!(7.0)),
        (length, "object", json!("Path")),
        (said_length, "message", json!("length")),
        (said_way, "message", json!("way")),
    ] {
        graph.set_value(catalog, n, name, value).unwrap();
    }
    for (from, out, to, input) in [
        (update, "then", gate, "run"),
        (on, "found", gate, "condition"),
        (gate, "true", place, "run"),
        (on, "point", place, "position"),
        (place, "then", said_length, "run"),
        (length, "length", said_length, "value"),
        (said_length, "then", said_way, "run"),
        (on, "direction", said_way, "value"),
    ] {
        graph.connect(catalog, Link { from: PinRef::new(from, out), to: PinRef::new(to, input) }).unwrap();
    }
    std::fs::write(dir.join("ride.bscript"), graph.to_json()).unwrap();

    let (registry, mut session, _) = path_session();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("ride.bscene")})).unwrap();
    let rider = create(&registry, &mut session, json!({"name": "Rider", "components": {"scripts": [{"module": "ride.bscript"}]}}));
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 0.1})).unwrap();
    let at = world(&session, &rider).transform_point3(DVec3::ZERO);
    assert!(at.distance(DVec3::new(7.0, 0.0, 5.0)) < 1e-3, "7 along the spline, in the world: {at}");
    let console = registry.execute(&mut session, "console.read", &Value::Null).unwrap().to_string();
    assert!(console.contains("length 20"), "the whole length, scaled 2: {console}");
    assert!(console.contains("way (1, 0, 0)"), "it runs along X there: {console}");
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
        ("spline.point.set", json!({"id": id, "index": 0, "mode": "corner"})),
        ("spline.closed", json!({"id": id, "closed": true})),
        ("spline.snap", json!({"id": id})),
        ("spline.sample", json!({"id": id, "distance": 0})),
        ("spline.nearest", json!({"id": id, "point": [0, 0, 0]})),
        ("spline.bend.get", json!({"id": id})),
        ("spline.spread.makeObjects", json!({"id": id})),
    ];
    assert_eq!(asks.len(), crate::spline_cmds::IDS.len());
    for (command, params) in asks {
        match registry.execute(&mut session, command, &params) {
            Err(crate::CommandError::Said(said)) => {
                let said = said.to_string();
                let lacks = ["has no Spline", "has no Bend Along Spline", "has no Spread Along Spline"];
                assert!(lacks.iter().any(|l| said.contains(l)), "{command}: {said}");
            }
            other => panic!("{command} worked without a Spline or failed otherwise: {other:?}"),
        }
    }
}

fn points(registry: &CommandRegistry, session: &mut Session, id: &str) -> Vec<Value> {
    registry.execute(session, "spline.get", &json!({"id": id})).unwrap()["points"].as_array().unwrap().clone()
}

fn vector(v: &Value) -> DVec3 {
    DVec3::from(serde_json::from_value::<[f64; 3]>(v.clone()).unwrap())
}

#[test]
fn corner_points_follow_their_neighbours_smooth_ones_mirror_and_free_ones_do_not() {
    let (registry, mut session, id) = path_session();
    registry.execute(&mut session, "spline.point.add", &json!({"id": id, "position": [20, 0, 0]})).unwrap();
    let before = session.scene().to_doc();

    // A corner's handles point a third of the way to its neighbours, and follow them.
    let set = registry.execute(&mut session, "spline.point.set", &json!({"id": id, "index": 1, "mode": "corner"})).unwrap();
    assert!(close(&set["in"], [-10.0 / 3.0, 0.0, 0.0]) && close(&set["out"], [10.0 / 3.0, 0.0, 0.0]), "{set}");
    registry.execute(&mut session, "spline.point.move", &json!({"id": id, "index": 2, "position": [10, 0, 6]})).unwrap();
    let after = points(&registry, &mut session, &id);
    assert!(close(&after[1]["out"], [0.0, 0.0, 2.0]), "the corner's handle turned to the moved neighbour: {}", after[1]);
    assert_eq!(after[1]["mode"], "corner");

    // Setting a corner's handle by hand frees it; a free point's other handle stays.
    let freed = registry.execute(&mut session, "spline.handle.set", &json!({"id": id, "index": 1, "handle": "out", "offset": [1, 0, 1]})).unwrap();
    assert_eq!(freed["mode"], "free");
    assert!(close(&freed["in"], [-10.0 / 3.0, 0.0, 0.0]), "the other handle stayed: {freed}");
    // Smooth puts them on one line, each keeping its length; then one turns the other.
    let smooth = registry.execute(&mut session, "spline.point.set", &json!({"id": id, "index": 1, "mode": "smooth"})).unwrap();
    let (i, o) = (vector(&smooth["in"]), vector(&smooth["out"]));
    assert!(i.cross(o).length() < 1e-9 && i.dot(o) < 0.0, "opposite on one line: {smooth}");
    assert!((i.length() - 10.0 / 3.0).abs() < 1e-9 && (o.length() - 2f64.sqrt()).abs() < 1e-9, "each kept its length: {smooth}");
    let turned = registry.execute(&mut session, "spline.handle.set", &json!({"id": id, "index": 1, "handle": "out", "offset": [0, 0, 1]})).unwrap();
    assert!(vector(&turned["in"]).dot(DVec3::Z) < -1.0, "a smooth point's other handle turns: {turned}");

    // Five edits, five undo steps; a refused one changes nothing.
    for _ in 0..5 {
        registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    }
    assert_eq!(session.scene().to_doc(), before, "each edit was one undo step");
    for bad in [json!({"id": id, "index": 0}), json!({"id": id, "index": 0, "mode": "bent"}), json!({"id": id, "index": 0, "roll": 1e6})] {
        assert!(registry.execute(&mut session, "spline.point.set", &bad).is_err(), "{bad}");
        assert_eq!(session.scene().to_doc(), before);
    }
}

#[test]
fn a_roll_turns_what_sampling_and_followers_take_for_up() {
    let (registry, mut session, path) = path_session();
    for index in [0, 1] {
        registry.execute(&mut session, "spline.point.set", &json!({"id": path, "index": index, "roll": 90})).unwrap();
    }
    let at = registry.execute(&mut session, "spline.sample", &json!({"id": path, "fraction": 0.5})).unwrap();
    // Running along +X, rolled a quarter turn to the right: up is +Z.
    assert!(close(&at["up"], [0.0, 0.0, 1.0]), "{at}");
    let rider = create(&registry, &mut session, json!({"name": "Rider", "components": {"followSpline": {"spline": "Path", "speed": 4, "facing": "forward"}}}));
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    registry.execute(&mut session, "play.step", &json!({"seconds": 1.0})).unwrap();
    let up = world(&session, &rider).transform_vector3(DVec3::Y).normalize();
    assert!(up.distance(DVec3::Z) < 1e-3, "the follower leans with the roll: {up}");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
}

#[test]
fn a_spread_turns_into_child_objects_where_its_copies_were_in_one_step() {
    let (registry, mut session, _) = path_session();
    let spread = json!({"spline": "Path", "spacing": 5, "scale": 1});
    let fence = create(&registry, &mut session, json!({"name": "Fence", "components": {"spreadAlongSpline": spread}}));
    let before = session.scene().to_doc();
    let made = registry.execute(&mut session, "spline.spread.makeObjects", &json!({"id": fence, "collider": "box"})).unwrap();
    assert_eq!(made["count"], 5, "{made}");
    let fence_id = StableId::parse_hex(&fence).unwrap();
    let children = session.scene().children(Some(fence_id)).to_vec();
    assert_eq!(children.len(), 5, "each copy is a child of the spread's object");
    let places: Vec<DVec3> = children.iter().map(|c| session.scene().world_matrix(*c).unwrap().transform_point3(DVec3::ZERO)).collect();
    for (i, at) in places.iter().enumerate() {
        assert!(at.distance(DVec3::new(5.0 * i as f64, 0.0, 5.0)) < 1e-3, "where copy {i} was drawn: {places:?}");
    }
    let first = children[0];
    assert!(session.scene().get::<bayleaf_scene::components::Mesh>(first).is_some_and(|m| m.model == bayleaf_scene::spline::DEFAULT_MODEL));
    assert!(session.scene().get::<bayleaf_scene::components::Collider>(first).is_some(), "with the collider asked for");
    assert!(session.scene().get::<bayleaf_scene::spline::SpreadAlongSpline>(fence_id).is_none(), "the spread is gone, so nothing is drawn twice");
    #[cfg(feature = "physics")]
    {
        let hit = registry.execute(&mut session, "physics.raycast", &json!({"origin": [10, 10, 5], "direction": [0, -1, 0]})).unwrap();
        assert_eq!(hit["name"], "Fence 3", "the copies collide now: {hit}");
    }
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(session.scene().to_doc(), before, "one undo step");

    // Without a spline to spread along, nothing is made and nothing changes.
    registry.execute(&mut session, "scene.component.set", &json!({"id": fence, "component": "spreadAlongSpline", "value": {"spline": "Nowhere"}})).unwrap();
    let before = session.scene().to_doc();
    assert!(registry.execute(&mut session, "spline.spread.makeObjects", &json!({"id": fence})).is_err());
    assert_eq!(session.scene().to_doc(), before);
}

/// A box model 1 long along Z, 2 wide and 0.2 high, in `dir`.
fn plank(dir: &std::path::Path) {
    let mut obj = String::new();
    for (x, y, z) in
        [(-1.0, 0.0, -0.5), (1.0, 0.0, -0.5), (1.0, 0.2, -0.5), (-1.0, 0.2, -0.5), (-1.0, 0.0, 0.5), (1.0, 0.0, 0.5), (1.0, 0.2, 0.5), (-1.0, 0.2, 0.5)]
    {
        obj.push_str(&format!("v {x} {y} {z}\n"));
    }
    obj.push_str("f 1 2 3\nf 1 3 4\nf 5 7 6\nf 5 8 7\nf 4 3 7\nf 4 7 8\nf 1 6 2\nf 1 5 6\nf 1 4 8\nf 1 8 5\nf 2 6 7\nf 2 7 3\n");
    std::fs::write(dir.join("plank.obj"), obj).unwrap();
}

#[test]
fn a_model_bent_along_a_spline_follows_it_and_its_edits_and_is_drawn() {
    let dir = temp_dir("bend");
    plank(&dir);
    let (registry, mut session, path) = path_session();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("road.bscene")})).unwrap();
    let bend = json!({"spline": "Path", "model": "plank.obj", "fit": "repeat"});
    let road = create(&registry, &mut session, json!({"name": "Road", "components": {"bendAlongSpline": bend}}));
    let read = registry.execute(&mut session, "spline.bend.get", &json!({"id": road})).unwrap();
    // 20 long in the world, a model 1 long: 20 copies of 8 vertices.
    assert_eq!((read["copies"].as_u64(), read["vertices"].as_u64(), read["capped"].as_bool()), (Some(20), Some(160), Some(false)), "{read}");
    let (min, max) = (vector(&read["bounds"]["min"]), vector(&read["bounds"]["max"]));
    assert!(min.x > -1e-3 && max.x < 20.001 && (min.z - 4.0).abs() < 1e-3 && (max.z - 6.0).abs() < 1e-3, "along the spline, 2 wide: {read}");

    // Drawn as one mesh of the bent copies, in the world where the spline is.
    let drawn = drawn(&session, &road);
    assert_eq!(drawn.len(), 1, "one item: {drawn:?}");

    // A bend in the spline bends the model: it reaches up to the moved point.
    registry.execute(&mut session, "spline.point.move", &json!({"id": path, "index": 1, "position": [10, 5, 0]})).unwrap();
    let bent = registry.execute(&mut session, "spline.bend.get", &json!({"id": road})).unwrap();
    assert!(vector(&bent["bounds"]["max"]).y > 9.0, "the model climbs with the spline: {bent}");
    // Stretch lays one copy over all of it.
    registry
        .execute(
            &mut session,
            "scene.component.set",
            &json!({"id": road, "component": "bendAlongSpline", "value": {"spline": "Path", "model": "plank.obj", "fit": "stretch"}}),
        )
        .unwrap();
    assert_eq!(registry.execute(&mut session, "spline.bend.get", &json!({"id": road})).unwrap()["copies"], 1);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_long_bent_model_is_drawn_in_pieces_and_a_view_takes_only_those_it_sees() {
    let dir = temp_dir("bend-pieces");
    plank(&dir);
    let (registry, mut session, path) = path_session();
    // 400 long in the world.
    registry.execute(&mut session, "spline.point.move", &json!({"id": path, "index": 1, "position": [200, 0, 0]})).unwrap();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("long.bscene")})).unwrap();
    let road = create(&registry, &mut session, json!({"name": "Road", "components": {"bendAlongSpline": {"spline": "Path", "model": "plank.obj"}}}));
    let read = registry.execute(&mut session, "spline.bend.get", &json!({"id": road})).unwrap();
    let pieces = read["pieces"].as_u64().unwrap() as usize;
    assert!(pieces > 1, "{read}");
    // Seen whole, every piece is drawn, together every triangle, each piece shorter than the road.
    let whole = bayleaf_render::CameraView::framing(DVec3::new(200.0, 0.0, 5.0), 250.0, 1.0);
    let (all, _) = drawn_items(&session, &road, whole);
    assert_eq!(all.len(), pieces);
    let triangles: usize = all.iter().map(|i| i.mesh.as_ref().unwrap().indices.len() / 3).sum();
    assert_eq!(triangles as u64, read["triangles"].as_u64().unwrap());
    assert!(all.iter().all(|i| { i.mesh.as_ref().unwrap().max[0] - i.mesh.as_ref().unwrap().min[0] < 400.0 / 2.0 }));
    // Looking across the road's start from close by, the far pieces are left out.
    let near = bayleaf_render::CameraView::look_at_world(DVec3::new(5.0, 5.0, -10.0), DVec3::new(5.0, 0.0, 5.0), 60.0, 1.0);
    let (seen, _) = drawn_items(&session, &road, near);
    assert!(!seen.is_empty() && seen.len() < pieces, "{} of {pieces}", seen.len());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_bent_model_over_the_vertex_limit_lays_fewer_copies_and_says_so() {
    let dir = temp_dir("bend-limit");
    // A model of many vertices along a long spline.
    let mut obj = String::new();
    for i in 0..2000 {
        let z = f64::from(i) / 2000.0 - 0.5;
        obj.push_str(&format!("v -1 0 {z}\nv 1 0 {z}\nv 0 1 {z}\n"));
    }
    for i in 0..2000 {
        obj.push_str(&format!("f {} {} {}\n", i * 3 + 1, i * 3 + 2, i * 3 + 3));
    }
    std::fs::write(dir.join("dense.obj"), obj).unwrap();
    let (registry, mut session, path) = path_session();
    registry.execute(&mut session, "spline.point.move", &json!({"id": path, "index": 1, "position": [100, 0, 0]})).unwrap();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("long.bscene")})).unwrap();
    let road = create(&registry, &mut session, json!({"name": "Road", "components": {"bendAlongSpline": {"spline": "Path", "model": "dense.obj"}}}));
    let read = registry.execute(&mut session, "spline.bend.get", &json!({"id": road})).unwrap();
    assert_eq!(read["capped"], true, "{read}");
    assert!(read["copies"].as_u64() < read["wanted"].as_u64(), "{read}");
    assert!(read["vertices"].as_u64().unwrap() <= read["limit"].as_u64().unwrap(), "within the limit: {read}");
    assert!(read["message"].as_str().is_some_and(|m| m.contains("first")), "and says what was drawn: {read}");
    std::fs::remove_dir_all(&dir).ok();
}

#[cfg(feature = "physics")]
#[test]
fn a_bent_model_that_collides_is_met_by_physics_and_one_that_does_not_is_not() {
    let dir = temp_dir("bend-collide");
    plank(&dir);
    let (registry, mut session, _) = path_session();
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("rail.bscene")})).unwrap();
    let rail = create(&registry, &mut session, json!({"name": "Rail", "components": {"bendAlongSpline": {"spline": "Path", "model": "plank.obj"}}}));
    let down = |session: &mut Session| registry.execute(session, "physics.raycast", &json!({"origin": [7, 10, 5], "direction": [0, -1, 0]})).unwrap();
    assert_eq!(down(&mut session)["hit"], false, "drawn only, unless it collides");
    let value = json!({"spline": "Path", "model": "plank.obj", "collides": true});
    registry.execute(&mut session, "scene.component.set", &json!({"id": rail, "component": "bendAlongSpline", "value": value})).unwrap();
    let hit = down(&mut session);
    assert_eq!(hit["name"], "Rail", "{hit}");
    assert!((hit["distance"].as_f64().unwrap() - 9.8).abs() < 1e-3, "its top, 0.2 above the spline: {hit}");
    registry.execute(&mut session, "play.start", &Value::Null).unwrap();
    assert_eq!(down(&mut session)["name"], "Rail", "and so does play's world");
    registry.execute(&mut session, "play.stop", &Value::Null).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[cfg(feature = "physics")]
#[test]
fn snapping_drops_points_onto_the_ground_below_in_one_step() {
    let (registry, mut session, path) = path_session();
    let ground = json!({"shape": "box", "size": [1, 1, 1], "friction": 0.5, "restitution": 0, "trigger": false});
    // The ground's top is at y -1, under x 0 to 15 only.
    let place = json!({"position": [7.5, -1.5, 5], "rotation": [0, 0, 0], "scale": [15, 1, 20]});
    create(&registry, &mut session, json!({"name": "Ground", "components": {"collider": ground, "transform": place}}));
    // The spline's own collider, round its first point, is passed through.
    registry.execute(&mut session, "scene.component.add", &json!({"id": path, "component": "collider"})).unwrap();
    registry.execute(&mut session, "spline.point.move", &json!({"id": path, "index": 1, "position": [5, 3, 0]})).unwrap();
    registry.execute(&mut session, "spline.point.add", &json!({"id": path, "position": [20, 4, 5], "world": true})).unwrap();
    let before = session.scene().to_doc();

    let snapped = registry.execute(&mut session, "spline.snap", &json!({"id": path, "offset": 0.5})).unwrap();
    assert_eq!(snapped["moved"], json!([0, 1]), "{snapped}");
    assert_eq!(snapped["missed"], json!([2]), "nothing below the last point: {snapped}");
    let after = points(&registry, &mut session, &path);
    let height = |p: &Value| world(&session, &path).transform_point3(vector(&p["position"])).y;
    assert!((height(&after[0]) + 0.5).abs() < 1e-3 && (height(&after[1]) + 0.5).abs() < 1e-3, "on the ground, raised by the offset: {after:?}");
    assert!((height(&after[2]) - 4.0).abs() < 1e-3, "the point with nothing below stays");
    registry.execute(&mut session, "edit.undo", &Value::Null).unwrap();
    assert_eq!(session.scene().to_doc(), before, "one undo step for every point");
    let nothing = registry.execute(&mut session, "spline.snap", &json!({"id": path, "indices": [2]}));
    assert!(nothing.is_err(), "nothing to drop onto is said");
    assert_eq!(session.scene().to_doc(), before);
}

#[cfg(all(feature = "physics", feature = "terrain"))]
#[test]
fn snapping_passes_through_a_terrains_hole() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = temp_dir("snap-hole");
    registry.execute(&mut session, "scene.saveAs", &json!({"path": dir.join("level.bscene")})).unwrap();
    let made = registry.execute(&mut session, "terrain.create", &json!({"resolution": 65, "size": [64, 64], "height": 16})).unwrap();
    let terrain = made["id"].as_str().unwrap().to_owned();
    registry.execute(&mut session, "terrain.sculpt", &json!({"id": terrain, "tool": "cutHole", "points": [[0, 0]], "radius": 4, "strength": 1})).unwrap();
    let sampled = registry.execute(&mut session, "terrain.sample", &json!({"id": terrain, "points": [[20, 0]]})).unwrap();
    let ground = sampled["samples"][0]["y"].as_f64().unwrap();
    let spline =
        json!({"points": [{"position": [0, 10, 0], "in": [-1, 0, 0], "out": [1, 0, 0]}, {"position": [20, 10, 0], "in": [-1, 0, 0], "out": [1, 0, 0]}]});
    let path = create(&registry, &mut session, json!({"name": "Path", "components": {"spline": spline}}));

    let snapped = registry.execute(&mut session, "spline.snap", &json!({"id": path})).unwrap();
    assert_eq!(snapped["missed"], json!([0]), "the point over the hole finds no ground: {snapped}");
    assert_eq!(snapped["moved"], json!([1]), "{snapped}");
    let after = points(&registry, &mut session, &path);
    assert!((vector(&after[0]["position"]).y - 10.0).abs() < 1e-6, "it stays where it was");
    assert!((vector(&after[1]["position"]).y - ground).abs() < 0.01, "the other lands on the ground: {:?} against {ground}", after[1]);
    std::fs::remove_dir_all(&dir).ok();
}

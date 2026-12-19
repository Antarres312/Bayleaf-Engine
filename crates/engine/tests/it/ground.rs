//! The second example plugin, `plugins/ground`, through commands only, isolated and built in: the
//! API pieces a terrain needs (docs/plugins.md): objects a command makes and takes away (one undo
//! step), a mesh the views draw and a collider physics uses made from a component and a binary
//! height map the plugin reads and writes, and a tool told where the pointer meets the surface.

use std::path::{Path, PathBuf};

use bayleaf_engine::{CommandRegistry, Session};
use serde_json::{Value, json};

use super::{built_plugin, object, one_at_a_time, run};

const PATCH: &str = "example.ground.patch";
const MARKER: &str = "example.ground.marker";

fn ground_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("plugins").join("ground")
}

/// A number kept to four places, so the two modes compare without the last bits of a float.
fn round(v: &Value) -> Value {
    match v {
        Value::Number(n) if n.is_f64() => n.as_f64().map_or(Value::Null, |f| json!((f * 1e4).round() / 1e4)),
        Value::Array(a) => Value::Array(a.iter().map(round).collect()),
        Value::Object(m) => Value::Object(m.iter().map(|(k, v)| (k.clone(), round(v))).collect()),
        other => other.clone(),
    }
}

/// The plugins' geometry with names in place of ids.
fn geometry(registry: &CommandRegistry, session: &mut Session) -> Vec<Value> {
    let listed = run(registry, session, "plugin.geometry", json!({}));
    let mut all: Vec<Value> = listed["objects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| {
            let mut o = round(o);
            o.as_object_mut().unwrap().remove("object");
            o
        })
        .collect();
    all.sort_by_key(|o| o["name"].as_str().unwrap_or_default().to_owned());
    all
}

/// One Raise Ground event straight down onto `x`, `z`, with what the tool was told of the surface.
fn raise(registry: &CommandRegistry, session: &mut Session, command: &str, x: f64, z: f64, amount: f64) -> Value {
    let mut params = json!({
        "plugin": "example.ground", "tool": "raise",
        "ray": {"origin": [x, 10.0, z], "direction": [0.0, -1.0, 0.0]},
        "options": {"radius": 3.0, "amount": amount},
    });
    if command == "plugin.tool.apply" {
        params["phase"] = json!("press");
    }
    let mut done = run(registry, session, command, params);
    let object = done["surface"]["object"].as_str().and_then(|h| bayleaf_core::StableId::parse_hex(h).ok());
    done["surface"]["object"] = json!(object.and_then(|id| session.scene().name(id).map(str::to_owned)));
    round(&done)
}

fn children(session: &Session, name: &str) -> usize {
    session.scene().children(Some(object(session, name))).len()
}

/// Where a ray straight down onto `x`, `z` meets a collider, by name and height.
#[cfg(feature = "physics")]
fn cast(registry: &CommandRegistry, session: &mut Session, x: f64, z: f64) -> (Value, f64) {
    let hit = run(registry, session, "physics.raycast", json!({"origin": [x, 10.0, z], "direction": [0.0, -1.0, 0.0]}));
    assert_eq!(hit["hit"], true, "{hit}");
    (hit["name"].clone(), hit["point"][1].as_f64().unwrap())
}

/// Markers planted as the patch's children, one undo step; what the tool meets over one.
fn plant(registry: &CommandRegistry, session: &mut Session, mode: &str) -> Value {
    let hill = object(session, "Hill");
    let planted = run(registry, session, "example.ground.plant", json!({"id": hill.to_hex(), "count": 3}));
    assert_eq!(planted["made"].as_array().map(Vec::len), Some(3));
    assert_eq!(children(session, "Hill"), 3);
    let marker = object(session, "Marker 2");
    assert!(session.scene().has_component(marker, MARKER));
    run(registry, session, "edit.undo", Value::Null);
    assert_eq!(children(session, "Hill"), 0, "{mode}: undo takes back all a command made");
    run(registry, session, "edit.redo", Value::Null);
    assert_eq!(children(session, "Hill"), 3);
    let on_marker = raise(registry, session, "plugin.tool.hover", 0.0, 0.0, 0.5);
    assert_eq!(on_marker["surface"]["object"], "Marker 2", "{mode}: a marker's mesh is met first: {on_marker}");
    on_marker
}

/// Colliders from the plugin's data, which physics uses: the raised ground, near where it is
/// drawn (`met` high), and a marker's triangles.
#[cfg(feature = "physics")]
fn collide(registry: &CommandRegistry, session: &mut Session, mode: &str, met: f64) -> Value {
    run(registry, session, "project.modules.set", json!({"modules": ["render3d", "physics"]}));
    let (name, y) = cast(registry, session, 0.5, 0.5);
    assert!(name == "Hill" && (y - met).abs() < 0.25, "{mode}: physics meets the raised ground ({name} at {y}, {met} drawn)");
    let (on, _) = cast(registry, session, 0.0, 0.0);
    assert_eq!(on, "Marker 2", "{mode}: and a marker's triangles");
    run(registry, session, "project.modules.set", json!({"modules": []}));
    round(&json!([name, y, on]))
}

fn phase(registry: &CommandRegistry, session: &mut Session, project: &Path, scene: &Path, mode: &str) -> Value {
    run(registry, session, "project.plugin.set", json!({"id": "example.ground", "mode": mode, "trust": true}));
    run(registry, session, "scene.open", json!({"path": scene}));
    std::fs::remove_dir_all(project.join("ground")).ok();
    let mut out = serde_json::Map::new();

    // A command makes an object, one undo step.
    let made = run(registry, session, "example.ground.make", json!({"name": "Hill", "size": 8, "height": 2, "samples": 17}));
    let hill = object(session, "Hill");
    assert_eq!(made["id"], json!(hill.to_hex()), "{mode}: the command knew the id the object was given");
    assert!(session.scene().has_component(hill, PATCH));
    run(registry, session, "edit.undo", Value::Null);
    assert!(!session.scene().contains(hill), "{mode}: undo takes the made object away");
    run(registry, session, "edit.redo", Value::Null);
    assert!(session.scene().contains(hill), "{mode}: redo makes it again, with its id");

    // Its geometry: a flat grid mesh and a height field.
    let flat = geometry(registry, session);
    assert_eq!(flat.len(), 1, "{mode}: {flat:?}");
    assert!(flat[0]["mesh"]["triangles"].as_u64().unwrap() > 0 && flat[0]["collider"]["kind"] == "heights", "{mode}: {flat:?}");
    assert!(flat[0]["mesh"]["max"][1].as_f64().unwrap() < 1e-6, "{mode}: flat at first");

    // The tool is told where the pointer meets the patch's mesh (as the views draw it), and the way
    // it faces; a press raises the ground and writes the height map, a binary project file.
    let hover = raise(registry, session, "plugin.tool.hover", 0.5, 0.5, 0.5);
    assert_eq!(hover["surface"]["object"], "Hill", "{mode}: {hover}");
    assert!(hover["surface"]["normal"][1].as_f64().unwrap() > 0.99, "{mode}: flat ground faces up: {hover}");
    assert!(hover["draw"].as_array().is_some_and(|d| !d.is_empty()), "{mode}: the brush is drawn where the pointer meets the ground");
    let refused = registry.execute(
        session,
        "plugin.tool.apply",
        &json!({"plugin": "example.ground", "tool": "raise", "phase": "press", "ray": {"origin": [0.5, 10, 0.5], "direction": [0, -1, 0]}}),
    );
    assert!(refused.is_err_and(|e| e.to_string().contains("not granted")), "{mode}: writing files only once granted");
    run(registry, session, "project.plugin.set", json!({"id": "example.ground", "grant": {"projectFiles": true, "writeProjectFiles": true}}));
    let raised = raise(registry, session, "plugin.tool.apply", 0.5, 0.5, 0.5);
    assert!(raised["result"]["raised"].as_u64().unwrap() > 0, "{mode}: {raised}");
    let map = session.scene().component(hill, PATCH).unwrap()["map"].as_str().unwrap().to_owned();
    let bytes = std::fs::read(project.join(&map)).unwrap();
    assert_eq!(bytes.len(), 17 * 17 * 2, "{mode}: 16 bits a sample");
    undo_written(registry, session, &project.join(&map), &bytes, mode);
    let lifted = geometry(registry, session);
    assert!(lifted[0]["mesh"]["max"][1].as_f64().unwrap() > 0.1, "{mode}: the mesh was made again from the map: {lifted:?}");
    assert!(lifted[0]["collider"]["highest"].as_f64().unwrap() > 0.05, "{mode}: and the collider: {lifted:?}");
    let sampled = run(registry, session, "example.ground.sample", json!({"id": hill.to_hex(), "at": [0.5, 0.5]}))["height"].as_f64().unwrap();
    let over = raise(registry, session, "plugin.tool.hover", 0.5, 0.5, 0.5);
    let met = over["surface"]["point"][1].as_f64().unwrap();
    assert!(met > 0.1 && (met - sampled).abs() < 0.25, "{mode}: the surface met is the raised ground ({met} by the views, {sampled} by the map)");
    out.insert("raise".to_owned(), json!([hover, raised, over, round(&json!(sampled))]));

    // A map that does not fit the patch is refused, the same way in both modes.
    let bad = registry.execute(session, "example.ground.make", &json!({"name": "Bad", "map": "bad.heights"}));
    let bad = bad.map_err(|e| e.to_string()).unwrap_err();
    assert!(bad.contains("bytes"), "{mode}: {bad}");
    out.insert("bad".to_owned(), json!(bad));

    out.insert("marker".to_owned(), plant(registry, session, mode));
    #[cfg(feature = "physics")]
    out.insert("physics".to_owned(), collide(registry, session, mode, met));

    out.insert("geometry".to_owned(), json!(geometry(registry, session)));
    let cleared = run(registry, session, "example.ground.clear", json!({"id": hill.to_hex()}));
    assert_eq!(cleared["cleared"], 3);
    assert_eq!(children(session, "Hill"), 0);
    assert_eq!(geometry(registry, session).len(), 1, "{mode}: the taken markers' geometry is forgotten");
    run(registry, session, "edit.undo", Value::Null);
    assert_eq!(children(session, "Hill"), 3, "{mode}: undo brings them all back");
    assert!(!session.console().iter().any(|l| l.level == bayleaf_engine::Level::Error), "{mode}: {:?}", session.console());
    Value::Object(out)
}

/// The height map a tool's press wrote goes back with its undo step: a second press is undone
/// to the first one's map and done again, and undoing the first takes the map it made away (and
/// its name off the patch), which redo brings back.
fn undo_written(registry: &CommandRegistry, session: &mut Session, map: &Path, first: &[u8], mode: &str) {
    let read = || std::fs::read(map).ok();
    raise(registry, session, "plugin.tool.apply", 0.5, 0.5, 0.5);
    let second = read().unwrap();
    assert_ne!(second, first, "{mode}: a second press raises it further");
    run(registry, session, "edit.undo", Value::Null);
    assert_eq!(read().as_deref(), Some(first), "{mode}: undo puts the map back as the first press left it");
    run(registry, session, "edit.redo", Value::Null);
    assert_eq!(read(), Some(second), "{mode}: redo writes the second press's map again");
    run(registry, session, "edit.undo", Value::Null);
    run(registry, session, "edit.undo", Value::Null);
    assert_eq!(read(), None, "{mode}: undoing the press that made the map takes it away");
    let history = run(registry, session, "edit.history", Value::Null);
    assert!(history["redo"][0]["bytes"].as_u64().unwrap() >= first.len() as u64, "{mode}: the redo step keeps the map: {history}");
    run(registry, session, "edit.redo", Value::Null);
    assert_eq!(read().as_deref(), Some(first), "{mode}: and redo brings it back");
}

/// The API pieces a terrain needs give the same results isolated and built in.
#[test]
fn the_ground_example_makes_objects_geometry_and_files_the_same_isolated_and_built_in() {
    let _turn = one_at_a_time();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-plugin-ground-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Grounds");
    run(&registry, &mut session, "project.new", json!({"path": project, "start": "empty"}));
    let Some(()) = built_plugin(&project, &ground_folder(), "example.ground") else { return };
    let added = run(&registry, &mut session, "project.plugin.add", json!({"path": ground_folder(), "on": true}));
    assert_eq!(added["running"], true, "{added}");
    std::fs::write(project.join("bad.heights"), [0_u8; 10]).unwrap();
    let scene = project.join("scenes").join("ground.bscene");
    run(&registry, &mut session, "scene.saveAs", json!({"path": scene}));

    let isolated = phase(&registry, &mut session, &project, &scene, "isolated");
    // Without the grant a raised patch has no geometry (said in the console): the empty scene first.
    run(&registry, &mut session, "scene.open", json!({"path": scene}));
    run(&registry, &mut session, "project.plugin.set", json!({"id": "example.ground", "grant": {"projectFiles": false, "writeProjectFiles": false}}));
    bayleaf_engine::plugins::builtin::register(example_ground::bayleaf_plugin()).unwrap();
    let built_in = phase(&registry, &mut session, &project, &scene, "builtin");
    assert_eq!(isolated, built_in, "the same results isolated and built in");
    std::fs::remove_dir_all(&base).ok();
}

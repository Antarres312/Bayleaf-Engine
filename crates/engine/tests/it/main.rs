//! Tests of bayleaf-engine that need a process of their own: a plugin built into the program
//! registers its component types for every scene the process makes after it, which would change
//! what other tests see.

use std::path::{Path, PathBuf};

use bayleaf_engine::scene::registry::is_plugin_key;
use bayleaf_engine::{CommandRegistry, Session};
use serde_json::{Value, json};

const SPIN: &str = "example.spinner.spin";

/// The example plugin's folder in the repository.
fn spinner_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("plugins").join("spinner")
}

/// Builds the example plugin to WebAssembly in the plugins' own build folder (kept between runs) and
/// copies it where a project at `project` loads it. `None` when this computer cannot build it,
/// unless `BAYLEAF_PLUGIN_WASM_REQUIRED=1` asks for a failure instead.
fn built_wasm(project: &Path) -> Option<()> {
    let folder = spinner_folder();
    let target = folder.join("..").join("target");
    let out = bayleaf_engine::plugins::wasm_path(project, "example.spinner");
    match bayleaf_engine::plugins::build::build_wasm(&folder, &target, &out) {
        Ok(()) => Some(()),
        Err(why) if std::env::var("BAYLEAF_PLUGIN_WASM_REQUIRED").is_ok_and(|v| v == "1") => panic!("the example plugin did not build: {why}"),
        Err(why) => {
            eprintln!("skipped: the example plugin does not build to WebAssembly here: {why}");
            None
        }
    }
}

fn run(registry: &CommandRegistry, session: &mut Session, id: &str, params: Value) -> Value {
    registry.execute(session, id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn object(session: &Session, name: &str) -> bayleaf_core::StableId {
    session.scene().world_matrices().into_iter().map(|(id, _)| id).find(|id| session.scene().name(*id) == Some(name)).unwrap()
}

/// What a phase leaves of the two spinners: their transforms and Spins, and the count command's answer.
fn state(registry: &CommandRegistry, session: &mut Session) -> Value {
    let mut out = serde_json::Map::new();
    for name in ["Fast", "Slow"] {
        let id = object(session, name);
        out.insert(name.to_owned(), json!([session.scene().component(id, "transform").unwrap(), session.scene().component(id, SPIN).unwrap()]));
    }
    out.insert("count".to_owned(), run(registry, session, "example.spinner.count", json!({})));
    Value::Object(out)
}

/// One run of the example plugin as `mode` runs it: the saved scene opened, its commands, then a
/// second of play.
fn phase(registry: &CommandRegistry, session: &mut Session, scene: &Path, mode: &str) -> (Value, Value) {
    run(registry, session, "project.plugin.set", json!({"id": "example.spinner", "mode": mode, "trust": true}));
    let listed = run(registry, session, "project.plugins", json!({}));
    assert_eq!(listed["plugins"][0]["running"], true, "{mode}: {listed}");
    run(registry, session, "scene.open", json!({"path": scene}));
    let slow = object(session, "Slow").to_hex();
    // A command changes the scene through its edits: one undo step.
    let set = run(registry, session, "example.spinner.setSpeed", json!({"ids": [slow], "speed": 30}));
    assert_eq!(set["changed"], 1);
    run(registry, session, "edit.undo", Value::Null);
    assert_eq!(session.scene().component(object(session, "Slow"), SPIN).unwrap()["speed"], -45.0, "{mode}: undo takes the command back");
    run(registry, session, "edit.redo", Value::Null);
    // A command reading a project file it was granted.
    run(registry, session, "example.spinner.loadSpeeds", json!({"path": "speeds.json"}));
    let parts = editor_parts(registry, session, mode);
    let mut commands = state(registry, session);
    commands["parts"] = parts;
    run(registry, session, "play.start", Value::Null);
    run(registry, session, "play.step", json!({"seconds": 0.05, "steps": 20}));
    let played = state(registry, session);
    run(registry, session, "play.stop", Value::Null);
    assert!(!session.console().iter().any(|l| l.level == bayleaf_engine::Level::Error), "{mode}: {:?}", session.console());
    (commands, played)
}

/// The rows of a part, sections' rows among them, in order.
fn flat_rows(rows: &Value) -> Vec<Value> {
    rows.as_array().into_iter().flatten().flat_map(|row| std::iter::once(row.clone()).chain(flat_rows(&row["rows"]))).collect()
}

/// The example's editor parts, through commands only, as an agent reaches them: its card, its
/// panel and a button of it, and its tool's events. What they gave, to compare between the modes.
fn editor_parts(registry: &CommandRegistry, session: &mut Session, mode: &str) -> Value {
    let parts = run(registry, session, "plugin.parts", json!({"plugin": "example.spinner"}));
    assert_eq!([&parts["cards"], &parts["panels"], &parts["tools"]].map(|p| p.as_array().map_or(0, Vec::len)), [1, 1, 1], "{mode}: {parts}");
    assert_eq!(parts["tools"][0]["command"], "example.spinner.give");

    // The card of Slow's Spin: its fields' values, and what its refresh command answers.
    let slow = object(session, "Slow").to_hex();
    let card = run(registry, session, "plugin.card.show", json!({"id": slow, "component": SPIN}));
    let rows = flat_rows(&card["rows"]);
    let field = rows.iter().find(|r| r["field"] == "axis").unwrap();
    assert_eq!(field["value"], "x", "{mode}: a field row shows the component's value: {card}");
    assert!(rows.iter().any(|r| r["row"] == "value" && r["value"].is_number()), "{mode}: the refresh answered: {card}");
    let reverse = rows.iter().find(|r| r["row"] == "button").unwrap();
    assert_eq!(reverse["params"]["id"], slow, "a card's button runs for its object");

    // The panel, with its own field: its list names the scene's objects, and its button runs with
    // the field's value.
    let panel = run(registry, session, "plugin.panel.show", json!({"plugin": "example.spinner", "panel": "spinners", "fields": {"speed": 60}}));
    let rows = flat_rows(&panel["rows"]);
    let list = rows.iter().find(|r| r["row"] == "list").unwrap();
    let mut names: Vec<&str> = list["items"].as_array().unwrap().iter().filter_map(|i| i["name"].as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["Fast", "Slow"], "{mode}: {panel}");
    let button = rows.iter().find(|r| r["row"] == "button").unwrap();
    assert_eq!(button["params"]["speed"], 60.0, "the panel's fields go with its buttons");
    assert!(registry.execute(session, "plugin.panel.show", &json!({"plugin": "example.spinner", "panel": "spinners", "fields": {"speed": "fast"}})).is_err());
    run(registry, session, button["command"].as_str().unwrap(), button["params"].clone());
    assert_eq!(session.scene().component(object(session, "Fast"), SPIN).unwrap()["speed"], 60.0, "{mode}: the panel's button ran");

    // The tool: a press with only a ray; the engine finds what it meets.
    let target = object(session, "Target");
    let ray = json!({"origin": [5, 0, 10], "direction": [0, 0, -1]});
    let tool = |phase: &str| json!({"plugin": "example.spinner", "tool": "give", "phase": phase, "ray": ray, "options": {"speed": 120, "axis": "z"}});
    let hover = run(registry, session, "plugin.tool.hover", json!({"plugin": "example.spinner", "tool": "give", "ray": ray}));
    assert!(hover["draw"].as_array().is_some_and(|d| !d.is_empty()), "{mode}: hovering draws where the tool would act: {hover}");
    assert!(session.scene().component(target, SPIN).is_err(), "hovering changes nothing");
    // Missing every object, it gives nothing.
    let missed = run(
        registry,
        session,
        "plugin.tool.apply",
        json!({"plugin": "example.spinner", "tool": "give", "phase": "press", "ray": {"origin": [50, 0, 10], "direction": [0, 0, -1]}}),
    );
    assert!(missed["hit"].is_null(), "{missed}");
    let pressed = run(registry, session, "plugin.tool.apply", tool("press"));
    assert_eq!(pressed["hit"]["object"], target.to_hex(), "{mode}: {pressed}");
    assert!((pressed["hit"]["point"][2].as_f64().unwrap() - 0.5).abs() < 1e-3, "it meets the cube's near side: {pressed}");
    assert_eq!(session.scene().component(target, SPIN).unwrap()["axis"], "z", "{mode}: the tool gave the object a Spin");
    run(registry, session, "plugin.tool.apply", tool("drag"));
    run(registry, session, "plugin.tool.apply", tool("release"));
    // Each event is a step of its own here (the editor merges a gesture's): back past the press.
    for _ in 0..3 {
        run(registry, session, "edit.undo", Value::Null);
    }
    assert!(session.scene().component(target, SPIN).is_err(), "{mode}: undo takes back what the tool gave");
    for _ in 0..3 {
        run(registry, session, "edit.redo", Value::Null);
    }
    assert!(session.scene().component(target, SPIN).is_ok());
    assert!(
        registry
            .execute(
                session,
                "plugin.tool.apply",
                &json!({"plugin": "example.spinner", "tool": "give", "phase": "press", "ray": {"origin": [0, 0, 0], "direction": [0, 0, 0]}})
            )
            .is_err()
    );
    json!({"card": card, "panel": panel, "pressed": pressed["result"], "draw": pressed["draw"]})
}

/// Design decision 5 (docs/plugins.md): a plugin gives the same results isolated and built in.
#[test]
fn the_example_plugin_gives_the_same_results_isolated_and_built_in() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-plugin-modes-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Spinners");
    run(&registry, &mut session, "project.new", json!({"path": project, "start": "empty"}));
    let Some(()) = built_wasm(&project) else { return };

    // Added, on and isolated, without the project's files.
    let added = run(&registry, &mut session, "project.plugin.add", json!({"path": spinner_folder(), "on": true}));
    assert_eq!(added["running"], true, "{added}");
    let fast = run(&registry, &mut session, "scene.object.create", json!({"name": "Fast", "components": {SPIN: {"speed": 90}}}))["id"].clone();
    run(&registry, &mut session, "scene.object.create", json!({"name": "Slow", "components": {SPIN: {"speed": -45, "axis": "x"}}}));
    // A cube the tool is pointed at.
    let cube = json!({"position": [5, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]});
    run(
        &registry,
        &mut session,
        "scene.object.create",
        json!({"name": "Target", "components": {"transform": cube, "mesh": {"model": "shapes/Cube.glb", "color": [1, 1, 1, 1], "metallic": 0, "roughness": 0.5}}}),
    );
    assert!(
        registry.execute(&mut session, "scene.object.create", &json!({"name": "Bad", "components": {SPIN: {"speed": "fast"}}})).is_err(),
        "values are checked against the component's fields"
    );
    std::fs::write(project.join("speeds.json"), json!({fast.as_str().unwrap(): 120}).to_string()).unwrap();
    let refused = registry.execute(&mut session, "example.spinner.loadSpeeds", &json!({"path": "speeds.json"}));
    assert!(refused.is_err_and(|e| e.to_string().contains("not granted")), "files only once granted");
    run(&registry, &mut session, "project.plugin.set", json!({"id": "example.spinner", "grant": {"projectFiles": true}}));
    let scene = project.join("scenes").join("spinners.bscene");
    run(&registry, &mut session, "scene.saveAs", json!({"path": scene}));

    let isolated = phase(&registry, &mut session, &scene, "isolated");
    let turned = isolated.1["Fast"][1]["turned"].as_f64().unwrap();
    assert!(turned > 50.0, "the system ran each step: {}", isolated.1);
    // Built again, an isolated plugin is loaded again while the editor runs (looked at once a second).
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let wasm = bayleaf_engine::plugins::wasm_path(&project, "example.spinner");
    std::fs::write(&wasm, std::fs::read(&wasm).unwrap()).unwrap();
    bayleaf_engine::plugins::reload_changed(&mut session);
    assert!(session.console().iter().any(|l| l.text.contains("Reloaded the plugin Spinner")), "{:?}", session.console());

    // Built in: the plugin's code in this program, its Spin a type of its own in every scene.
    bayleaf_engine::plugins::builtin::register(example_spinner::bayleaf_plugin()).unwrap();
    let built_in = phase(&registry, &mut session, &scene, "builtin");
    assert!(session.scene().registry().find(SPIN).is_some(), "built in, the component is stored as its type");
    assert_eq!(isolated, built_in, "the same results isolated and built in");

    // Turned off, the plugin's commands are refused and its components kept and reported.
    run(&registry, &mut session, "project.plugin.set", json!({"id": "example.spinner", "on": false}));
    run(&registry, &mut session, "scene.open", json!({"path": scene}));
    assert!(registry.execute(&mut session, "example.spinner.count", &json!({})).is_err_and(|e| e.to_string().contains("turned off")));
    assert!(registry.list(&session).iter().all(|c| !c.id.starts_with("example.spinner.")), "an off plugin's commands are not listed");
    assert!(session.scene().component(object(&session, "Fast"), SPIN).is_ok(), "kept as written");
    let problems = run(&registry, &mut session, "project.plugins", json!({}))["problems"].clone();
    assert!(problems.as_array().is_some_and(|p| p.iter().any(|line| line.as_str().is_some_and(|l| l.contains("example.spinner")))), "{problems}");
    assert!(is_plugin_key(SPIN));
    std::fs::remove_dir_all(&base).ok();
}

//! Tests of bayleaf-engine that need a process of their own: a plugin built into the program
//! registers its component types for every scene the process makes after it, which would change
//! what other tests see.

mod editor_build;
mod fields;
mod ground;
#[cfg(feature = "physics")]
mod joined;
mod kept;
mod shipped;
#[cfg(feature = "navigation")]
mod walked;
mod web_export;

use std::path::{Path, PathBuf};

use bayleaf_engine::scene::registry::is_plugin_key;
use bayleaf_engine::{CommandRegistry, Session};
use serde_json::{Value, json};

const SPIN: &str = "example.spinner.spin";

/// The plugins' node kinds the open project runs are kept for the whole process (their compile
/// steps), so the tests that load a project's plugins take turns.
fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The example plugin's folder in the repository.
fn spinner_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("plugins").join("spinner")
}

/// Builds the example plugin to WebAssembly in the plugins' own build folder (kept between runs) and
/// copies it where a project at `project` loads it. `None` when this computer cannot build it,
/// unless `BAYLEAF_PLUGIN_WASM_REQUIRED=1` asks for a failure instead.
fn built_wasm(project: &Path) -> Option<()> {
    built_plugin(project, &spinner_folder(), "example.spinner")
}

/// Builds the example plugin `id` in `folder` to WebAssembly, as [`built_wasm`] does.
fn built_plugin(project: &Path, folder: &Path, id: &str) -> Option<()> {
    let target = folder.join("..").join("target");
    let out = bayleaf_engine::plugins::wasm_path(project, id);
    match bayleaf_engine::plugins::build::build_wasm(folder, &target, &out) {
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

/// The graph in use, as graph.get gives it, with what it stops from compiling.
fn graph(registry: &CommandRegistry, session: &mut Session) -> Value {
    run(registry, session, "graph.get", Value::Null)
}

/// Adds a node of `kind` with `values` to the graph in use; its id.
fn add(registry: &CommandRegistry, session: &mut Session, kind: &str, values: Value) -> Value {
    run(registry, session, "graph.node.add", json!({"kind": kind, "position": [0, 0], "values": values}))["node"].clone()
}

fn link(registry: &CommandRegistry, session: &mut Session, from: (&Value, &str), to: (&Value, &str)) {
    run(registry, session, "graph.link.add", json!({"from": {"node": from.0, "pin": from.1}, "to": {"node": to.0, "pin": to.1}}));
}

/// The node of `kind` the graph in use has.
fn node_of(registry: &CommandRegistry, session: &mut Session, kind: &str) -> Value {
    graph(registry, session)["graph"]["nodes"].as_array().unwrap().iter().find(|n| n["kind"] == kind).unwrap()["id"].clone()
}

/// What the graph in use compiles to, as text to compare: the domain's own compiler's output.
fn compiled(registry: &CommandRegistry, session: &mut Session) -> String {
    let got = graph(registry, session);
    assert_eq!(got["problems"], json!([]), "{}", got["graph"]);
    let domain = got["domain"].as_str().unwrap();
    let catalog = bayleaf_engine::catalog_for_domain(domain).unwrap();
    let graph = bayleaf_engine::graph::Graph::from_json(&got["graph"].to_string(), catalog).unwrap();
    match domain {
        "material" => format!("{:?}", bayleaf_engine::render::material::compile(&graph).unwrap()),
        "script" => format!("{:?}", bayleaf_engine::script::visual::compile(&graph).unwrap()),
        "animation" => format!("{:?}", bayleaf_engine::anim::states::compile(&graph).unwrap()),
        _ => format!("{:?}", bayleaf_engine::behaviour_tree::compile(&graph).unwrap()),
    }
}

/// The material `reaches` saved, as version 1 of Spin Pulse kept it (Low and High as percentages
/// named floor and peak): the plugin's upgrade brings the node up to date when the file opens.
fn upgraded_pulse(registry: &CommandRegistry, session: &mut Session, project: &Path, mode: &str) {
    let saved = std::fs::read_to_string(project.join("pulse.bmaterial")).unwrap();
    let mut old: Value = serde_json::from_str(&saved).unwrap();
    let node = old["nodes"].as_array_mut().unwrap().iter_mut().find(|n| n["kind"] == "example.spinner.pulse").unwrap();
    assert_eq!(node["version"], 2, "a new node is of its kind's version: {node}");
    node.as_object_mut().unwrap().remove("version");
    node["values"] = json!({"floor": 25.0, "peak": 80.0, "rate": 2.0});
    std::fs::write(project.join("old-pulse.bmaterial"), old.to_string()).unwrap();
    let opened = run(registry, session, "graph.open", json!({"path": project.join("old-pulse.bmaterial")}));
    let node = opened["graph"]["nodes"].as_array().unwrap().iter().find(|n| n["kind"] == "example.spinner.pulse").unwrap().clone();
    assert_eq!(node["version"], 2, "{mode}: upgraded on opening: {node}");
    assert_eq!((node["values"]["low"].as_f64(), node["values"]["high"].as_f64()), (Some(0.25), Some(0.8)), "{mode}: {node}");
    assert!(node["values"].get("floor").is_none() && node["values"].get("peak").is_none(), "{mode}: {node}");
    let upgraded = compiled(registry, session);
    assert!(upgraded.contains("0.25") && upgraded.contains("0.8"), "{mode}: the upgraded node compiles with its settings: {upgraded}");
    run(registry, session, "graph.close", json!({}));
}

/// A server on this machine that answers one request with `body` as JSON, and tells the request's
/// first line.
fn serve_once(body: String) -> (u16, std::thread::JoinHandle<String>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut read = Vec::new();
        let mut buffer = [0u8; 1024];
        while !read.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut buffer).unwrap();
            if n == 0 {
                break;
            }
            read.extend_from_slice(&buffer[..n]);
        }
        let answer = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        stream.write_all(answer.as_bytes()).unwrap();
        String::from_utf8_lossy(&read).lines().next().unwrap_or_default().to_owned()
    });
    (port, handle)
}

/// The plugin's command that fetches speeds from the network, through commands alone: refused
/// until the person grants the network, then for any host the project does not list, then (where
/// this program can make requests) fetched from a server on this machine the project lists.
fn fetches(registry: &CommandRegistry, session: &mut Session, mode: &str) -> Value {
    let url = |port: u16| format!("http://127.0.0.1:{port}/speeds.json?key=kept-out-of-logs");
    let fetch = |session: &mut Session, url: &str| registry.execute(session, "example.spinner.fetchSpeeds", &json!({"url": url}));
    let refused = fetch(session, &url(9));
    assert!(refused.is_err_and(|e| e.to_string().contains("not granted the network")), "{mode}: the network only once granted");
    run(registry, session, "project.plugin.set", json!({"id": "example.spinner", "grant": {"network": true, "hosts": ["api.example.com"]}}));
    let refused = fetch(session, &url(9));
    assert!(refused.is_err_and(|e| e.to_string().contains("not one of the hosts")), "{mode}: only to the hosts listed");
    let bad = registry.execute(session, "project.plugin.set", &json!({"id": "example.spinner", "grant": {"hosts": ["https://api.example.com/"]}}));
    assert!(bad.is_err(), "{mode}: a host is listed by its name");
    let listed = run(registry, session, "project.plugins", Value::Null);
    let available = listed["network"]["available"].as_bool().unwrap();
    let fast = object(session, "Fast").to_hex();
    let mut out = json!({"available": available});
    if available {
        let (port, server) = serve_once(json!({&fast: 45}).to_string());
        run(registry, session, "project.plugin.set", json!({"id": "example.spinner", "grant": {"hosts": [format!("127.0.0.1:{port}")]}}));
        let fetched = run(registry, session, "example.spinner.fetchSpeeds", json!({"url": url(port)}));
        assert_eq!(fetched["changed"], 1, "{mode}: {fetched}");
        assert_eq!(session.scene().component(object(session, "Fast"), SPIN).unwrap()["speed"], 45.0);
        assert!(server.join().unwrap().starts_with("GET /speeds.json"), "{mode}: the request reached the server");
        let logged: Vec<String> = session.console().iter().map(|l| l.text.clone()).filter(|t| t.contains("speeds.json")).collect();
        assert!(logged.iter().any(|t| t.contains("answered 200")), "{mode}: {logged:?}");
        assert!(!logged.iter().any(|t| t.contains("kept-out-of-logs")), "{mode}: what a query carries stays out of the log: {logged:?}");
        run(registry, session, "edit.undo", Value::Null);
        out["fetched"] = fetched;
    } else {
        assert!(fetch(session, &url(9)).is_err());
    }
    run(registry, session, "project.plugin.set", json!({"id": "example.spinner", "grant": {"network": false, "hosts": []}}));
    out
}

/// The plugin's node kinds in every domain, its importer and its file writes, through commands
/// alone as an agent reaches them over MCP; what they give, to compare between the two ways of
/// running.
fn reaches(registry: &CommandRegistry, session: &mut Session, project: &Path, mode: &str) -> Value {
    let mut out = serde_json::Map::new();
    // The kinds are listed as the plugin's, each domain's, and pass the checks every kind does.
    for (domain, kinds) in
        [("material", &["pulse"][..]), ("script", &["degrees", "hush"]), ("animation", &["spinClip", "spunFor"]), ("behaviour", &["dizzy", "near"])]
    {
        let catalog = run(registry, session, "graph.catalog", json!({"domain": domain}));
        for name in kinds {
            let kind = format!("example.spinner.{name}");
            let listed = catalog["nodes"].as_array().unwrap().iter().find(|n| n["kind"] == kind.as_str()).unwrap_or_else(|| panic!("{mode}: {kind}"));
            assert_eq!(listed["plugin"], "example.spinner", "{listed}");
            assert!(listed.get("off").is_none() && listed.get("module").is_none(), "{listed}");
        }
        let registered = bayleaf_engine::catalog_for_domain(domain).unwrap();
        assert_eq!(bayleaf_engine::graph::check_kinds(registered), Vec::<String>::new(), "{mode}: {domain} kinds");
        // Every kind alone, as the every-node tests try the engine's own: never failing inside a compiler.
        for def in registered.nodes.iter().filter(|d| d.kind.starts_with("example.spinner.")) {
            let mut alone = bayleaf_engine::graph::Graph::new(registered);
            alone.add_node(registered, def.kind, [0.0, 400.0]).unwrap();
            for problem in bayleaf_engine::problems(&alone) {
                assert!(!problem.message.contains("internal compiler error"), "{} {}: {}", domain, def.kind, problem.message);
            }
        }
    }

    // A material whose roughness pulses.
    run(registry, session, "graph.new", json!({"domain": "material"}));
    let pulse = add(registry, session, "example.spinner.pulse", json!({"low": 0.25, "rate": 2.0}));
    let output = node_of(registry, session, "output");
    link(registry, session, (&pulse, "value"), (&output, "roughness"));
    let material = compiled(registry, session);
    assert!(material.contains("sin(") && material.contains("0.25"), "{mode}: the plugin's code with its settings: {material}");
    run(registry, session, "graph.save", json!({"path": project.join("pulse.bmaterial")}));
    out.insert("material".to_owned(), json!(material));

    upgraded_pulse(registry, session, project, mode);

    // A script: on start, an action of the plugin, then a log of a value of the plugin.
    run(registry, session, "graph.new", json!({"domain": "script"}));
    let start = node_of(registry, session, "start");
    let hush = add(registry, session, "example.spinner.hush", json!({}));
    let degrees = add(registry, session, "example.spinner.degrees", json!({"turns": 0.5}));
    let log = add(registry, session, "log", json!({"message": "degrees"}));
    link(registry, session, (&start, "then"), (&hush, "run"));
    link(registry, session, (&hush, "then"), (&log, "run"));
    link(registry, session, (&degrees, "degrees"), (&log, "value"));
    out.insert("script".to_owned(), json!(compiled(registry, session)));
    run(registry, session, "graph.save", json!({"path": project.join("spin.bscript")}));

    // Animation states: the plugin's clip in a state, its condition on a transition.
    run(registry, session, "graph.new", json!({"domain": "animation"}));
    let state = node_of(registry, session, "state");
    let starter = node_of(registry, session, "clip");
    run(registry, session, "graph.node.remove", json!({"node": starter}));
    let clip = add(registry, session, "example.spinner.spinClip", json!({"clip": "Twirl", "rate": 1.5}));
    link(registry, session, (&clip, "motion"), (&state, "motion"));
    add(registry, session, "state", json!({"name": "Dizzy"}));
    let transition = add(registry, session, "transition", json!({"from": "Idle", "to": "Dizzy"}));
    let spun = add(registry, session, "example.spinner.spunFor", json!({"seconds": 3}));
    link(registry, session, (&spun, "result"), (&transition, "when"));
    let machine = compiled(registry, session);
    assert!(machine.contains("Twirl") && machine.contains("Seconds"), "{mode}: {machine}");
    out.insert("animation".to_owned(), json!(machine));

    // A behaviour tree: a task of the plugin under a condition the plugin's data decides.
    run(registry, session, "graph.new", json!({"domain": "behaviour"}));
    let (root, selector) = (node_of(registry, session, "root"), node_of(registry, session, "selector"));
    link(registry, session, (&root, "child"), (&selector, "parent"));
    let condition = add(registry, session, "condition", json!({}));
    let dizzy = add(registry, session, "example.spinner.dizzy", json!({"seconds": 4, "extra": 1}));
    let near = add(registry, session, "example.spinner.near", json!({"within": 3}));
    let find = add(registry, session, "findObject", json!({"what": "Player"}));
    link(registry, session, (&selector, "children"), (&condition, "parent"));
    link(registry, session, (&condition, "child"), (&dizzy, "parent"));
    link(registry, session, (&near, "result"), (&condition, "when"));
    link(registry, session, (&find, "object"), (&near, "object"));
    let tree = compiled(registry, session);
    assert!(tree.contains("Wait") && tree.contains("Distance"), "{mode}: {tree}");
    out.insert("behaviour".to_owned(), json!(tree));
    run(registry, session, "graph.save", json!({"path": project.join("dizzy.bbehaviour")}));

    // A .spins file imported through the plugin's importer, which writes what it makes: refused
    // until the person grants writing the project's files, leaving nothing behind.
    let fast = object(session, "Fast").to_hex();
    let incoming = project.join("..").join("incoming.spins");
    std::fs::write(&incoming, format!("# speeds\n{fast} 60\n")).unwrap();
    std::fs::create_dir_all(project.join("data")).unwrap();
    let refused = registry.execute(session, "asset.import", &json!({"files": [incoming], "folder": "data"}));
    assert!(refused.is_err_and(|e| e.to_string().contains("not granted")), "{mode}: writes only once granted");
    assert_eq!(std::fs::read_dir(project.join("data")).unwrap().count(), 0, "{mode}: nothing half-imported stays");
    run(registry, session, "project.plugin.set", json!({"id": "example.spinner", "grant": {"writeProjectFiles": true}}));
    let imported = run(registry, session, "asset.import", json!({"files": [incoming], "folder": "data"}));
    let entry = &imported["imported"][0];
    assert_eq!((entry["kind"].as_str(), entry["importer"].as_str()), (Some("plugin"), Some("example.spinner.spins")), "{imported}");
    assert_eq!(entry["made"], json!(["data/incoming.speeds.json"]), "{imported}");
    let made = |project: &Path| -> Value { serde_json::from_slice(&std::fs::read(project.join("data").join("incoming.speeds.json")).unwrap()).unwrap() };
    assert_eq!(made(project)[&fast], 60.0);
    // Its settings, as other files' are: read, changed, and imported again with them.
    let settings = run(registry, session, "asset.importSettings.get", json!({"path": "data/incoming.spins"}));
    assert_eq!((settings["settings"]["plugin"]["settings"]["scale"].as_f64(), settings["saved"].as_bool()), (Some(1.0), Some(true)), "{settings}");
    let bad =
        registry.execute(session, "asset.importSettings.set", &json!({"path": "data/incoming.spins", "settings": {"plugin": {"settings": {"scale": "big"}}}}));
    assert!(bad.is_err(), "settings are checked against the importer's fields");
    run(registry, session, "asset.importSettings.set", json!({"path": "data/incoming.spins", "settings": {"plugin": {"settings": {"scale": 2}}}}));
    assert_eq!(made(project)[&fast], 120.0, "{mode}: imported again with its new settings");
    // What it made is a project file the plugin's command reads; a command writes one too.
    run(registry, session, "example.spinner.loadSpeeds", json!({"path": "data/incoming.speeds.json"}));
    assert_eq!(session.scene().component(object(session, "Fast"), SPIN).unwrap()["speed"], 120.0);
    let saved = run(registry, session, "example.spinner.saveSpeeds", json!({"path": "data/saved/speeds.json"}));
    // Every Spin of the scene, also the one the editor parts' tool gave earlier in this run.
    let spinners = run(registry, session, "example.spinner.count", Value::Null)["spinners"].clone();
    assert!(spinners.as_u64().is_some_and(|n| n >= 2), "{mode}: {spinners}");
    assert_eq!(saved["saved"], spinners, "{mode}: it saves every spinner");
    out.insert("saved".to_owned(), serde_json::from_slice(&std::fs::read(project.join("data").join("saved").join("speeds.json")).unwrap()).unwrap());
    // Never outside the project, into hidden folders or over the project file.
    for path in ["../outside.json", "/outside.json", "C:/outside.json", ".build/plugins/x.wasm", "data/.hidden.json", "Spinners.bproject"] {
        let refused = registry.execute(session, "example.spinner.saveSpeeds", &json!({"path": path}));
        assert!(refused.is_err(), "{mode}: {path}");
    }
    assert!(!project.join("..").join("outside.json").exists());
    out.insert("imported".to_owned(), imported);
    out.insert("fetched".to_owned(), fetches(registry, session, mode));
    // The next phase starts as this one did.
    run(registry, session, "project.plugin.set", json!({"id": "example.spinner", "grant": {"writeProjectFiles": false}}));
    std::fs::remove_dir_all(project.join("data")).unwrap();
    std::fs::remove_file(&incoming).unwrap();
    Value::Object(out)
}

/// One run of the example plugin as `mode` runs it: the saved scene opened, its commands, then a
/// second of play, then its graph nodes, importer and file writes.
fn phase(registry: &CommandRegistry, session: &mut Session, scene: &Path, mode: &str) -> (Value, Value, Value) {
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
    let project = scene.parent().and_then(Path::parent).unwrap();
    let reached = reaches(registry, session, project, mode);
    (commands, played, reached)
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
    let _turn = one_at_a_time();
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

    // The network and its hosts are granted in the project's file, read back as they were set.
    run(
        &registry,
        &mut session,
        "project.plugin.set",
        json!({"id": "example.spinner", "grant": {"network": true, "hosts": ["API.example.com", "*.tiles.example.org"]}}),
    );
    let file = std::fs::read_dir(&project).unwrap().map(|e| e.unwrap().path()).find(|p| p.extension().is_some_and(|e| e == "bproject")).unwrap();
    let written: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert_eq!(written["plugins"][0]["granted"]["hosts"], json!(["api.example.com", "*.tiles.example.org"]), "{written}");
    let listed = run(&registry, &mut session, "project.plugins", Value::Null);
    assert_eq!(listed["plugins"][0]["granted"]["network"], true, "{listed}");
    run(&registry, &mut session, "project.plugin.set", json!({"id": "example.spinner", "grant": {"network": false, "hosts": []}}));

    // Turned off, the plugin's commands are refused and its components kept and reported.
    run(&registry, &mut session, "project.plugin.set", json!({"id": "example.spinner", "on": false}));
    run(&registry, &mut session, "scene.open", json!({"path": scene}));
    assert!(registry.execute(&mut session, "example.spinner.count", &json!({})).is_err_and(|e| e.to_string().contains("turned off")));
    assert!(registry.list(&session).iter().all(|c| !c.id.starts_with("example.spinner.")), "an off plugin's commands are not listed");
    assert!(session.scene().component(object(&session, "Fast"), SPIN).is_ok(), "kept as written");
    let problems = run(&registry, &mut session, "project.plugins", json!({}))["problems"].clone();
    assert!(problems.as_array().is_some_and(|p| p.iter().any(|line| line.as_str().is_some_and(|l| l.contains("example.spinner")))), "{problems}");
    // Its graph nodes are kept and reported, listed as off, and not added; its importer says why it
    // does not import.
    run(&registry, &mut session, "graph.open", json!({"path": project.join("dizzy.bbehaviour")}));
    let kept = graph(&registry, &mut session);
    assert!(kept["graph"]["nodes"].as_array().unwrap().iter().any(|n| n["kind"] == "example.spinner.dizzy"), "kept as written");
    assert!(kept["problems"].as_array().unwrap().iter().any(|p| p["message"].as_str().is_some_and(|m| m.contains("turned off"))), "{}", kept["problems"]);
    let catalog = run(&registry, &mut session, "graph.catalog", json!({"domain": "behaviour"}));
    let near = catalog["nodes"].as_array().unwrap().iter().find(|n| n["kind"] == "example.spinner.near").cloned().unwrap();
    assert_eq!(near["off"], "example.spinner");
    let added = registry.execute(&mut session, "graph.node.add", &json!({"kind": "example.spinner.near", "position": [0, 0]}));
    assert!(added.is_err_and(|e| e.to_string().contains("turned off")));
    std::fs::write(base.join("late.spins"), "").unwrap();
    let import = registry.execute(&mut session, "asset.import", &json!({"files": [base.join("late.spins")]}));
    assert!(import.is_err_and(|e| e.to_string().contains("turned off")));
    assert!(is_plugin_key(SPIN));
    std::fs::remove_dir_all(&base).ok();
}

//! The node framework (`docs/plugins.md`): the kinds every graph domain holds, the modules'
//! registered ones included, pass the checks for all kinds and compile; agents list them and set
//! their settings through commands alone; a module that is off keeps its nodes, reported.

use bayleaf_graph::{Graph, check_kinds};
use serde_json::{Value, json};

use crate::{CommandRegistry, Session, catalogs, module_kinds, problems};

#[test]
fn every_kind_of_every_domain_passes_the_checks_and_compiles_alone() {
    let registry = CommandRegistry::with_builtins();
    let _ = registry;
    // The modules' sets registered: each into its own domain, by a module there is.
    for (base, set) in module_kinds() {
        assert_eq!(bayleaf_graph::register(base, *set), Ok(()), "{} registers its kinds", set.owner);
        assert!(crate::modules::module(set.owner).is_some(), "{} is a module", set.owner);
    }
    let mut kinds = 0;
    for catalog in catalogs() {
        assert_eq!(check_kinds(catalog), Vec::<String>::new(), "{} kinds", catalog.domain);
        for def in catalog.nodes.iter() {
            let mut graph = Graph::new(catalog);
            if graph.add_node(catalog, def.kind, [0.0, 400.0]).is_err() {
                // A kind a new graph already has its only one of.
                assert!(def.unique, "{}: {} cannot be added", catalog.domain, def.kind);
                continue;
            }
            // Alone it may lack what it needs, which its compiler says on a node; it never fails
            // inside the compiler.
            for problem in problems(&graph) {
                assert!(!problem.message.contains("internal compiler error"), "{} {}: {}", catalog.domain, def.kind, problem.message);
            }
            kinds += 1;
        }
    }
    let script = crate::catalog_for_domain("script").unwrap();
    for (_, set) in module_kinds() {
        for def in set.kinds {
            assert_eq!(script.owner(def.kind), Some(set.owner), "{} is in the catalog as {}'s", def.kind, set.owner);
        }
    }
    assert!(kinds > 100, "every domain's kinds were tried");
}

fn run(registry: &CommandRegistry, session: &mut Session, id: &str, params: Value) -> Value {
    registry.execute(session, id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e:?}"))
}

/// What an agent does over MCP: list the kinds with their descriptions, add nodes and set their
/// settings, one node or several at once, with undo; all through commands.
#[test]
fn agents_list_registered_kinds_and_set_any_setting_through_commands_alone() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    // Visual scripts list the Splines module's kinds, said to be the module's.
    let script = run(&registry, &mut session, "graph.catalog", json!({"domain": "script"}));
    let kind = |catalog: &Value, kind: &str| catalog["nodes"].as_array().unwrap().iter().find(|n| n["kind"] == kind).cloned().unwrap();
    let at = kind(&script, "splineAt");
    assert_eq!(at["module"], "splines");
    assert!(at["search"].as_array().is_some_and(|w| !w.is_empty()), "with its search words: {at}");
    assert!(at.get("off").is_none(), "outside a project every module is on");
    // Settings described as data: a behaviour tree's Sight says its ranges and units.
    let behaviour = run(&registry, &mut session, "graph.catalog", json!({"domain": "behaviour"}));
    let sight = kind(&behaviour, "sight");
    let range = sight["settings"].as_array().unwrap().iter().find(|s| s["name"] == "range").cloned().unwrap();
    assert!(range["range"].as_array().is_some_and(|r| r.len() == 2) && range["unit"].is_string(), "{range}");
    let sound = kind(&behaviour, "playSound");
    let file = sound["settings"].as_array().unwrap().iter().find(|s| s["name"] == "sound").cloned().unwrap();
    assert!(file["files"].as_array().is_some_and(|f| f.contains(&json!("wav"))), "a file setting names its file kinds: {file}");

    run(&registry, &mut session, "graph.new", json!({"domain": "behaviour"}));
    let a = run(&registry, &mut session, "graph.node.add", json!({"kind": "sight", "position": [0, 0]}))["node"].clone();
    let b = run(&registry, &mut session, "graph.node.add", json!({"kind": "sight", "position": [0, 200]}))["node"].clone();
    let wait = run(&registry, &mut session, "graph.node.add", json!({"kind": "wait", "position": [0, 400]}))["node"].clone();
    let value_of = |session: &mut Session, node: &Value, name: &str| {
        let graph = run(&registry, session, "graph.get", Value::Null);
        graph["graph"]["nodes"].as_array().unwrap().iter().find(|n| n["id"] == *node).map(|n| n["values"][name].clone()).unwrap()
    };
    run(&registry, &mut session, "graph.nodes.set", json!({"nodes": [a, b], "name": "range", "value": 30}));
    assert_eq!((value_of(&mut session, &a, "range"), value_of(&mut session, &b, "range")), (json!(30), json!(30)));
    // One undo step puts both back.
    run(&registry, &mut session, "edit.undo", Value::Null);
    assert_eq!((value_of(&mut session, &a, "range"), value_of(&mut session, &b, "range")), (Value::Null, Value::Null));
    // A node without the setting refuses the whole change, naming it.
    let refused = registry.execute(&mut session, "graph.nodes.set", &json!({"nodes": [a, wait], "name": "range", "value": 5})).unwrap_err();
    assert!(format!("{refused:?}").contains(&format!("node {wait}")), "{refused:?}");
    assert_eq!(value_of(&mut session, &a, "range"), Value::Null, "nothing changed");
    run(&registry, &mut session, "graph.node.set", json!({"node": a, "name": "find", "value": "Tag"}));
    assert_eq!(value_of(&mut session, &a, "find"), json!("Tag"));
}

/// A project that turns the Splines module off keeps a script's spline nodes, reported on the
/// node, and adds no more; turned back on, they are as they were.
#[test]
fn nodes_of_a_module_that_is_off_are_kept_and_reported() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = std::env::temp_dir().join(format!("bayleaf-node-kinds-off-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    run(&registry, &mut session, "project.new", json!({"path": dir, "start": "empty"}));
    run(&registry, &mut session, "project.modules.set", json!({"modules": ["splines"]}));
    run(&registry, &mut session, "graph.new", json!({"domain": "script"}));
    let node = run(&registry, &mut session, "graph.node.add", json!({"kind": "splineAt", "position": [0, 0], "values": {"distance": 2}}))["node"].clone();
    let file = dir.join("ride.bscript");
    run(&registry, &mut session, "graph.save", json!({"path": file}));
    run(&registry, &mut session, "graph.close", Value::Null);

    run(&registry, &mut session, "project.modules.set", json!({"modules": []}));
    let script = run(&registry, &mut session, "graph.catalog", json!({"domain": "script"}));
    let at = script["nodes"].as_array().unwrap().iter().find(|n| n["kind"] == "splineAt").cloned().unwrap();
    assert_eq!(at["off"], "splines", "the catalog says the module is off");
    let opened = run(&registry, &mut session, "graph.open", json!({"path": file}));
    let kept = opened["graph"]["nodes"].as_array().unwrap().iter().find(|n| n["id"] == node).cloned();
    assert_eq!(kept.map(|n| n["values"]["distance"].clone()), Some(json!(2)), "the node is kept as it was");
    let reported = opened["problems"].as_array().unwrap().iter().any(|p| p["node"] == node && p["message"].as_str().unwrap().contains("Splines"));
    assert!(reported, "and reported: {}", opened["problems"]);
    let refused = registry.execute(&mut session, "graph.node.add", &json!({"kind": "splineLength", "position": [0, 0]})).unwrap_err();
    assert!(format!("{refused:?}").contains("Splines"), "{refused:?}");

    run(&registry, &mut session, "project.modules.set", json!({"modules": ["splines"]}));
    let back = run(&registry, &mut session, "graph.get", Value::Null);
    assert!(back["problems"].as_array().unwrap().iter().all(|p| p["node"] != node), "on again, nothing to report: {}", back["problems"]);
    std::fs::remove_dir_all(&dir).ok();
}

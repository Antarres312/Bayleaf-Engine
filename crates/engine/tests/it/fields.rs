//! A plugin component's lists of records, pairs of numbers and long lists of numbers
//! (docs/plugins.md, "Fields"), through commands only, isolated and built in: checked against the
//! manifest on the way in and out of the plugin, refused with a reason when they do not fit, and a
//! record or value saved before a field was added read with its default.

use std::path::Path;

use bayleaf_engine::{CommandRegistry, Session};
use serde_json::{Value, json};

use super::{built_wasm, object, one_at_a_time, run, spinner_folder};

const PLAN: &str = "example.spinner.plan";

fn refused(registry: &CommandRegistry, session: &mut Session, id: &str, value: Value) -> String {
    let set = registry.execute(session, "scene.component.set", &json!({"id": id, "component": PLAN, "value": value}));
    set.err().map(|e| e.to_string()).unwrap_or_else(|| panic!("a value that does not fit was taken"))
}

/// The plan's fields through the plugin's commands and the scene's, as `mode` runs it; what they
/// gave, to compare between the two ways of running.
fn phase(registry: &CommandRegistry, session: &mut Session, scene: &Path, mode: &str) -> Value {
    run(registry, session, "project.plugin.set", json!({"id": "example.spinner", "mode": mode, "trust": true}));
    run(registry, session, "scene.open", json!({"path": scene}));
    let id = object(session, "Planned").to_hex();
    let plan = session.scene().component(object(session, "Planned"), PLAN).unwrap();
    assert_eq!(plan["limits"], json!([-100.0, 200.0]), "{mode}: {plan}");

    // The plugin reads the records and the pair, and writes the long list; saved before the trail
    // and the second record's axis were there, it reads them with their defaults.
    let early = run(registry, session, "example.spinner.planned", json!({"id": id, "at": 0.5}));
    let late = run(registry, session, "example.spinner.planned", json!({"id": id, "at": 5}));
    assert_eq!((&early["speed"], &early["axis"], &early["points"]), (&json!(30.0), &json!("x"), &json!(0)), "{mode}: {early}");
    assert_eq!((&late["speed"], &late["axis"]), (&json!(200.0), &json!("y")), "{mode}: kept within its limits, the axis at its default: {late}");
    for _ in 0..3 {
        run(registry, session, "example.spinner.trace", json!({"id": id}));
    }
    let traced = session.scene().component(object(session, "Planned"), PLAN).unwrap()["trail"].clone();
    assert_eq!(traced, json!([[2.0, 0.0, 1.0], [2.0, 0.0, 1.0], [2.0, 0.0, 1.0]]), "{mode}");
    run(registry, session, "edit.undo", Value::Null);
    assert_eq!(session.scene().component(object(session, "Planned"), PLAN).unwrap()["trail"].as_array().map(Vec::len), Some(2), "{mode}: one undo step each");

    // Values that do not fit are refused, saying why, the plan left as it was.
    let before = session.scene().component(object(session, "Planned"), PLAN).unwrap();
    let step = json!({"after": 1, "speed": 10});
    for (value, says) in [
        (json!({"steps": vec![step.clone(); 9]}), "0 to 8 records"),
        (json!({"steps": [{"after": 1, "spin": 3}]}), "no field \"spin\""),
        (json!({"steps": [{"after": "soon"}]}), "record 1"),
        (json!({"steps": [[1, 2]]}), "record 1"),
        (json!({"steps": {"after": 1}}), "list of records"),
        (json!({"limits": [300, 100]}), "first no more than the second"),
        (json!({"limits": [1, 2, 3]}), "two numbers"),
        (json!({"trail": [[1, 2]]}), "3 finite numbers"),
        (json!({"trail": [[1, 2, "x"]]}), "3 finite numbers"),
        (json!({"trail": [1, 2, 3]}), "entry 1"),
        (json!({"trail": "1 2 3"}), "list of numbers"),
        (json!({"trail": vec![json!([0, 0, 0]); 100_001]}), "0 to 100000 entries"),
    ] {
        let why = refused(registry, session, &id, value.clone());
        assert!(why.contains(says), "{mode}: {value:.80}: {why}");
    }
    assert_eq!(session.scene().component(object(session, "Planned"), PLAN).unwrap(), before, "{mode}");
    // Numbers are kept within the field's range, as a number field's are.
    run(registry, session, "scene.component.set", json!({"id": id, "component": PLAN, "value": {"limits": [-5000, 5000]}}));
    let kept = session.scene().component(object(session, "Planned"), PLAN).unwrap();
    assert_eq!((&kept["limits"], &kept["steps"]), (&json!([-1440.0, 1440.0]), &json!([])), "{mode}: a field left out takes its default: {kept}");

    // A long list at its most goes into the plugin and back; one more is refused there too.
    let full = vec![json!([1.0, 2.0, 3.0]); 100_000];
    run(registry, session, "scene.component.set", json!({"id": id, "component": PLAN, "value": {"trail": full}}));
    let over = registry.execute(session, "example.spinner.trace", &json!({"id": id}));
    assert!(over.is_err_and(|e| e.to_string().contains("0 to 100000 entries")), "{mode}: the plugin cannot pass the limit either");
    let planned = run(registry, session, "example.spinner.planned", json!({"id": id, "at": 0}));
    assert_eq!(planned["points"], 100_000, "{mode}: {planned}");
    json!({"early": early, "late": late, "traced": traced, "kept": kept, "planned": planned})
}

#[test]
fn lists_of_records_pairs_and_long_lists_of_numbers_are_checked_the_same_isolated_and_built_in() {
    let _turn = one_at_a_time();
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let base = std::env::temp_dir().join(format!("bayleaf-plugin-fields-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let project = base.join("Plans");
    run(&registry, &mut session, "project.new", json!({"path": project, "start": "empty"}));
    let Some(()) = built_wasm(&project) else { return };
    run(&registry, &mut session, "project.plugin.add", json!({"path": spinner_folder(), "on": true}));
    let created = json!({"name": "Planned", "components": {
        "transform": {"position": [2, 0, 1], "rotation": [0, 0, 0], "scale": [1, 1, 1]},
        PLAN: {"steps": [{"after": 0, "speed": 30, "axis": "x"}, {"after": 2, "speed": 900, "axis": "z"}], "limits": [-100, 200]},
    }});
    run(&registry, &mut session, "scene.object.create", created);
    let scene = project.join("scenes").join("plans.bscene");
    run(&registry, &mut session, "scene.saveAs", json!({"path": scene}));
    // As a scene saved before the trail and the second step's axis were in the plan.
    let mut saved: Value = serde_json::from_str(&std::fs::read_to_string(&scene).unwrap()).unwrap();
    let held = saved["objects"].as_array_mut().unwrap().iter_mut().find_map(|o| o["components"].get_mut(PLAN)).unwrap();
    held.as_object_mut().unwrap().remove("trail");
    held["steps"][1].as_object_mut().unwrap().remove("axis");
    std::fs::write(&scene, saved.to_string()).unwrap();

    let isolated = phase(&registry, &mut session, &scene, "isolated");
    bayleaf_engine::plugins::builtin::register(example_spinner::bayleaf_plugin()).unwrap();
    let built_in = phase(&registry, &mut session, &scene, "builtin");
    assert_eq!(isolated, built_in, "the same results isolated and built in");

    // The manifest's description of each field, as project.plugins lists it.
    let listed = run(&registry, &mut session, "project.plugins", json!({}));
    let spinner = listed["plugins"].as_array().unwrap().iter().find(|p| p["id"] == "example.spinner").unwrap();
    let fields = spinner["components"].as_array().unwrap().iter().find(|c| c["key"] == PLAN).unwrap()["fields"].clone();
    assert_eq!(
        (&fields[0]["type"], &fields[1]["type"], &fields[2]["type"], &fields[2]["width"]),
        (&json!("list"), &json!("pair"), &json!("numbers"), &json!(3))
    );
    std::fs::remove_dir_all(&base).ok();
}

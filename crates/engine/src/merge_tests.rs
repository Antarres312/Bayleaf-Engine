//! Merging and mending scene files through commands only, as an agent does.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::{CommandRegistry, Session};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bayleaf-merge-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(registry: &CommandRegistry, session: &mut Session, id: &str, params: Value) -> Value {
    registry.execute(session, id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn moved(registry: &CommandRegistry, session: &mut Session, id: &str, position: [f64; 3]) {
    let value = json!({"position": position, "rotation": [0, 0, 0], "scale": [1, 1, 1]});
    run(registry, session, "scene.component.set", json!({"id": id, "component": "transform", "value": value}));
}

fn position(registry: &CommandRegistry, session: &mut Session, id: &str) -> Value {
    let found = run(registry, session, "scene.object.inspect", json!({"id": id}));
    found["components"]["transform"]["position"].clone()
}

/// Saves a base scene, then ours and theirs made from it: both move the floor (a conflict), ours
/// renames the crate and theirs adds a tree (no conflict). Returns the paths and the two ids.
fn three_versions(registry: &CommandRegistry, session: &mut Session, dir: &Path) -> ([PathBuf; 3], [String; 2]) {
    let [base, ours, theirs] = ["base", "ours", "theirs"].map(|n| dir.join(format!("{n}.bscene")));
    let floor = run(registry, session, "scene.object.create", json!({"name": "Floor"}))["id"].as_str().unwrap().to_owned();
    let box_ = run(registry, session, "scene.object.create", json!({"name": "Crate"}))["id"].as_str().unwrap().to_owned();
    run(registry, session, "scene.saveAs", json!({"path": base}));
    moved(registry, session, &floor, [5.0, 0.0, 0.0]);
    run(registry, session, "scene.component.set", json!({"id": box_, "component": "name", "value": "Big Crate"}));
    run(registry, session, "scene.saveAs", json!({"path": ours}));
    run(registry, session, "scene.open", json!({"path": base}));
    moved(registry, session, &floor, [-5.0, 0.0, 0.0]);
    run(registry, session, "scene.object.create", json!({"name": "Tree"}));
    run(registry, session, "scene.saveAs", json!({"path": theirs}));
    ([base, ours, theirs], [floor, box_])
}

#[test]
fn a_merge_and_its_mending_run_through_commands_only() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = folder("whole");
    let ([base, ours, theirs], [floor, box_]) = three_versions(&registry, &mut session, &dir);
    let merged = dir.join("merged.bscene");
    let result = run(&registry, &mut session, "merge.files", json!({"base": base, "ours": ours, "theirs": theirs, "output": merged}));
    assert_eq!(result["conflicts"], 1, "only the floor's position: {result}");

    let listed = run(&registry, &mut session, "merge.conflicts", json!({"path": merged}));
    let conflicts = listed["conflicts"].as_array().unwrap();
    assert_eq!(conflicts.len(), 1);
    let conflict = &conflicts[0];
    assert_eq!((conflict["kind"].as_str(), conflict["object"].as_str()), (Some("field"), Some(floor.as_str())));
    assert_eq!(conflict["place"], "Floor > transform > position");
    assert_eq!((conflict["ours"].clone(), conflict["theirs"].clone()), (json!([5.0, 0.0, 0.0]), json!([-5.0, 0.0, 0.0])));
    assert_eq!(listed["markers"], false);

    let refused = registry.execute(&mut session, "scene.open", &json!({"path": merged})).unwrap_err().to_string();
    assert!(refused.contains("conflict"), "a file with conflicts does not open as a scene: {refused}");
    assert!(registry.execute(&mut session, "merge.resolve", &json!({"path": merged, "pick": "theirs", "conflicts": [1]})).is_err(), "no conflict 1");

    let resolved = run(&registry, &mut session, "merge.resolve", json!({"path": merged, "pick": "theirs"}));
    assert_eq!((resolved["resolved"].clone(), resolved["remaining"].clone()), (json!(1), json!(0)));
    let opened = run(&registry, &mut session, "scene.open", json!({"path": merged}));
    assert_eq!(opened["objects"], 3, "the floor, the crate and their tree");
    assert_eq!(position(&registry, &mut session, &floor), json!([-5.0, 0.0, 0.0]), "theirs chosen");
    let found = run(&registry, &mut session, "scene.object.inspect", json!({"id": box_}));
    assert_eq!(found["components"]["name"], "Big Crate", "and what merged stays");
    assert!(registry.execute(&mut session, "merge.resolve", &json!({"path": merged, "pick": "ours"})).is_err(), "nothing left to mend");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn merging_and_mending_stay_inside_the_automation_roots() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = folder("confined");
    let ([base, ours, theirs], _) = three_versions(&registry, &mut session, &dir);
    let inside = dir.join("inside");
    std::fs::create_dir_all(&inside).unwrap();
    let merged = inside.join("merged.bscene");
    session.set_confinement(Some(crate::confine::Confinement::new(std::slice::from_ref(&dir), std::slice::from_ref(&inside)).unwrap()));
    let outside = dir.join("written-outside.bscene");
    let refused = registry.execute(&mut session, "merge.files", &json!({"base": base, "ours": ours, "theirs": theirs, "output": outside}));
    assert!(refused.is_err() && !outside.exists(), "the result may not go outside the write roots");
    assert!(registry.execute(&mut session, "merge.files", &json!({"base": base, "ours": ours, "theirs": theirs})).is_err(), "ours is outside them too");
    run(&registry, &mut session, "merge.files", json!({"base": base, "ours": ours, "theirs": theirs, "output": merged}));
    let elsewhere = dir.join("..").join("bayleaf-no-such-file.bscene");
    assert!(registry.execute(&mut session, "merge.conflicts", &json!({"path": elsewhere})).is_err(), "nothing is read outside the read roots");
    let before = std::fs::read(&ours).unwrap();
    assert!(registry.execute(&mut session, "merge.resolve", &json!({"path": ours, "pick": "theirs"})).is_err(), "a file outside the write roots is not mended");
    assert_eq!(std::fs::read(&ours).unwrap(), before);
    run(&registry, &mut session, "merge.resolve", json!({"path": merged, "pick": "ours"}));
    session.set_confinement(None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_with_line_conflict_markers_is_listed_and_mended() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = folder("markers");
    let ([base, ours, theirs], [floor, _]) = three_versions(&registry, &mut session, &dir);
    let read = |path: &Path| std::fs::read_to_string(path).unwrap();
    // What a line merge leaves with the base in its markers, written by hand: ours, then theirs
    // as a whole, so each side is one complete file.
    let marked = format!("<<<<<<< ours\n{}||||||| base\n{}=======\n{}>>>>>>> theirs\n", read(&ours), read(&base), read(&theirs));
    let path = dir.join("marked.bscene");
    std::fs::write(&path, marked).unwrap();
    let listed = run(&registry, &mut session, "merge.conflicts", json!({"path": path}));
    assert_eq!(listed["markers"], true);
    assert_eq!(listed["conflicts"].as_array().map(Vec::len), Some(1), "{listed}");
    run(&registry, &mut session, "merge.resolve", json!({"path": path, "pick": "ours", "conflicts": [0]}));
    run(&registry, &mut session, "scene.open", json!({"path": path}));
    assert_eq!(position(&registry, &mut session, &floor), json!([5.0, 0.0, 0.0]));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn setting_up_a_project_names_the_merge_driver_for_its_scenes_and_prefabs() {
    let registry = CommandRegistry::with_builtins();
    let mut session = Session::default();
    let dir = folder("setup");
    assert!(registry.execute(&mut session, "merge.setup", &json!({})).is_err(), "only for a project");
    let project = dir.join("game");
    run(&registry, &mut session, "project.new", json!({"path": project}));
    let git = std::process::Command::new("git").arg("init").arg("-q").arg(&project).status().is_ok_and(|s| s.success());
    let set = run(&registry, &mut session, "merge.setup", json!({"cli": "C:/Tools/bayleaf-cli.exe"}));
    let attributes = std::fs::read_to_string(project.join(".gitattributes")).unwrap();
    assert!(attributes.contains("*.bscene merge=bayleaf") && attributes.contains("*.bprefab merge=bayleaf"), "{attributes}");
    assert_eq!(set["driver"], "\"C:/Tools/bayleaf-cli.exe\" merge %O %A %B");
    if git {
        assert_eq!(set["configured"], true, "{set}");
        let output = std::process::Command::new("git").arg("-C").arg(&project).args(["config", "merge.bayleaf.driver"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "\"C:/Tools/bayleaf-cli.exe\" merge %O %A %B");
    } else {
        assert!(set["configured"] == false && set["note"].as_str().is_some_and(|n| n.contains("git config")), "says what to run: {set}");
    }
    let again = run(&registry, &mut session, "merge.setup", json!({"cli": "C:/Tools/bayleaf-cli.exe"}));
    assert_eq!(again["added"], json!([]), "a second time adds nothing");
    assert_eq!(std::fs::read_to_string(project.join(".gitattributes")).unwrap(), attributes);
    let _ = std::fs::remove_dir_all(&dir);
}

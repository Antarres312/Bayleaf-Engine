use bayleaf_core::StableId;
use serde_json::{Value, json};

use super::{Side, has_markers, merge, read_conflicted, resolve};
use crate::Scene;
use crate::components::{Name, Transform};
use crate::doc;

/// Adds an object named `name` with id `hex` (ids decide where a file lists objects, so the line
/// merge below always meets the same file).
fn add(scene: &mut Scene, parent: Option<StableId>, name: &str, hex: &str) -> StableId {
    let object = crate::doc::ObjectDoc { id: StableId::parse_hex(hex).unwrap(), parent: None, components: [("name".to_owned(), json!(name))].into() };
    scene.import_as(&[object], parent, None, &[StableId::parse_hex(hex).unwrap()]).unwrap()[0]
}

/// A scene of `Floor`, `Crate` (with a mesh) and `Lamp` with a child `Bulb`.
fn base() -> (Scene, [StableId; 4]) {
    let mut scene = Scene::new();
    let floor = add(&mut scene, None, "Floor", "10000000000000000000000000000000");
    let crate_ = add(&mut scene, None, "Crate", "40000000000000000000000000000000");
    scene.add_component(crate_, "mesh").unwrap();
    let lamp = add(&mut scene, None, "Lamp", "70000000000000000000000000000000");
    let bulb = add(&mut scene, Some(lamp), "Bulb", "a0000000000000000000000000000000");
    (scene, [floor, crate_, lamp, bulb])
}

fn moved(scene: &mut Scene, id: StableId, position: [f64; 3]) {
    let transform = scene.get::<Transform>(id).cloned().unwrap();
    scene.set(id, Transform { position, ..transform }).unwrap();
}

fn position(scene: &Scene, id: StableId) -> [f64; 3] {
    scene.get::<Transform>(id).unwrap().position
}

/// Two branches' edits: ours moves the floor, colours the crate and adds a rock; theirs renames the
/// crate, moves the bulb and adds a tree.
fn branches() -> (String, String, String, [StableId; 4]) {
    let (scene, ids @ [floor, crate_, _, bulb]) = base();
    let base_text = scene.to_text();
    let mut ours = Scene::from_text(&base_text).unwrap();
    moved(&mut ours, floor, [0.0, -1.0, 0.0]);
    let mut mesh = ours.component(crate_, "mesh").unwrap();
    mesh["color"] = json!([1.0, 0.0, 0.0, 1.0]);
    ours.set_component(crate_, "mesh", mesh).unwrap();
    add(&mut ours, None, "Rock", "20000000000000000000000000000000");
    let mut theirs = Scene::from_text(&base_text).unwrap();
    theirs.set(crate_, Name("Big Crate".to_owned())).unwrap();
    moved(&mut theirs, bulb, [0.0, 2.0, 0.0]);
    add(&mut theirs, None, "Tree", "c0000000000000000000000000000000");
    (base_text, ours.to_text(), theirs.to_text(), ids)
}

fn names(scene: &Scene, parent: Option<StableId>) -> Vec<String> {
    scene.children(parent).iter().map(|id| scene.name(*id).unwrap_or_default().to_owned()).collect()
}

#[test]
fn edits_to_different_objects_and_components_merge_and_one_field_changed_on_both_is_a_conflict() {
    let (base_text, ours, theirs, [floor, crate_, lamp, bulb]) = branches();
    let merged = merge(Some(&base_text), &ours, &theirs).unwrap();
    assert!(merged.conflicts.is_empty(), "{:?}", merged.conflicts);
    let scene = Scene::from_text(&merged.text()).unwrap();
    assert_eq!(position(&scene, floor), [0.0, -1.0, 0.0], "ours moved the floor");
    assert_eq!(scene.component(crate_, "mesh").unwrap()["color"], json!([1.0, 0.0, 0.0, 1.0]), "ours coloured the crate");
    assert_eq!(scene.name(crate_), Some("Big Crate"), "theirs renamed it");
    assert_eq!(position(&scene, bulb), [0.0, 2.0, 0.0], "theirs moved the bulb");
    assert_eq!(scene.parent(bulb), Some(lamp));
    assert_eq!(names(&scene, None), ["Floor", "Big Crate", "Lamp", "Rock", "Tree"], "both added objects, each after what it follows");

    // Both move the floor, to different places: that one field is a conflict, the rest merges.
    let mut ours = Scene::from_text(&ours).unwrap();
    moved(&mut ours, floor, [5.0, 0.0, 0.0]);
    let mut theirs = Scene::from_text(&theirs).unwrap();
    moved(&mut theirs, floor, [-5.0, 0.0, 0.0]);
    let merged = merge(Some(&base_text), &ours.to_text(), &theirs.to_text()).unwrap();
    assert_eq!(merged.conflicts.len(), 1, "{:?}", merged.conflicts);
    let conflict = &merged.conflicts[0];
    assert_eq!((conflict.object, conflict.path.as_slice()), (Some(floor), ["components", "transform", "position"].map(str::to_owned).as_slice()));
    assert_eq!(
        (conflict.base.clone(), conflict.ours.clone(), conflict.theirs.clone()),
        (Some(json!([0.0, 0.0, 0.0])), Some(json!([5.0, 0.0, 0.0])), Some(json!([-5.0, 0.0, 0.0])))
    );
    let text = merged.text();
    assert!(Scene::from_text(&text).is_err(), "a file with conflicts does not open as a scene");
    let read = read_conflicted(&text).unwrap();
    assert_eq!(read, merged, "the file keeps the conflicts as they were");
    let held = Scene::from_doc(&serde_json::from_value(read.value.clone()).unwrap()).unwrap();
    assert_eq!(position(&held, floor), [5.0, 0.0, 0.0], "it holds ours until a side is chosen");
    let mended = resolve(&read, None, Side::Theirs).unwrap();
    assert!(mended.conflicts.is_empty());
    let scene = Scene::from_text(&mended.text()).unwrap();
    assert_eq!(position(&scene, floor), [-5.0, 0.0, 0.0], "theirs chosen");
    assert_eq!(scene.name(crate_), Some("Big Crate"), "and what merged stays");
    assert!(resolve(&read, Some(&[1]), Side::Ours).is_err(), "there is no second conflict");
}

#[test]
fn an_object_deleted_on_one_side_and_changed_on_the_other_comes_back_whole_when_kept() {
    let (scene, [_, _, lamp, bulb]) = base();
    let base_text = scene.to_text();
    let mut ours = Scene::from_text(&base_text).unwrap();
    ours.delete_object(lamp).unwrap();
    let mut theirs = Scene::from_text(&base_text).unwrap();
    moved(&mut theirs, bulb, [1.0, 1.0, 1.0]);
    let added = theirs.create_object(Some(lamp), "Shade").unwrap();
    let merged = merge(Some(&base_text), &ours.to_text(), &theirs.to_text()).unwrap();
    assert_eq!(merged.conflicts.len(), 1, "one conflict for the lamp and what is inside it: {:?}", merged.conflicts);
    let conflict = &merged.conflicts[0];
    assert!(conflict.is_object() && conflict.object == Some(lamp) && conflict.ours.is_none(), "{conflict:?}");
    assert_eq!(conflict.theirs.as_ref().and_then(Value::as_array).map(Vec::len), Some(3), "the lamp, the bulb and the shade");
    let held = Scene::from_doc(&serde_json::from_value(merged.value.clone()).unwrap()).unwrap();
    assert!(!held.contains(lamp) && !held.contains(added), "ours deleted it, and it stays deleted until a side is chosen");
    let kept = Scene::from_text(&resolve(&merged, Some(&[0]), Side::Theirs).unwrap().text()).unwrap();
    assert_eq!(names(&kept, Some(lamp)), ["Bulb", "Shade"]);
    assert_eq!(position(&kept, bulb), [1.0, 1.0, 1.0]);
    assert_eq!(names(&kept, None), ["Floor", "Crate", "Lamp"], "back in its place");
    let gone = Scene::from_text(&resolve(&merged, None, Side::Ours).unwrap().text()).unwrap();
    assert!(!gone.contains(lamp) && !gone.contains(bulb));
}

#[test]
fn moves_on_both_sides_that_would_put_objects_inside_each_other_keep_ours_and_say_so() {
    let (scene, [floor, crate_, ..]) = base();
    let base_text = scene.to_text();
    let mut ours = Scene::from_text(&base_text).unwrap();
    ours.reparent(floor, Some(crate_), None).unwrap();
    let mut theirs = Scene::from_text(&base_text).unwrap();
    theirs.reparent(crate_, Some(floor), None).unwrap();
    let merged = merge(Some(&base_text), &ours.to_text(), &theirs.to_text()).unwrap();
    assert_eq!(merged.conflicts.len(), 1, "{:?}", merged.conflicts);
    assert_eq!(merged.conflicts[0].path, ["parent"]);
    let held = Scene::from_doc(&serde_json::from_value(merged.value.clone()).unwrap()).unwrap();
    assert_eq!(held.parent(floor), Some(crate_), "ours stands");
    assert!(resolve(&merged, None, Side::Theirs).is_err(), "theirs would put each inside the other, and is refused");
}

#[test]
fn saving_an_unchanged_scene_writes_the_same_bytes_and_objects_are_listed_by_id() {
    let (scene, [_, _, lamp, bulb]) = base();
    let text = scene.to_text();
    let again = Scene::from_text(&text).unwrap();
    assert_eq!(again.to_text(), text, "read and written again, byte for byte");
    let file: Value = serde_json::from_str(&text).unwrap();
    let ids: Vec<&str> = file["objects"].as_array().unwrap().iter().map(|o| o["id"].as_str().unwrap()).collect();
    assert!(ids.is_sorted(), "objects listed by id: {ids:?}");
    let listed = |id: StableId| file["objects"].as_array().unwrap().iter().find(|o| o["id"] == json!(id)).unwrap().clone();
    assert!(listed(lamp).get("parent").is_none() && listed(bulb)["parent"] == json!(lamp));
    assert!(text.contains("\"position\": [0.0, 0.0, 0.0]"), "short number lists on one line: {text}");
    assert_eq!(names(&again, None), ["Floor", "Crate", "Lamp"], "in their order");
}

#[test]
fn an_older_scene_opens_and_is_written_by_id_in_the_new_form() {
    let older = json!({"format": "bayleaf.scene", "version": 81, "objects": [
        {"id": "ffffffffffffffffffffffffffffff01", "parent": null, "components": {"name": "First"}},
        {"id": "ffffffffffffffffffffffffffffff02", "parent": "ffffffffffffffffffffffffffffff01", "components": {"name": "Inside"}},
        {"id": "00000000000000000000000000000003", "parent": null, "components": {"name": "Second"}},
    ]});
    let scene = Scene::from_text(&older.to_string()).unwrap();
    let text = scene.to_text();
    let file: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(file["version"], json!(doc::VERSION));
    let objects = file["objects"].as_array().unwrap();
    assert_eq!(objects[0]["id"], "00000000000000000000000000000003", "by id");
    assert_eq!(objects[0]["order"], 1, "second among the top objects");
    assert_eq!(names(&Scene::from_text(&text).unwrap(), None), ["First", "Second"], "and read back in its order");
    let child_first = json!({"format": "bayleaf.scene", "version": 81, "objects": [
        {"id": "ffffffffffffffffffffffffffffff02", "parent": "ffffffffffffffffffffffffffffff01", "components": {}},
        {"id": "ffffffffffffffffffffffffffffff01", "parent": null, "components": {}},
    ]});
    assert!(Scene::from_text(&child_first.to_string()).is_err(), "an older file still lists parents first");
    let looped = json!({"format": "bayleaf.scene", "version": doc::VERSION, "objects": [
        {"id": "ffffffffffffffffffffffffffffff01", "parent": "ffffffffffffffffffffffffffffff02", "components": {}},
        {"id": "ffffffffffffffffffffffffffffff02", "parent": "ffffffffffffffffffffffffffffff01", "components": {}},
    ]});
    assert!(Scene::from_text(&looped.to_string()).is_err(), "objects inside each other are refused");
}

/// Runs the version control tool's own line merge on the three texts, when it is installed:
/// `Some((clean, merged text))`.
fn line_merge(base: &str, ours: &str, theirs: &str) -> Option<(bool, String)> {
    line_merge_as(base, ours, theirs, &[])
}

/// [`line_merge`], with the base's lines in the conflict markers.
fn line_merge_with_base(base: &str, ours: &str, theirs: &str) -> Option<(bool, String)> {
    line_merge_as(base, ours, theirs, &["--diff3"])
}

fn line_merge_as(base: &str, ours: &str, theirs: &str, options: &[&str]) -> Option<(bool, String)> {
    let dir = std::env::temp_dir().join(format!("bayleaf-line-merge-{}", StableId::random().ok()?));
    std::fs::create_dir_all(&dir).ok()?;
    let write = |name: &str, text: &str| {
        let path = dir.join(name);
        std::fs::write(&path, text).ok().map(|()| path)
    };
    let (o, b, t) = (write("ours", ours)?, write("base", base)?, write("theirs", theirs)?);
    let output = std::process::Command::new("git").arg("merge-file").arg("-p").args(options).arg(&o).arg(&b).arg(&t).output().ok();
    let _ = std::fs::remove_dir_all(&dir);
    let output = output?;
    let code = output.status.code()?;
    // Below zero (or past 127) the tool failed rather than counting conflicts.
    (0..=127).contains(&code).then(|| (code == 0, String::from_utf8_lossy(&output.stdout).into_owned()))
}

#[test]
fn edits_to_different_objects_and_added_objects_merge_by_line_too() {
    let (base_text, ours, theirs, [floor, crate_, ..]) = branches();
    let Some((clean, text)) = line_merge(&base_text, &ours, &theirs) else {
        eprintln!("skipped: the git command is not installed");
        return;
    };
    assert!(clean, "a line merge leaves no conflicts:\n{text}");
    let scene = Scene::from_text(&text).unwrap();
    assert_eq!(position(&scene, floor), [0.0, -1.0, 0.0]);
    assert_eq!(scene.name(crate_), Some("Big Crate"));
    assert_eq!(scene.object_count(), 6, "both added objects are there");
    // A field both changed is a line conflict, which the file's sides then merge as here.
    let mut both = Scene::from_text(&ours).unwrap();
    moved(&mut both, floor, [5.0, 0.0, 0.0]);
    let mut other = Scene::from_text(&theirs).unwrap();
    moved(&mut other, floor, [-5.0, 0.0, 0.0]);
    let (clean, marked) = line_merge(&base_text, &both.to_text(), &other.to_text()).unwrap();
    assert!(!clean && has_markers(&marked));
    let read = read_conflicted(&marked).unwrap();
    assert!(!read.conflicts.is_empty(), "without the base in the markers, what differs inside them is a conflict");
    let (_, marked) = line_merge_with_base(&base_text, &both.to_text(), &other.to_text()).unwrap();
    let read = read_conflicted(&marked).unwrap();
    assert_eq!(read.conflicts.len(), 1, "with it, only the field both changed: {:?}", read.conflicts);
    assert_eq!(read.conflicts[0].object, Some(floor));
    let mended = Scene::from_text(&resolve(&read, None, Side::Theirs).unwrap().text()).unwrap();
    assert_eq!(position(&mended, floor), [-5.0, 0.0, 0.0]);
}

#[test]
fn a_prefab_merges_by_object_and_a_variant_is_refused() {
    let prefab = |objects: Value| json!({"format": "bayleaf.prefab", "version": 81, "objects": objects}).to_string();
    let object = |id: &str, parent: Option<&str>, name: &str| json!({"id": id, "parent": parent, "components": {"name": name}});
    let root = "000000000000000000000000000000a1";
    let base = prefab(json!([object(root, None, "Door")]));
    let ours = prefab(json!([object(root, None, "Door"), object("000000000000000000000000000000b1", Some(root), "Hinge")]));
    let theirs = prefab(json!([object(root, None, "Gate")]));
    let merged = merge(Some(&base), &ours, &theirs).unwrap();
    assert!(merged.conflicts.is_empty());
    assert_eq!(merged.name_of(StableId::parse_hex(root).unwrap()).as_deref(), Some("Gate"));
    assert_eq!(merged.value["format"], "bayleaf.prefab");
    assert_eq!(merged.value["objects"].as_array().map(Vec::len), Some(2), "ours added the hinge");
    let variant = json!({"format": "bayleaf.prefab", "version": 81, "base": "door.bprefab", "changes": {}}).to_string();
    assert!(merge(Some(&variant), &variant, &variant).is_err(), "a variant keeps changes, not objects");
}

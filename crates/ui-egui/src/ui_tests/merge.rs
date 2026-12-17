//! The Mend Merge Conflicts window, driven by keyboard and through the accessibility tree.

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::json;

use super::harness;
use crate::Editor;

/// A scene file merged from two versions that both moved the Floor (one conflict), ours adding a
/// Rock and theirs a Tree. Returns the folder, to remove afterwards, and the merged file.
fn merged(harness: &mut Harness<'static, Editor>, name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-merge-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let [base, ours, theirs, merged] = ["base", "ours", "theirs", "merged"].map(|n| dir.join(format!("{n}.bscene")));
    let editor = harness.state_mut();
    let floor = editor.dispatch("scene.object.create", &json!({ "name": "Floor" }), None).unwrap()["id"].clone();
    editor.dispatch("scene.saveAs", &json!({ "path": base }), None).unwrap();
    for (path, x, added) in [(&ours, 5.0, "Rock"), (&theirs, -5.0, "Tree")] {
        editor.dispatch("scene.open", &json!({ "path": base }), None).unwrap();
        let value = json!({"position": [x, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]});
        editor.dispatch("scene.component.set", &json!({ "id": floor, "component": "transform", "value": value }), None).unwrap();
        editor.dispatch("scene.object.create", &json!({ "name": added }), None).unwrap();
        editor.dispatch("scene.saveAs", &json!({ "path": path }), None).unwrap();
    }
    let result = editor.dispatch("merge.files", &json!({ "base": base, "ours": ours, "theirs": theirs, "output": merged }), None).unwrap();
    assert_eq!(result["conflicts"], 1);
    editor.dispatch("scene.new", &json!({}), None).unwrap();
    (dir, merged)
}

#[test]
fn opening_a_conflicted_scene_shows_its_conflicts_and_the_keyboard_mends_them() {
    let mut harness = harness();
    let (dir, merged) = merged(&mut harness, "keys");
    harness.state_mut().open_scene(&merged);
    harness.run_steps(2);
    assert!(harness.state().mend_window.is_some(), "the scene does not open; its conflicts show");
    assert_eq!(harness.state().session.scene().object_count(), 0, "the scene open stays as it was");
    harness.get_by_label("Floor > transform > position");
    harness.get_by_label("Ours: [5.0,0.0,0.0]");
    harness.get_by_label("Theirs: [-5.0,0.0,0.0]");
    harness.get_by_label("Base: [0.0,0.0,0.0]");
    let ours = harness.get_by_label("Keep Ours: Floor > transform > position");
    assert!(ours.is_focused(), "the first conflict's Keep Ours takes the keyboard as the window opens");
    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(harness.get_by_label("Keep Theirs: Floor > transform > position").is_focused(), "Tab reaches Keep Theirs");
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    let said = harness.get_by_label_contains("Every conflict is mended");
    assert_eq!(said.accesskit_node().live(), egui::accesskit::Live::Polite, "what was done is said to screen readers");
    assert!(harness.get_by_label("Open").is_focused(), "with nothing left, Open takes the keyboard");
    harness.key_press(egui::Key::Enter);
    harness.run_steps(2);
    assert!(harness.state().mend_window.is_none(), "Open closes the window");
    let scene = harness.state().session.scene();
    assert_eq!(scene.object_count(), 3, "the merged scene opens: the Floor, the Rock and the Tree");
    let floor = scene.children(None).iter().copied().find(|id| scene.name(*id) == Some("Floor")).unwrap();
    let transform = scene.get::<bayleaf_engine::scene::components::Transform>(floor).unwrap();
    assert_eq!(transform.position, [-5.0, 0.0, 0.0], "theirs was kept");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn keep_ours_for_all_mends_every_conflict_and_esc_closes_the_window() {
    let mut harness = harness();
    let (dir, merged) = merged(&mut harness, "all");
    harness.state_mut().open_scene(&merged);
    harness.run_steps(2);
    harness.get_by_label("Keep Ours for All").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("Keep Ours: Floor > transform > position").is_none(), "no conflicts are left");
    assert!(harness.query_all_by_label_contains("None left").next().is_some());
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.state().mend_window.is_none(), "Esc closes the window");
    harness.state_mut().open_scene(&merged);
    harness.run();
    assert!(harness.state().mend_window.is_none(), "a mended file opens as a scene");
    assert_eq!(harness.state().session.scene().object_count(), 3);
    std::fs::remove_dir_all(&dir).ok();
}

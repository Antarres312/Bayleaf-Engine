//! The Keyframes panel, driven by keyboard and through the accessibility tree.

use bayleaf_engine::scene::timeline::{Ease, Target};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::json;

use super::harness;
use crate::Editor;

/// An editor with a Lamp prefab (and its Bulb child) open on its own, and a keyframe animation made
/// for it from the panel. Returns the folder, to remove afterwards.
fn lamp(name: &str) -> (Harness<'static, Editor>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("bayleaf-ui-keyframes-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let mut harness = harness();
    let editor = harness.state_mut();
    editor.dispatch("scene.saveAs", &json!({ "path": dir.join("s.bscene") }), None);
    editor.dispatch("scene.object.create", &json!({ "name": "Lamp" }), None);
    let lamp = editor.selected.unwrap();
    editor.dispatch("scene.object.create", &json!({ "name": "Bulb", "parent": lamp }), None);
    editor.dispatch("scene.prefab.create", &json!({ "id": lamp, "path": "lamp.bprefab" }), None);
    editor.dispatch("prefab.open", &json!({ "path": "lamp.bprefab" }), None);
    crate::timeline_view::new_for_prefab(editor, &dir.join("lamp.bprefab"));
    harness.run();
    assert!(dir.join("lamp.btimeline").exists(), "the panel makes the file beside the prefab");
    (harness, dir)
}

fn key_times(harness: &Harness<'static, Editor>) -> Vec<f32> {
    let doc = harness.state().session.timeline().unwrap();
    let position = Target::field("transform", "position");
    doc.timeline.parts.iter().filter_map(|p| p.track(&position)).flat_map(|t| t.keys.iter().map(|k| k.time)).collect()
}

fn press(harness: &mut Harness<'static, Editor>, modifiers: egui::Modifiers, key: egui::Key) {
    harness.key_press_modifiers(modifiers, key);
    harness.run();
}

#[test]
fn a_keyframe_animation_is_built_by_keyboard_and_each_edit_undoes() {
    let (mut harness, dir) = lamp("keys");
    harness.get_by_label("Add Part").click();
    harness.run();
    // The menu's entry comes before the hierarchy's row of the same name.
    harness.query_all_by_label("Lamp").next().unwrap().click();
    harness.run();
    harness.get_by_label("Add Track to Lamp").click();
    harness.run();
    harness.get_by_label("Position").click();
    harness.run();
    let none = egui::Modifiers::NONE;
    harness.get_by_label("Position, 0 keys").focus();
    harness.run();
    press(&mut harness, none, egui::Key::K);
    assert_eq!(key_times(&harness), [0.0], "K places a key at the playhead");

    // Up to the ruler, the playhead on by half a second, back down to the track.
    press(&mut harness, none, egui::Key::ArrowUp);
    assert!(harness.get_by_label("Playhead").is_focused(), "Up goes from the first track to the ruler");
    for _ in 0..5 {
        press(&mut harness, none, egui::Key::ArrowRight);
    }
    let playhead = harness.state().session.timeline().unwrap().playhead;
    assert!((playhead - 0.5).abs() < 1e-4, "the ruler's arrows move the playhead: {playhead}");
    harness.get_by_label("Position, 1 key").focus();
    harness.run();
    press(&mut harness, none, egui::Key::Enter);
    assert_eq!(key_times(&harness), [0.0, 0.5]);

    // Onto the key at the playhead, nudged later, then made to step.
    press(&mut harness, none, egui::Key::ArrowRight);
    assert!(harness.get_by_label("Key of Position at 0.50 seconds, Smooth").is_focused(), "Right goes to the key at the playhead");
    press(&mut harness, egui::Modifiers::ALT, egui::Key::ArrowRight);
    let times = key_times(&harness);
    assert!(times[1] > 0.5 && times[1] < 0.7, "Alt+Right nudges the key later: {times:?}");
    assert!(harness.query_all_by_label_contains("Key of Position at 0.60 seconds").next().is_some_and(|k| k.is_focused()), "the focus follows the key");
    press(&mut harness, none, egui::Key::E);
    let eases: Vec<Ease> = harness.state().session.timeline().unwrap().timeline.parts[0].tracks[0].keys.iter().map(|k| k.ease).collect();
    assert_eq!(eases[1], Ease::Step, "E changes how it eases: {eases:?}");
    assert!(harness.query_all_by_label_contains("Eases: Step").next().is_some(), "and says so");

    press(&mut harness, none, egui::Key::Delete);
    assert_eq!(key_times(&harness), [0.0], "Delete deletes the key");
    press(&mut harness, egui::Modifiers::COMMAND, egui::Key::Z);
    assert_eq!(key_times(&harness).len(), 2, "Ctrl+Z brings it back in one step");
    assert!(harness.state().session.timeline().unwrap().dirty);
    harness.get_by_label("Position, 2 keys").focus();
    harness.run();
    press(&mut harness, egui::Modifiers::COMMAND, egui::Key::S);
    assert!(!harness.state().session.timeline().unwrap().dirty, "Ctrl+S in the panel saves the animation");
    assert!(harness.state().session.open_prefabs().len() == 1 && !harness.state().session.is_dirty(), "and not the prefab");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn recording_keys_what_the_scene_view_moves_and_the_ruler_shows_the_pose() {
    let (mut harness, dir) = lamp("record");
    harness.get_by_label("Record").click();
    harness.run();
    assert!(harness.state().session.timeline().unwrap().recording);
    let bulb = harness.state().session.scene().children(harness.state().session.scene().children(None).first().copied())[0];
    // What the scene view's handles send while a part is dragged.
    let moved = json!({ "position": [0, 2, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1] });
    harness.state_mut().dispatch("scene.component.set", &json!({ "id": bulb, "component": "transform", "value": moved }), Some("drag"));
    harness.run();
    assert_eq!(key_times(&harness), [0.0], "the move became a key");
    assert!(harness.query_by_label("Position, 1 key").is_some(), "its track shows in the panel");
    assert!(!harness.state().session.is_dirty(), "the prefab itself did not change");
    std::fs::remove_dir_all(&dir).ok();
}

/// The Lamp part with keys of its Position at `times`, made through commands.
fn keyed(name: &str, times: &[f32]) -> (Harness<'static, Editor>, std::path::PathBuf, bayleaf_core::StableId) {
    let (mut harness, dir) = lamp(name);
    let lamp = harness.state().session.scene().children(None)[0];
    for (i, time) in times.iter().enumerate() {
        let value = json!([0.0, i as f64 * 2.0, 0.0]);
        harness.state_mut().dispatch(
            "timeline.key.set",
            &json!({ "part": lamp, "track": { "component": "transform", "field": "position" }, "time": time, "value": value, "ease": "linear" }),
            None,
        );
    }
    harness.run();
    (harness, dir, lamp)
}

fn drag(harness: &mut Harness<'static, Editor>, from: egui::Pos2, to: egui::Pos2) {
    harness.hover_at(from);
    harness.run();
    harness.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE });
    harness.run();
    for step in 1..=4 {
        harness.hover_at(from + (to - from) * step as f32 / 4.0);
        harness.run();
    }
    harness.event(egui::Event::PointerButton { pos: to, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE });
    harness.run();
}

#[test]
fn a_box_selects_keys_which_stretch_by_keyboard_and_the_settings_beside_the_lanes_change_them() {
    let (mut harness, dir, _) = keyed("box", &[0.0, 0.5, 1.5]);
    let lane = harness.get_by_label("Keys of Position").rect();
    let second = harness.get_by_label_contains("Key of Position at 0.50 seconds").rect();
    let settings = harness.get_by_label_contains("Select a key to change it here").rect();
    assert!(
        settings.left() > lane.left() + lane.width() / 2.0 || settings.top() > lane.bottom(),
        "the key's settings are beside the lanes: {settings:?} {lane:?}"
    );
    // From above the lane's start to past the second key: the first two keys are in the box.
    drag(&mut harness, egui::pos2(lane.left() + 1.0, lane.top() - 2.0), egui::pos2(second.right() + 6.0, lane.bottom() - 2.0));
    assert!(harness.query_all_by_label_contains("2 keys selected").next().is_some(), "the box picked the keys in it");
    harness.get_by_label_contains("Key of Position at 0.00 seconds").focus();
    harness.run();
    press(&mut harness, egui::Modifiers::NONE, egui::Key::CloseBracket);
    let times = key_times(&harness);
    assert!(times[1] > 0.55 && times[2] == 1.5, "] stretches the selected keys from the earliest, and leaves the others: {times:?}");
    harness.query_all_by_label("Eases Step").next().unwrap().click();
    harness.run();
    let eases: Vec<Ease> = harness.state().session.timeline().unwrap().timeline.parts[0].tracks[0].keys.iter().map(|k| k.ease).collect();
    assert_eq!(eases, [Ease::Step, Ease::Step, Ease::Linear], "the settings change every selected key");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_ruler_zooms_along_time_and_the_bar_under_the_lanes_scrolls() {
    use egui_kittest::kittest::NodeT;
    let (mut harness, dir, _) = keyed("zoom", &[0.0, 1.9]);
    let room = |harness: &Harness<'static, Editor>| harness.get_by_label("Visible time").accesskit_node().max_numeric_value().unwrap_or(0.0);
    assert!(room(&harness) < 1e-6, "at first the whole length shows");
    harness.get_by_label("Playhead").focus();
    harness.run();
    press(&mut harness, egui::Modifiers::NONE, egui::Key::Plus);
    press(&mut harness, egui::Modifiers::NONE, egui::Key::Plus);
    assert!(room(&harness) > 0.5, "+ zooms in, so only part of the length shows");
    assert!(harness.query_by_label_contains("Key of Position at 1.90 seconds").is_none(), "a key out of view is not drawn");
    harness.get_by_label("Visible time").focus();
    harness.run();
    for _ in 0..20 {
        press(&mut harness, egui::Modifiers::NONE, egui::Key::ArrowRight);
    }
    assert!(harness.query_by_label_contains("Key of Position at 1.90 seconds").is_some(), "the bar scrolls along time to it");
    harness.get_by_label("Playhead").focus();
    harness.run();
    press(&mut harness, egui::Modifiers::NONE, egui::Key::Num0);
    assert!(room(&harness) < 1e-6, "0 shows the whole length again");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn parts_fold_and_the_curve_view_shapes_a_key_with_its_handles() {
    let (mut harness, dir, _) = keyed("curves", &[0.0, 1.0]);
    harness.get_by_label("Tracks of Lamp").click();
    harness.run();
    assert!(harness.query_by_label("Position, 2 keys").is_none(), "folding the part hides its tracks");
    harness.get_by_label("Tracks of Lamp").click();
    harness.run();
    harness.get_by_label("Tracks of Transform").click();
    harness.run();
    assert!(harness.query_by_label("Position, 2 keys").is_none(), "and so does folding its component");
    harness.get_by_label("Tracks of Transform").click();
    harness.run();

    harness.get_by_label("Position, 2 keys").click();
    harness.get_by_label("Curves").click();
    harness.run();
    harness.get_by_label_contains("Key of Position at 0.00 seconds").click();
    harness.run();
    harness.get_by_label("First handle of the key at 0.00 seconds").focus();
    harness.run();
    press(&mut harness, egui::Modifiers::NONE, egui::Key::ArrowUp);
    let key = harness.state().session.timeline().unwrap().timeline.parts[0].tracks[0].keys[0].clone();
    assert_eq!(key.ease, Ease::Curve, "moving a handle makes the key follow its curve");
    assert!(key.handles()[1] > 0.0, "Up raised the first handle: {:?}", key.curve);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_key_is_edited_in_place_and_recording_adds_a_track_from_the_inspector() {
    let (mut harness, dir, lamp) = keyed("in place", &[0.0]);
    harness.get_by_label_contains("Key of Position at 0.00 seconds").focus();
    harness.run();
    press(&mut harness, egui::Modifiers::NONE, egui::Key::Enter);
    assert!(harness.query_by_label("Done").is_some(), "Enter opens the key's settings in place");
    press(&mut harness, egui::Modifiers::NONE, egui::Key::Escape);
    assert!(harness.query_by_label("Done").is_none(), "Escape closes them");

    harness.get_by_label("Record").click();
    harness.run();
    let bulb = harness.state().session.scene().children(Some(lamp))[0];
    harness.state_mut().select_only(Some(bulb));
    harness.run();
    harness.get_by_label("Add Track for Scale").click();
    harness.run();
    let doc = harness.state().session.timeline().unwrap();
    let scale = Target::field("transform", "scale");
    assert!(doc.timeline.parts.iter().any(|p| p.track(&scale).is_some_and(|t| t.keys.len() == 1)), "the field's track was added with a key at the playhead");
    std::fs::remove_dir_all(&dir).ok();
}
